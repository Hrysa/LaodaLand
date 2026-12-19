use crate::agent::{self, DirectoryListing, DirectoryQuery, Job, Outcome, Poll, Reply, Snapshot};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, RwLock},
    time::Instant,
};
use tokio::sync::oneshot;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub name: String,
}

#[derive(Default)]
pub struct Agents {
    devices: RwLock<BTreeMap<String, Device>>,
    links: Mutex<HashMap<String, Link>>,
}

struct Link {
    instance: String,
    seen: Instant,
    directory: Option<PendingDirectory>,
    task: Option<Task>,
}

struct PendingDirectory {
    query: DirectoryQuery,
    send: oneshot::Sender<Option<DirectoryListing>>,
}

struct Task {
    run: u64,
    model: String,
    remaining: usize,
    job: Option<Job>,
    seen: Instant,
    stop: bool,
    snapshot: Snapshot,
}

impl Agents {
    pub fn new(devices: BTreeMap<String, Device>) -> Result<Self> {
        for (id, device) in &devices {
            ensure!(
                !id.is_empty()
                    && id.len() <= 48
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
                "无效的 Agent ID"
            );
            ensure!(
                !device.name.is_empty()
                    && device.name.len() <= 255
                    && !device.name.chars().any(char::is_control),
                "无效的 Agent 名称"
            );
        }
        Ok(Self {
            devices: RwLock::new(devices),
            ..Self::default()
        })
    }

    // Preserve retained devices' links and let the run loop record revoked tasks' final state.
    pub fn update_devices(&self, validated: Self) {
        let mut devices = self.devices.write().unwrap();
        let mut links = self.links.lock().unwrap();
        *devices = validated.devices.into_inner().unwrap();
        links.retain(|id, link| {
            if devices.contains_key(id) {
                return true;
            }
            link.directory = None;
            let Some(task) = link.task.as_mut() else {
                return false;
            };
            task.snapshot.outcome.get_or_insert_with(|| {
                if task.job.is_some() {
                    Outcome::Failed("终端授权已撤销，任务未派发。".into())
                } else {
                    Outcome::Failed("终端授权已撤销；终端上已开始的操作结果未知。".into())
                }
            });
            true
        });
    }

    pub fn device_list(&self) -> Vec<Value> {
        let registered = self.devices.read().unwrap();
        let links = self.links.lock().unwrap();
        registered
            .iter()
            .map(|(id, device)| {
                let online = links.get(id).is_some_and(|link| fresh(link.seen));
                let mut name = device.name.clone();
                if registered.iter().any(|(other_id, other)| {
                    other_id != id && other.name.eq_ignore_ascii_case(&device.name)
                }) {
                    let suffix = &id[id.len().saturating_sub(8)..];
                    name.push_str(&format!(" ({suffix})"));
                }
                json!({"id":id,"name":name,"online":online})
            })
            .collect()
    }

    pub(super) fn online(&self, device: &str) -> bool {
        let devices = self.devices.read().unwrap();
        devices.contains_key(device)
            && self
                .links
                .lock()
                .unwrap()
                .get(device)
                .is_some_and(|link| fresh(link.seen))
    }

