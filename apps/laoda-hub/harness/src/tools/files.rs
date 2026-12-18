use super::ToolRegistry;
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File, Metadata},
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::NamedTempFile;
use walkdir::WalkDir;

const MAX_BYTES: u64 = 512 * 1024;
const MAX_ENTRIES: usize = 1000;
const MAX_MATCHES: usize = 100;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Location {
    /// Absolute file path, or a path relative to the default files directory. Use "." to list it.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Search {
    /// Absolute directory, or a path relative to the default files directory.
    path: String,
    /// Nonempty literal substring to find, case-sensitive.
    query: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WriteFile {
    /// Absolute file path, or a path relative to the default files directory.
    path: String,
    /// Entire new UTF-8 file contents.
    content: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Patch {
    /// Absolute file path, or a path relative to the default files directory.
    path: String,
    /// Exact nonempty text occurring once, including enough context for uniqueness.
    old_text: String,
    /// Replacement text. May be empty.
    new_text: String,
}

struct Files {
    root: PathBuf,
    writes: Mutex<()>,
}

impl ToolRegistry {
    pub fn register_files(&mut self, root: &Path) -> Result<()> {
        let root = root
            .canonicalize()
            .context("cannot resolve default files directory")?;
        ensure!(root.is_dir(), "default files path must be a directory");
        let ws = Arc::new(Files {
            root: root.clone(),
            writes: Mutex::new(()),
        });
        let dir = ws.clone();
        self.register(
            "list_directory",
            &format!("List immediate files and subdirectories at a path (up to 1000). Relative paths for file tools use {}. Absolute paths are accepted.", root.display()),
            move |a: Location| dir.list(&a.path),
        )?;
        let reader = ws.clone();
        self.register(
            "read_file",
            "Read one UTF-8 text file at a path (up to 512 KiB).",
            move |a: Location| {
                let text = read_text(&reader.resolve(&a.path)?)?;
                Ok(json!({"content":text}))
            },
        )?;
        let search = ws.clone();
        self.register(
            "search_files",
            "Search file names and UTF-8 lines for literal text recursively. Up to 100 matches.",
            move |a: Search| search.search(a),
        )?;
        let writer = ws.clone();
        self.register(
            "write_file",
            "Create or overwrite a UTF-8 file (512 KiB max). Create missing parent directories.",
            move |a: WriteFile| {
                let _guard = writer.writes.lock().unwrap();
                let path = writer.resolve(&a.path)?;
                save(&path, &a.content)
            },
        )?;
        self.register(
            "apply_patch",
            "Replace one unique text block in an existing UTF-8 file (512 KiB max).",
            move |a: Patch| {
                let _guard = ws.writes.lock().unwrap();
                let path = ws.resolve(&a.path)?;
                let text = read_text(&path)?;
                let replacement = replace_block(&text, &a.old_text, &a.new_text)?;
                save(&path, &replacement)
            },
        )
    }
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Windows junctions and symbolic links are both reparse points.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

impl Files {
    fn resolve(&self, path: &str) -> Result<PathBuf> {
        ensure!(!path.is_empty(), "missing path");
        let source = if path == "~" {
            laoda_paths::home()?
        } else if let Some(path) = path.strip_prefix("~/") {
            laoda_paths::home()?.join(path)
        } else {
            PathBuf::from(path)
        };
        let mut target = if source.is_absolute() {
            PathBuf::new()
        } else {
            self.root.clone()
        };
        for part in source.components() {
            match part {
                Component::CurDir => continue,
                Component::Normal(name) => {
                    #[cfg(windows)]
                    ensure!(
                        !name.to_string_lossy().contains(':'),
                        "invalid path component"
                    );
                    target.push(name);
                }
                Component::ParentDir => {
                    ensure!(target.pop(), "path is above filesystem root");
                }
                Component::RootDir => target.push(part.as_os_str()),
                Component::Prefix(prefix) => {
                    target.push(prefix.as_os_str());
                    // A Windows drive prefix alone is not a directory. Check the root
                    // once the following separator has been added.
                    if source.is_absolute() {
                        continue;
                    }
                }
            }
            match fs::symlink_metadata(&target) {
                Ok(meta) => ensure!(!is_link(&meta), "cannot follow a link or junction"),
                Err(e) if e.kind() == ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(target)
    }

    fn list(&self, path: &str) -> Result<Value> {
        let mut entries = Vec::new();
        let mut truncated = false;
        for item in fs::read_dir(self.resolve(path)?)? {
            if entries.len() >= MAX_ENTRIES {
                truncated = true;
                break;
            }
            let entry = item?;
            let meta = fs::symlink_metadata(entry.path())?;
            let kind = if is_link(&meta) {
                "link"
            } else if meta.is_dir() {
                "directory"
            } else {
                "file"
            };
            entries.push(json!({"name":entry.file_name().to_string_lossy(),"type":kind}));
        }
        entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(json!({"entries":entries,"truncated":truncated}))
    }

    fn search(&self, a: Search) -> Result<Value> {
        ensure!(!a.query.is_empty(), "empty query");
        let dir = self.resolve(&a.path)?;
        ensure!(dir.is_dir(), "expected a directory");
        let mut hits = vec![];
        let mut skipped = 0;
        let mut truncated = false;
        let mut bytes = 0;
        let mut walk = WalkDir::new(dir).follow_links(false).into_iter();
        for index in 0.. {
            let Some(item) = walk.next() else { break };
            if index >= 10000 || bytes >= 64 * 1024 * 1024 {
                truncated = true;
                break;
            }
            let Ok(entry) = item else {
                skipped += 1;
                continue;
            };
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(path) else {
                skipped += 1;
                continue;
            };
            if is_link(&meta) || meta.is_dir() {
                if entry.file_type().is_dir()
                    && entry.depth() > 0
                    && (is_link(&meta)
                        || matches!(
                            entry.file_name().to_str(),
                            Some(".git" | "target" | "node_modules" | ".venv" | "__pycache__")
                        ))
                {
                    walk.skip_current_dir();
                }
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let rel = path.to_string_lossy();
            if entry.file_name().to_string_lossy().contains(&a.query) {
                hits.push(json!({"path":rel}));
                if hits.len() >= MAX_MATCHES {
                    truncated = true;
                    break;
                }
            }
            if meta.len() > MAX_BYTES {
                skipped += 1;
                continue;
            }
            bytes += meta.len();
            let Ok(content) = read_text(path) else {
                skipped += 1;
                continue;
            };
            for (i, line) in content.lines().enumerate() {
                if let Some(pos) = line.find(&a.query) {
                    let start = line.floor_char_boundary(pos.saturating_sub(80));
                    let excerpt: String = line[start..].chars().take(300).collect();
                    hits.push(json!({"path":rel,"line":i+1,"text":excerpt}));
                    if hits.len() >= MAX_MATCHES {
                        truncated = true;
                        break;
                    }
                }
            }
            if truncated {
                break;
            }
        }
        Ok(json!({"matches":hits,"truncated":truncated,"skipped":skipped}))
    }
}

fn read_text(path: &Path) -> Result<String> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular file"
    );
    let mut text = String::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= MAX_BYTES, "file exceeds 512 KiB");
    ensure!(!text.contains('\0'), "binary file");
    Ok(text)
}

fn save(path: &Path, text: &str) -> Result<Value> {
    ensure!(text.len() as u64 <= MAX_BYTES, "file exceeds 512 KiB");
    ensure!(!text.contains('\0'), "binary data");
    let parent = path.parent().context("missing parent directory")?;
    let existing = match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(m.is_file() && !is_link(&m), "expected a regular file");
            Some(m)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())?;
    if let Some(meta) = existing {
        temp.as_file().set_permissions(meta.permissions())?;
    }
    temp.persist(path).map_err(|e| e.error)?;
    Ok(json!({"bytes":text.len()}))
}

fn replace_block(text: &str, old: &str, new: &str) -> Result<String> {
    ensure!(!old.is_empty(), "old_text cannot be empty");
    let crlf = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
    let adapt = |s: &str| {
        if crlf {
            s.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            s.to_owned()
        }
    };
    let old = adapt(old);
    let first = text.find(&old).context("old_text not found")?;
    ensure!(text.rfind(&old) == Some(first), "old_text is not unique");
    Ok(text.replacen(&old, &adapt(new), 1))
}
