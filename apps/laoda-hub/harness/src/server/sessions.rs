use super::{Chat, Shared};
use crate::{Conversation, OpenAI};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::NamedTempFile;

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    directory: Option<String>,
    chats: Option<Vec<Chat>>,
}

// Every record carries the latest metadata and only the new messages.
// Its shape also deserializes as Chat, with runtime fields skipped.
#[derive(Serialize)]
struct Delta<'a> {
    kind: super::Kind,
    workspace_id: Option<u64>,
    id: u64,
    title: &'a str,
    model: &'a str,
    level: &'a Option<String>,
    priority: bool,
    requests: usize,
    last_usage: &'a Option<(String, u64)>,
    order: u64,
    estimated: Option<u64>,
    messages: &'a [serde_json::Value],
}

pub(super) struct Store {
    pub(super) directory: PathBuf,
    _lock: File,
    _directory_lock: File,
}

impl Store {
    pub(super) fn open(path: Option<PathBuf>, client: &OpenAI) -> Result<(Self, Vec<Shared>)> {
        let path = match path {
            Some(path) => std::path::absolute(path)?,
            None => laoda_paths::file("harness/sessions.json")?,
        };
        laoda_paths::ensure_private_dir(path.parent().context("无效的会话文件路径")?)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_added_extension("lock"))?;
        lock.try_lock()
            .with_context(|| format!("会话文件已被其他服务占用：{}", path.display()))?;
        let parent = path.parent().unwrap();
        let mut chats = Vec::new();
        let mut directory = None;
        let mut legacy = None;
        if path.try_exists()? {
            let bytes = fs::read(&path)?;
            let data: Manifest = serde_json::from_slice(&bytes)
                .with_context(|| format!("无法解析会话文件，保留原文件：{}", path.display()))?;
            match (data.version, data.directory, data.chats) {
                (1, None, Some(old)) => {
                    let count = old.len();
                    for (i, mut chat) in old.into_iter().enumerate() {
                        chat.order = (count - i) as u64;
                        chats.push(chat);
                    }
                    legacy = Some(bytes);
                }
                (2, Some(name), None) => {
                    ensure!(
                        name.starts_with("sessions-")
                            && name
                                .chars()
                                .all(|c| { c.is_ascii_alphanumeric() || c == '-' }),
                        "无效的会话目录"
                    );
                    directory = Some(parent.join(name));
                }
                _ => anyhow::bail!("不支持的会话文件版本或格式"),
            }
        }
        // Stage all logs before publishing the manifest. An interrupted migration
        // leaves the original file authoritative, never a half-migrated store.
        let (directory, staging) = match directory {
            Some(dir) => (dir, None),
            None => {
                let tmp = tempfile::Builder::new()
                    .prefix("sessions-")
                    .tempdir_in(parent)?;
                (tmp.path().to_owned(), Some(tmp))
            }
        };
        // A copied manifest in the same parent can refer to the same logs.
        let directory_lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(".lock"))?;
        directory_lock
            .try_lock()
            .context("会话日志目录已被其他服务占用")?;
        let store = Self {
            directory,
            _lock: lock,
            _directory_lock: directory_lock,
        };
        if staging.is_none() {
            for entry in fs::read_dir(&store.directory)? {
                let entry = entry?;
                let file = entry.path();
                if file.extension().is_some_and(|ext| ext == "jsonl") {
                    ensure!(entry.file_type()?.is_file(), "无效的会话日志");
                    let chat = read_log(&file)
                        .with_context(|| format!("读取会话日志失败：{}", file.display()))?;
                    ensure!(file == store.log(chat.id), "会话 ID 与文件名不符");
                    chats.push(chat);
                }
            }
        }
        let mut ids = HashSet::new();
        for chat in &mut chats {
            ensure!(
                chat.id > 0 && chat.id < 1 << 53 && ids.insert(chat.id),
                "会话 ID 无效或重复"
            );
            chat.unsaved = chat.restore(client)?;
        }
        for chat in &mut chats {
            if staging.is_some() || chat.unsaved {
                store.save(chat)?;
            }
        }
        if let Some(tmp) = staging {
            if let Some(bytes) = legacy {
                let backup = path.with_added_extension("v1.bak");
                if backup.try_exists()? {
                    ensure!(fs::read(&backup)? == bytes, "旧会话备份已存在且内容不同");
                } else {
                    let mut out = NamedTempFile::new_in(parent)?;
                    out.write_all(&bytes)?;
                    out.as_file().sync_all()?;
                    out.persist_noclobber(backup).map_err(|e| e.error)?;
                }
            }
            let mut out = NamedTempFile::new_in(parent)?;
            let name = store.directory.file_name().unwrap().to_str().unwrap();
            serde_json::to_writer(
                &mut out,
                &json!({
                    "version":2, "directory":name
                }),
            )?;
            out.as_file().sync_all()?;
            out.persist(&path).map_err(|e| e.error)?;
            let _ = tmp.keep();
        }
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.order));
        eprintln!(
            "会话文件：{}，日志目录：{}",
            path.display(),
            store.directory.display()
        );
        Ok((
            store,
            chats.into_iter().map(|c| Arc::new(Mutex::new(c))).collect(),
        ))
    }

    fn log(&self, id: u64) -> PathBuf {
        self.directory.join(format!("{id}.jsonl"))
    }

    pub(super) fn delete(&self, id: u64) -> Result<()> {
        fs::remove_file(self.log(id))?;
        Ok(())
    }

    pub(super) fn save(&self, chat: &mut Chat) -> Result<()> {
        let path = self.log(chat.id);
        let mut line = serde_json::to_vec(&Delta {
            id: chat.id,
            kind: chat.kind,
            workspace_id: chat.workspace_id,
            title: &chat.title,
            model: &chat.model,
            level: &chat.level,
            priority: chat.priority,
            requests: chat.requests,
            last_usage: &chat.last_usage,
            order: chat.order,
            estimated: chat.estimated,
            messages: &chat.messages[chat.saved_messages..],
        })?;
        line.push(b'\n');
        if chat.saved_bytes == 0 {
            let mut tmp = NamedTempFile::new_in(&self.directory)?;
            tmp.write_all(&line)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(path).map_err(|e| e.error)?;
        } else {
            let mut file = File::options().write(true).open(path)?;
            // The process lock and chat mutex exclude concurrent writers.
            // A writable handle also permits truncation on Windows after a failed sync.

            ensure!(
                file.seek(SeekFrom::End(0))? == chat.saved_bytes,
                "会话日志长度发生变化"
            );
            if let Err(error) = file.write_all(&line).and_then(|_| file.sync_data()) {
                file.set_len(chat.saved_bytes)?;
                file.sync_data()?;
                return Err(error.into());
            }
        }
        chat.saved_messages = chat.messages.len();
        chat.saved_bytes += line.len() as u64;
        chat.unsaved = false;
        Ok(())
    }
}