    pub async fn directory(
        &self,
        device: &str,
        path: Option<String>,
        validate: bool,
    ) -> Result<DirectoryListing, &'static str> {
        if path
            .as_ref()
            .is_some_and(|p| p.is_empty() || p.len() > 4096 || p.chars().any(char::is_control))
        {
            return Err("终端目录路径无效");
        }
        let id = agent::random_hex::<16>().map_err(|_| "无法创建目录请求")?;
        let (send, receive) = oneshot::channel();
        {
            let devices = self.devices.read().unwrap();
            let mut links = self.links.lock().unwrap();
            let link = links
                .get_mut(device)
                .filter(|l| devices.contains_key(device) && fresh(l.seen))
                .ok_or("终端离线或授权已撤销")?;
            if link.directory.as_ref().is_some_and(|d| !d.send.is_closed()) {
                return Err("正在读取此终端的另一个目录，请稍后再试");
            }
            link.directory = Some(PendingDirectory {
                query: DirectoryQuery { id, path, validate },
                send,
            });
        }
        match tokio::time::timeout(std::time::Duration::from_secs(8), receive).await {
            Ok(Ok(Some(listing))) => Ok(listing),
            Ok(Ok(None)) => Err("终端目录不存在、不可访问或不在允许浏览的范围内"),
            _ => Err("终端未返回目录，请检查连接后重试"),
        }
    }

    pub(super) fn enqueue(&self, device: &str, job: Job) -> Result<(), &'static str> {
        let devices = self.devices.read().unwrap();
        let mut links = self.links.lock().unwrap();
        let link = links
            .get_mut(device)
            .filter(|link| devices.contains_key(device) && fresh(link.seen))
            .ok_or("终端离线或授权已撤销")?;
        if link.task.is_some() {
            return Err("此终端正在运行另一个任务");
        }
        link.task = Some(Task {
            run: job.run,
            model: job.model.clone(),
            remaining: job.steps.get().saturating_mul(4),
            job: Some(job),
            seen: Instant::now(),
            stop: false,
            snapshot: Snapshot::default(),
        });
        Ok(())
    }

    pub fn poll(&self, device: &str, poll: Poll) -> Option<Reply> {
        let devices = self.devices.read().unwrap();
        devices.get(device)?;
        if poll.instance.len() != 32 || !poll.instance.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let mut links = self.links.lock().unwrap();
        let link = links.entry(device.to_owned()).or_insert_with(|| Link {
            instance: poll.instance.clone(),
            seen: Instant::now(),
            directory: None,
            task: None,
        });
        if link.instance != poll.instance {
            if fresh(link.seen) || link.task.is_some() {
                return None;
            }
            link.instance = poll.instance;
            link.directory = None;
        }
        link.seen = Instant::now();
        if let Some(result) = poll.directory
            && link
                .directory
                .as_ref()
                .is_some_and(|pending| pending.query.id == result.id)
        {
            let pending = link.directory.take().unwrap();
            let _ = pending.send.send(result.listing);
        }
        let mut reply = Reply {
            directory: link
                .directory
                .as_ref()
                .filter(|d| !d.send.is_closed())
                .map(|d| d.query.clone()),
            job: None,
            stop: false,
            accepted: false,
        };
        if let Some(run) = poll.run {
            if let Some(task) = link
                .task
                .as_mut()
                .filter(|task| task.run == run && task.job.is_none())
            {
                task.seen = Instant::now();
                if let Some(snapshot) = poll.snapshot {
                    task.snapshot = snapshot;
                    reply.accepted = task.snapshot.outcome.is_some();
                }
                reply.stop = task.stop;
            } else {
                reply.stop = true;
                reply.accepted = true;
            }
        } else if let Some(task) = link.task.as_mut().filter(|task| !task.stop) {
            reply.job = task.job.take(); // Never deliver twice, even after a lost reply.
            if reply.job.is_some() {
                task.seen = Instant::now();
            }
        }
        Some(reply)
    }

    pub fn allow_model(&self, device: &str, instance: &str, run: u64, model: &str) -> bool {
        let devices = self.devices.read().unwrap();
        if !devices.contains_key(device) {
            return false;
        }
        let mut links = self.links.lock().unwrap();
        let Some(task) = links
            .get_mut(device)
            .filter(|link| link.instance == instance && fresh(link.seen))
            .and_then(|link| link.task.as_mut())
            .filter(|task| {
                task.run == run
                    && task.job.is_none()
                    && !task.stop
                    && fresh(task.seen)
                    && task.snapshot.outcome.is_none()
                    && task.model == model
                    && task.remaining > 0
            })
        else {
            return false;
        };
        task.remaining -= 1;
        true
    }

    pub(super) fn progress(&self, run: u64, stop: bool) -> Option<Snapshot> {
        let devices = self.devices.read().unwrap();
        let mut links = self.links.lock().unwrap();
        let (id, link) = links
            .iter_mut()
            .find(|(_, link)| link.task.as_ref().is_some_and(|task| task.run == run))?;
        let task = link.task.as_mut()?;
        task.stop |= stop;
        if task.snapshot.outcome.is_none() {
            task.snapshot.outcome = if task.stop && task.job.is_some() {
                Some(Outcome::Stopped)
            } else if !fresh(task.seen) {
                Some(Outcome::Failed(
                    "终端失联，任务结果未知；中枢不会自动重发。".into(),
                ))
            } else {
                None
            };
        }
        let snapshot = std::mem::take(&mut link.task.as_mut()?.snapshot);
        if snapshot.outcome.is_some() {
            if devices.contains_key(id) {
                link.task = None;
            } else {
                let id = id.clone();
                links.remove(&id);
            }
        } else {
            link.task.as_mut()?.snapshot = snapshot.clone();
        }
        Some(snapshot)
    }

    pub(super) fn abandon(&self, run: u64) {
        let devices = self.devices.read().unwrap();
        self.links.lock().unwrap().retain(|id, link| {
            if link.task.as_ref().is_some_and(|t| t.run == run) {
                link.task = None;
                return devices.contains_key(id);
            }
            true
        });
    }
}

