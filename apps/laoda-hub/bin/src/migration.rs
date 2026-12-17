//! Explicit, staged import of the former project-local data tree.
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, backup::Backup};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub fn migrate(source: &Path, target: &Path) -> Result<usize> {
    let source = source.canonicalize().context("找不到旧数据目录")?;
    ensure!(
        !target.exists(),
        "目标数据目录已存在；为避免覆盖，请先检查其中的数据"
    );
    ensure!(
        source.join("hub/settings.json").is_file(),
        "旧目录缺少 hub/settings.json"
    );
    let mut locks = Vec::new();
    let mut manifests = Vec::new();
    let old_sessions = source.join("hub/sessions");
    if old_sessions.is_dir() {
        for entry in fs::read_dir(&old_sessions)? {
            let path = entry?.path();
            if path.extension().is_some_and(|s| s == "json") {
                locks.push(lock(&path.with_added_extension("lock"))?);
                let value: Value = serde_json::from_slice(&fs::read(&path)?)?;
                let name = value["directory"]
                    .as_str()
                    .context("旧对话索引缺少日志目录")?;
                ensure!(
                    name.starts_with("sessions-")
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                    "旧对话目录名称无效"
                );
                let directory = old_sessions.join(name);
                locks.push(lock(&directory.join(".lock"))?);
                manifests.push(directory);
            }
        }
    }
    let parent = target.parent().context("目标数据目录无效")?;
    fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".laoda-import-")
        .tempdir_in(parent)?;
    laoda_paths::ensure_private_dir(staging.path())?;
    let staged = staging.path();
    let mut settings: Value = serde_json::from_slice(&fs::read(source.join("hub/settings.json"))?)?;
    let previous_base = settings["harness"]["workspace"].as_str().map(PathBuf::from);
    let configured_models = settings["harness"]["models_path"]
        .as_str()
        .map(PathBuf::from);
    let project = source.ancestors().nth(3).context("旧数据路径无效")?;
    let mut candidates = Vec::new();
    if let Some(path) = configured_models {
        if path.is_absolute() {
            candidates.push(path);
        } else {
            candidates.push(project.join(&path));
            if let Some(base) = previous_base {
                candidates.push(base.join(path));
            }
        }
    }
    let old_models = source.parent().unwrap().join("harness/models.json");
    candidates.push(old_models.clone());
    if let Some(models) = candidates.into_iter().find(|p| p.is_file()) {
        copy_file(&models, &staged.join("models.json"))?;
    }
    if let Some(harness) = settings["harness"].as_object_mut() {
        harness.remove("workspace");
        harness.remove("models_path");
    }
    settings["theme"] = json!("system");
    write_json(&staged.join("settings.json"), &settings)?;
    let mut imported = BTreeMap::new();
    let messages = staged.join("harness/sessions-imported");
    for directory in manifests {
        for entry in fs::read_dir(&directory)? {
            let path = entry?.path();
            if path.extension().is_some_and(|s| s == "jsonl") {
                let name = path.file_name().unwrap().to_owned();
                let bytes = fs::read(&path)?;
                if let Some(previous) = imported.insert(name.clone(), bytes.clone()) {
                    ensure!(
                        previous == bytes,
                        "不同分库有同名且内容不同的对话，已停止迁移以保留原数据"
                    );
                }
                laoda_paths::ensure_private_dir(&messages)?;
                copy_file(&path, &messages.join(&name))?;
            }
        }
        if directory.join("executions").is_dir() {
            merge_tree(&directory.join("executions"), &messages.join("executions"))?;
        }
    }
    if !imported.is_empty() {
        write_json(
            &staged.join("harness/sessions.json"),
            &json!({"version":2,"directory":"sessions-imported"}),
        )?;
    }
    if source.join("agent").is_dir() {
        merge_tree(&source.join("agent"), &staged.join("agent"))?;
    }
    for (old, new) in [
        ("xiaomi-session.json", "xiaomi/session.json"),
        (
            "xiaomi-session.identity.json",
            "xiaomi/session.identity.json",
        ),
    ] {
        if source.join(old).is_file() {
            copy_file(&source.join(old), &staged.join(new))?;
        }
    }
    // Publishing is one directory rename. Originals are relocated only afterwards.
    fs::rename(staged, target).context("无法发布新数据目录；旧数据尚未移动")?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let originals = target.join(format!("legacy/{stamp}"));
    laoda_paths::ensure_private_dir(&originals)?;
    drop(locks);
    for name in [
        "hub",
        "agent",
        "xiaomi-session.json",
        "xiaomi-session.identity.json",
    ] {
        let path = source.join(name);
        if path.exists() {
            fs::rename(&path, originals.join(name))
                .with_context(|| format!("数据已导入，但移动旧文件失败：{}", path.display()))?;
        }
    }
    if old_models.is_file() {
        fs::rename(&old_models, originals.join("models.json"))
            .context("模型配置已导入，但旧文件归档失败")?;
    }
    // The previous source archive is also kept under the user data root.
    for entry in fs::read_dir(&source)? {
        let entry = entry?;
        fs::rename(entry.path(), originals.join(entry.file_name()))
            .context("新数据已导入，但剩余旧资料归档失败")?;
    }
    fs::remove_dir(&source)?;
    Ok(imported.len())
}

fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock()
        .context("旧数据仍被中枢使用，请先停止中枢再迁移")?;
    Ok(file)
}

fn copy_file(source: &Path, target: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(source)?.is_file(),
        "数据目录包含非普通文件，已停止迁移"
    );
    laoda_paths::ensure_private_dir(target.parent().unwrap())?;
    if target.exists() {
        ensure!(
            fs::read(source)? == fs::read(target)?,
            "目标日志与来源不一致，已停止迁移"
        );
        return Ok(());
    }
    if source
        .extension()
        .is_some_and(|s| s == "sqlite" || s == "db")
    {
        let source = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        source.busy_timeout(Duration::ZERO)?;
        let mut destination = Connection::open(target)?;
        Backup::new(&source, &mut destination)?.run_to_completion(
            128,
            Duration::from_millis(10),
            None,
        )?;
    } else {
        fs::copy(source, target)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(target, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn merge_tree(source: &Path, target: &Path) -> Result<()> {
    laoda_paths::ensure_private_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let value = name.to_string_lossy();
        if value == ".lock" || value.ends_with("-wal") || value.ends_with("-shm") {
            continue;
        }
        let kind = entry.file_type()?;
        ensure!(!kind.is_symlink(), "数据目录包含链接，已停止迁移");
        if kind.is_dir() {
            merge_tree(&entry.path(), &target.join(name))?;
        } else {
            copy_file(&entry.path(), &target.join(name))?;
        }
    }
    Ok(())
}
fn write_json(path: &Path, value: &Value) -> Result<()> {
    laoda_paths::ensure_private_dir(path.parent().unwrap())?;
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_provider_stores_into_one_library_and_keeps_originals() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let old = temp.path().join("apps/laoda-hub/.data");
        write_json(
            &old.join("hub/settings.json"),
            &json!({"harness":{"workspace":"/old/project","models_path":"models.json","source":"proxy"}}),
        )?;
        for id in [1, 2] {
            let directory = old.join(format!("hub/sessions/sessions-{id}"));
            laoda_paths::ensure_private_dir(&directory)?;
            fs::write(
                directory.join(format!("{id}.jsonl")),
                format!("{{\"id\":{id},\"messages\":[]}}\n"),
            )?;
            write_json(
                &old.join(format!("hub/sessions/{id}.json")),
                &json!({"version":2,"workspace":format!("/project/{id}"),"provider":format!("provider-{id}"),"directory":format!("sessions-{id}")}),
            )?;
        }
        let target = temp.path().join("new-data");
        assert_eq!(migrate(&old, &target)?, 2);
        let settings: Value = serde_json::from_slice(&fs::read(target.join("settings.json"))?)?;
        assert!(settings["harness"].get("workspace").is_none());
        assert!(settings["harness"].get("models_path").is_none());
        for id in [1, 2] {
            assert!(
                target
                    .join(format!("harness/sessions-imported/{id}.jsonl"))
                    .is_file()
            );
        }
        assert!(!old.join("hub").exists());
        assert!(target.join("legacy").is_dir());
        assert!(migrate(&old, &target).is_err());
        Ok(())
    }
    #[test]
    fn refuses_active_session_locks_without_publishing_partial_data() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let old = temp.path().join("old");
        write_json(&old.join("hub/settings.json"), &json!({}))?;
        write_json(
            &old.join("hub/sessions/index.json"),
            &json!({"directory":"sessions-old"}),
        )?;
        let _lock = lock(&old.join("hub/sessions/index.json.lock"))?;
        let target = temp.path().join("new");
        assert!(migrate(&old, &target).is_err());
        assert!(!target.exists());
        assert!(old.join("hub/settings.json").is_file());
        Ok(())
    }

    #[test]
    fn sqlite_backup_includes_committed_wal_records() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original = temp.path().join("original.sqlite");
        let database = Connection::open(&original)?;
        database.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE records(value TEXT); INSERT INTO records VALUES ('retained');")?;
        let target = temp.path().join("copy/records.sqlite");
        copy_file(&original, &target)?;
        let copy = Connection::open(target)?;
        assert_eq!(
            copy.query_row("SELECT value FROM records", [], |row| row
                .get::<_, String>(0))?,
            "retained"
        );
        Ok(())
    }
}
