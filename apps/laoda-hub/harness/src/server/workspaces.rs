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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}
impl Workspace {
    pub fn available(&self) -> bool {
        self.device.is_none()
            && !self.removed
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
    device: Option<String>,
    #[serde(default)]
    remove: bool,
}
impl Service {
    pub(super) fn workspace_record(&self, id: u64) -> Option<Workspace> {
        self.workspaces
            .lock()
            .unwrap()
            .iter()
            .find(|w| w.id == id)
            .cloned()
    }

    pub(super) async fn validate_workspace(&self, edit: &mut Edit) -> Result<(), &'static str> {
        if edit.remove {
            return Ok(());
        }
        if let Some(key) = edit.key {
            let stored = self.workspace_record(key).ok_or("工作区已变化，请刷新")?;
            if edit.device != stored.device {
                return Err("不能更换工作区所属设备");
            }
        }
        if let Some(device) = &edit.device {
            let path = edit
                .root
                .as_ref()
                .and_then(|p| p.to_str())
                .ok_or("请输入终端上的绝对路径")?;
            let listing = self
                .agents
                .directory(device, Some(path.into()), true)
                .await?;
            if !listing.selectable
                || listing.path.is_empty()
                || listing.path.len() > 4096
                || listing.path.chars().any(char::is_control)
            {
                return Err("此目录不能用作工作区");
            }
            edit.root = Some(listing.path.into());
        }
        Ok(())
    }

    pub(super) fn workspace(&self, c: &Chat) -> Result<Option<Workspace>, &'static str> {
        let Some(id) = c.workspace_id else {
            return Ok(None);
        };
        self.workspace_record(id)
            .filter(Workspace::available)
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
            if pos.is_some_and(|i| next[i].device != edit.device) {
                return Err("不能更换工作区所属设备");
            }
            let path = edit.root.ok_or("请输入绝对目录路径")?;
            let root = if let Some(device) = &edit.device {
                if !self.agents.online(device) {
                    return Err("终端离线或授权已撤销");
                }
                // Remote paths have already been canonicalized on the target OS.
                path
            } else {
                if !path.is_absolute() {
                    return Err("请输入中枢所在电脑上的绝对路径");
                }
                path.canonicalize()
                    .ok()
                    .filter(|p| p.is_dir() && p.to_str().is_some())
                    .ok_or("目录不存在或无法访问")?
            };
            if next
                .iter()
                .any(|w| !w.removed && w.id != id && w.device == edit.device && w.root == root)
            {
                return Err("该目录已关联到其他工作区");
            }
            let name = edit.name.unwrap_or_default();
            let name = if name.trim().is_empty() {
                if edit.device.is_some() {
                    root.to_str()
                        .and_then(|p| p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next())
                        .filter(|part| !part.is_empty())
                        .unwrap_or("工作区")
                } else {
                    root.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("工作区")
                }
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
                device: edit.device,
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
    pub(super) fn workspace_list(&self, devices: &[Value]) -> Vec<Value> {
        self.workspaces
            .lock()
            .unwrap()
            .iter()
            .map(|w| {
                let mut v = serde_json::json!(w);
                v["available"] = Value::Bool(
                    !w.removed
                        && w.device.as_ref().map_or_else(
                            || w.available(),
                            |device| {
                                devices
                                    .iter()
                                    .any(|d| d["id"] == device.as_str() && d["online"] == true)
                            },
                        ),
                );
                v
            })
            .collect()
    }
}