fn fresh(time: Instant) -> bool {
    time.elapsed() < agent::CONTACT_TIMEOUT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Agents {
        Agents::new(BTreeMap::from([
            ("a".into(), Device { name: "A".into() }),
            ("b".into(), Device { name: "B".into() }),
        ]))
        .unwrap()
    }

    fn idle(instance: &str) -> Poll {
        Poll {
            instance: instance.repeat(32),
            hostname: None,
            directory: None,
            run: None,
            snapshot: None,
        }
    }

    fn job() -> Job {
        Job {
            run: 7,
            root: "/project".into(),
            prompt: "test".into(),
            history: vec![],
            model: "test".into(),
            effort: None,
            reasoning: false,
            priority: false,
            window: None,
            steps: 2.try_into().unwrap(),
        }
    }

    #[test]
    fn a_lost_delivery_is_not_reissued_even_to_the_same_agent() {
        let agents = registry();
        assert!(agents.enqueue("a", job()).is_err());
        agents.poll("a", idle("a")).unwrap();
        agents.poll("b", idle("b")).unwrap();
        agents.enqueue("a", job()).unwrap();
        assert!(agents.poll("b", idle("b")).unwrap().job.is_none());
        assert!(agents.poll("a", idle("a")).unwrap().job.is_some());
        assert!(agents.poll("a", idle("a")).unwrap().job.is_none());
        assert!(!agents.allow_model("b", &"b".repeat(32), 7, "test"));
        assert!(!agents.allow_model("a", &"e".repeat(32), 7, "test"));
        assert!(!agents.allow_model("a", &"a".repeat(32), 7, "other"));
        assert!(agents.allow_model("a", &"a".repeat(32), 7, "test"));
        agents
            .links
            .lock()
            .unwrap()
            .get_mut("a")
            .unwrap()
            .task
            .as_mut()
            .unwrap()
            .seen -= agent::CONTACT_TIMEOUT;
        assert!(matches!(
            agents.progress(7, false).unwrap().outcome,
            Some(Outcome::Failed(_))
        ));
        assert!(agents.poll("a", idle("a")).unwrap().job.is_none());
        assert!(!agents.allow_model("a", &"a".repeat(32), 7, "test"));
    }

    #[test]
    fn revocation_ends_delivered_work_without_leaving_a_live_link() {
        let agents = registry();
        agents.poll("a", idle("a")).unwrap();
        agents.poll("b", idle("b")).unwrap();
        agents.enqueue("a", job()).unwrap();
        assert!(agents.poll("a", idle("a")).unwrap().job.is_some());
        let mut retained = registry().devices.into_inner().unwrap();
        retained.remove("a");
        agents.update_devices(Agents::new(retained).unwrap());
        assert!(agents.poll("a", idle("a")).is_none());
        assert!(!agents.allow_model("a", &"a".repeat(32), 7, "test"));
        assert!(
            matches!(agents.progress(7, false).unwrap().outcome, Some(Outcome::Failed(reason)) if reason.contains("结果未知"))
        );
        assert!(!agents.links.lock().unwrap().contains_key("a"));
        assert_eq!(
            agents.device_list(),
            vec![json!({"id":"b","name":"B","online":true})]
        );
    }

    #[test]
    fn cancelling_undelivered_jobs_prevents_execution() {
        let agents = registry();
        agents.poll("a", idle("a")).unwrap();
        agents.enqueue("a", job()).unwrap();
        assert!(matches!(
            agents.progress(7, true).unwrap().outcome,
            Some(Outcome::Stopped)
        ));
        assert!(agents.poll("a", idle("a")).unwrap().job.is_none());
    }
}