// Read committed JSONL records backwards in bounded blocks. A record may span
// multiple blocks (including a v1 migration containing an entire transcript).
fn backwards(
    file: &mut File,
    mut end: u64,
    mut visit: impl FnMut(u64, Chat) -> Result<bool>,
) -> Result<()> {
    let mut block = [0u8; 16384];
    let mut reversed = Vec::new();
    ensure!(end > 0, "空的会话日志");
    end -= 1;
    file.seek(SeekFrom::Start(end))?;
    file.read_exact(&mut block[..1])?;
    ensure!(block[0] == b'\n', "无效分页位置");
    while end > 0 {
        let n = end.min(block.len() as u64) as usize;
        end -= n as u64;
        file.seek(SeekFrom::Start(end))?;
        file.read_exact(&mut block[..n])?;
        for (i, &byte) in block[..n].iter().enumerate().rev() {
            if byte != b'\n' {
                reversed.push(byte);
                continue;
            }
            reversed.reverse();
            if !visit(end + i as u64 + 1, serde_json::from_slice(&reversed)?)? {
                return Ok(());
            }
            reversed.clear();
        }
    }
    reversed.reverse();
    visit(0, serde_json::from_slice(&reversed)?)?;
    Ok(())
}

fn read_log(path: &Path) -> Result<Chat> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let mut end = file.metadata()?.len();
    let mut bytes = [0; 4096];
    loop {
        ensure!(end > 0, "首条会话记录不完整");
        let n = end.min(bytes.len() as u64) as usize;
        file.seek(SeekFrom::Start(end - n as u64))?;
        file.read_exact(&mut bytes[..n])?;
        if let Some(i) = bytes[..n].iter().rposition(|&b| b == b'\n') {
            end -= (n - i - 1) as u64;
            break;
        }
        end -= n as u64;
    }
    let mut chat = Chat::default();
    let mut messages = Vec::new();
    backwards(&mut file, end, |start, mut delta| {
        let checkpoint = delta
            .messages
            .first()
            .is_some_and(|m| m["role"] == "compact");
        messages.extend(std::mem::take(&mut delta.messages).into_iter().rev());
        if chat.saved_bytes == 0 {
            chat = delta;
            chat.saved_bytes = end;
        } else {
            ensure!(chat.id == delta.id, "会话 ID 不一致");
        }
        chat.base = start;
        Ok(!checkpoint)
    })?;
    if file.metadata()?.len() != end {
        file.set_len(end)?;
        file.sync_data()?;
    }
    messages.reverse();
    chat.messages = messages;
    chat.saved_messages = chat.messages.len();
    Ok(chat)
}

