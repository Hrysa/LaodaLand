use super::{Chat, Service, Shared, next_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Workspace {
    pub id: u64,
    pub name: String,
    pub root: PathBuf,
    pub removed: bool,
}
impl Workspace {
    pub fn available(&self) -> bool {
        !self.removed
            && self.root.is_dir()
            && self.root.canonicalize().is_ok_and(|p| p == self.root)
    }
    pub fn load(dir: &Path) -> anyhow::Result<Vec<Self>> {
        let file = dir.join("workspaces.json");
        if !file.try_exists()? {
            return Ok(vec![]);
        }
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    }
}

#[derive(Deserialize)]
pub(super) struct Edit {
    pub key: Option<u64>,
    name: Option<String>,
    root: Option<PathBuf>,
    #[serde(default)]
    remove: bool,
}
impl Service {
    pub(super) fn workspace(&self, c: &Chat) -> Result<Option<Workspace>, &'static str> {
        let Some(id) = c.workspace_id else {
            return Ok(None);
        };
        let ws = self
            .workspaces
            .lock()
            .unwrap()
            .iter()
            .find(|w| w.id == id)
            .cloned();
        ws.filter(Workspace::available)
            .map(Some)
            .ok_or("工作区已移除或目录不可用，请重新关联目录")
    }
    // Called with the session list locked: no sends can start during a rebind.
    pub(super) fn edit_workspace(&self, chats: &[Shared], edit: Edit) -> Result<u64, &'static str> {
        if let Some(key) = edit.key {
            for chat in chats {
                let c = chat.lock().unwrap();
                if c.workspace_id == Some(key)
                    && (c.running.is_some()
                        || self.processes.list().iter().any(|t| t["session"] == c.id))
                {
                    return Err("请先停止工作区中运行的任务");
                }
            }
        }
        let mut guard = self.workspaces.lock().unwrap();
        let mut next = guard.clone();
        let id = edit.key.unwrap_or_else(next_id);
        let pos = next.iter().position(|w| w.id == id);
        if edit.key.is_some() != pos.is_some() {
            return Err("工作区已变化，请刷新");
        }
        if edit.remove {
            next[pos.ok_or("未选择工作区")?].removed = true;
        } else {
            let path = edit
                .root
                .filter(|p| p.is_absolute())
                .ok_or("请输入中枢所在电脑上的绝对路径")?;
            let root = path
                .canonicalize()
                .ok()
                .filter(|p| p.is_dir() && p.to_str().is_some())
                .ok_or("目录不存在或无法访问")?;
            if next
                .iter()
                .any(|w| !w.removed && w.id != id && w.root == root)
            {
                return Err("该目录已关联到其他工作区");
            }
            let name = edit.name.unwrap_or_default();
            let name = if name.trim().is_empty() {
                root.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("工作区")
            } else {
                name.trim()
            };
            if name.chars().count() > 64 || name.chars().any(char::is_control) {
                return Err("工作区名称无效或超过 64 字符");
            }
            let ws = Workspace {
                id,
                name: name.into(),
                root,
                removed: false,
            };
            if let Some(i) = pos {
                next[i] = ws
            } else {
                next.push(ws)
            }
        }
        let save = || -> anyhow::Result<()> {
            let dir = &self.store.directory;
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut tmp, &next)?;
            tmp.as_file().sync_all()?;
            tmp.persist(dir.join("workspaces.json"))?;
            Ok(())
        };
        save().map_err(Self::storage_error)?;
        *guard = next;
        Ok(id)
    }
    pub(super) fn workspace_list(&self) -> Vec<Value> {
        self.workspaces
            .lock()
            .unwrap()
            .iter()
            .map(|w| {
                let mut v = serde_json::json!(w);
                v["available"] = Value::Bool(w.available());
                v
            })
            .collect()
    }
}