impl Store {
    pub(super) fn older(&self, chat: &Chat, before: u64) -> Result<serde_json::Value> {
        ensure!(before <= chat.base, "无效分页位置");
        let mut messages = Vec::new();
        let mut cursor = before;
        backwards(
            &mut File::open(self.log(chat.id))?,
            before,
            |start, delta| {
                ensure!(delta.id == chat.id, "会话 ID 不一致");
                cursor = start;
                messages.extend(delta.messages.into_iter().rev());
                Ok(messages.len() < 50)
            },
        )?;
        messages.reverse();
        Ok(json!({"messages":messages,"before":cursor}))
    }

    // A checkpoint always occupies its own record. Release the previous suffix
    // only after the append and sync succeeded.
    pub(super) fn compact(
        &self,
        c: &mut Chat,
        cp: &crate::Checkpoint,
        pending: Option<&str>,
    ) -> Result<()> {
        if c.saved_messages != c.messages.len() {
            self.save(c)?;
        }
        let start = c.saved_bytes;
        let usage = c.last_usage.take();
        let estimate = c.estimated;
        c.estimated = Some(cp.after);
        c.messages
            .push(json!({"role":"compact","checkpoint":cp,"pending":pending}));
        if let Err(e) = self.save(c) {
            c.messages.pop();
            c.last_usage = usage;
            c.estimated = estimate;
            return Err(e);
        }
        c.base = start;
        c.messages.drain(..c.messages.len() - 1);
        c.saved_messages = 1;
        Ok(())
    }
}

impl Chat {
    fn restore(&mut self, client: &OpenAI) -> Result<bool> {
        let mut changed = false;
        if !client.models().contains(&self.model.as_str()) {
            self.model = client.model().to_owned();
            changed = true;
        }
        if client
            .for_model(&self.model)
            .and_then(|model| model.with_generation(self.level.as_deref(), self.priority))
            .is_none()
        {
            self.level = None;
            changed = true;
        }
        let mut exchanges = Vec::new();
        let mut pending = None;
        let mut history = Conversation::default();
        for (i, m) in self.messages.iter().enumerate() {
            let text = || m["text"].as_str().context("会话消息缺少文本");
            match m["role"].as_str() {
                Some("compact") if i == 0 => {
                    history = Conversation::restore_checkpoint(&serde_json::from_value(
                        m["checkpoint"].clone(),
                    )?)?;
                    pending = m["pending"].as_str();
                }
                Some("user") => pending = Some(text()?),
                Some("assistant") => {
                    let prompt = pending.take().context("会话缺少对应问题")?;
                    exchanges.push((prompt, text()?));
                }
                Some("tool") => (),
                Some("error" | "notice") => pending = None,
                _ => anyhow::bail!("无法识别的会话消息"),
            }
        }
        history.extend_exchanges(exchanges);
        self.history = history;
        self.resume = pending.map(str::to_owned);
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_changes_keep_the_same_conversation_library() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("sessions.json");
        let client = OpenAI::new("http://localhost/v1", "offline".into(), "model".into())?;
        let (store, _) = Store::open(Some(path.clone()), &client)?;
        let mut chat = Chat {
            id: 7,
            model: "model".into(),
            level: Some("deep".into()),
            priority: true,
            messages: vec![
                json!({"role":"user","text":"question"}),
                json!({"role":"assistant","text":"answer"}),
            ],
            ..Chat::default()
        };
        store.save(&mut chat)?;
        assert_eq!(read_log(&store.log(7))?.level.as_deref(), Some("deep"));
        drop(store);
        let config = json!({"providers":{"other":{"baseUrl":"http://localhost/v1","api":"openai-responses","apiKey":"test","models":[{"id":"another-model"}]}}});
        let changed = OpenAI::from_value(&config, Some("other"), None)?;
        let (_, chats) = Store::open(Some(path.clone()), &changed)?;
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].lock().unwrap().messages[1]["text"], "answer");
        assert_eq!(chats[0].lock().unwrap().priority, true);
        assert_eq!(chats[0].lock().unwrap().level, None);
        let metadata: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
        assert!(metadata.get("workspace").is_none());
        assert!(metadata.get("provider").is_none());
        Ok(())
    }

    #[test]
    fn migrates_once_appends_only_new_messages_and_recovers_tail() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sessions.json");
        let client = OpenAI::new("http://localhost/v1", "offline".into(), "model".into())?;
        let open = || Store::open(Some(path.clone()), &client);
        let original = serde_json::to_vec(&json!({
            "version": 1, "workspace": dir.path().canonicalize()?, "provider": client.provider(),
            "chats": [
                {"id": 2, "title": "b", "model": "model", "messages": []},
                {"id": 1, "title": "a", "model": "model", "messages": [
                    {"role": "user", "text": "first"},
                    {"role": "assistant", "text": "answer"}
                ]}
            ]
        }))?;
        fs::write(&path, &original)?;
        let (store, chats) = open()?;
        assert_eq!(fs::read(path.with_added_extension("v1.bak"))?, original);
        let manifest = fs::read(&path)?;
        let log = store.log(1);
        let before = fs::read(&log)?;
        let other = fs::read(store.log(2))?;
        {
            let mut chat = chats[1].lock().unwrap();
            assert_eq!(chat.id, 1);
            chat.order = 3;
            chat.messages.push(json!({"role":"user", "text":"next"}));
            store.save(&mut chat)?;
        }
        let after = fs::read(&log)?;
        assert!(after.starts_with(&before));
        let delta: Chat = serde_json::from_slice(&after[before.len()..])?;
        assert_eq!(delta.messages.len(), 1);
        assert_eq!(delta.messages[0]["text"], "next");
        assert_eq!(fs::read(store.log(2))?, other);
        assert_eq!(fs::read(&path)?, manifest);
        drop(store);

        File::options()
            .append(true)
            .open(&log)?
            .write_all(b"{partial")?;
        let (store, chats) = open()?;
        {
            let chat = chats[0].lock().unwrap();
            assert_eq!(chat.id, 1);
            assert_eq!(chat.messages.len(), 3);
            assert_eq!(chat.resume.as_deref(), Some("next"));
        }
        let repaired = fs::read(&log)?;
        assert!(repaired.starts_with(&after));
        store.delete(2)?;
        drop(store);
        let (store, chats) = open()?;
        assert_eq!(chats.len(), 1);
        assert_eq!(fs::read(&log)?, repaired);
        drop(store);

        File::options()
            .append(true)
            .open(&log)?
            .write_all(b"{broken\n")?;
        let damaged = fs::read(&log)?;
        assert!(open().is_err());
        assert_eq!(fs::read(&log)?, damaged);
        Ok(())
    }

    #[test]
    fn refuses_concurrent_access_and_corrupt_data() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested/sessions.json");
        let client = OpenAI::new("http://localhost/v1", "offline".into(), "model".into())?;
        let open = || Store::open(Some(path.clone()), &client);
        let (store, _) = open()?;
        assert!(open().is_err());
        drop(store);
        assert!(open().is_ok());
        fs::write(&path, b"{broken")?;
        assert!(open().is_err());
        assert_eq!(fs::read(&path)?, b"{broken");
        Ok(())
    }

    #[test]
    fn only_unfinished_turns_resume() -> Result<()> {
        let client = OpenAI::new("http://localhost/v1", "offline".into(), "model".into())?;
        let mut chat = Chat {
            messages: vec![
                json!({"role":"user","text":"任务"}),
                json!({"role":"tool","name":"shell"}),
            ],
            ..Chat::default()
        };
        chat.restore(&client)?;
        assert_eq!(chat.resume.as_deref(), Some("任务"));
        for role in ["notice", "error", "assistant"] {
            chat.messages.push(json!({"role":role,"text":"结束"}));
            chat.restore(&client)?;
            assert!(chat.resume.is_none());
            chat.messages.pop();
        }
        Ok(())
    }

    #[test]
    fn checkpoint_skips_archived_bytes_and_recovers_incomplete_turn() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("manifest.json");
        let client = OpenAI::new("http://localhost/v1", "offline".into(), "model".into())?;
        let open = || Store::open(Some(path.clone()), &client);
        let (store, _) = open()?;
        let mut c = Chat {
            id: 7,
            model: "model".into(),
            messages: vec![json!({"role":"user","text":"正在执行"})],
            ..Chat::default()
        };
        store.save(&mut c)?;
        let cp = crate::Checkpoint {
            version: 1,
            count: 1,
            summary: "摘要".into(),
            recent: vec![],
            before: 4000,
            after: 40,
            created_at: 1,
        };
        store.compact(&mut c, &cp, Some("正在执行"))?;
        let log = store.log(7);
        drop(store);
        // Damaged data before the checkpoint must not be parsed at startup.
        File::options().write(true).open(&log)?.write_all(b"!")?;
        File::options()
            .append(true)
            .open(&log)?
            .write_all(b"{partial")?;
        let (store, chats) = open()?;
        let c = chats[0].lock().unwrap();
        assert_eq!(c.messages.len(), 1);
        assert_eq!(c.resume.as_deref(), Some("正在执行"));
        assert!(store.older(&c, c.base).is_err());
        assert_eq!(fs::metadata(&log)?.len(), c.saved_bytes);
        Ok(())
    }
}
