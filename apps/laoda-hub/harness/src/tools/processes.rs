mod group;
use super::{Shell, ToolRegistry};
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::PathBuf,
    process::{Child, Stdio},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 64 * 1024;
#[derive(Default)]
struct Log {
    bytes: Vec<u8>,
    truncated: bool,
    tail: bool,
}
type Output = Arc<Mutex<Log>>;
fn drain(mut stream: impl Read, output: Output) {
    let mut buf = [0; 8192];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                output.lock().unwrap().truncated = true;
                break;
            }
        };
        let mut log = output.lock().unwrap();
        if log.tail && log.bytes.len() + n > LIMIT {
            let drop = log.bytes.len() + n - LIMIT;
            log.bytes.drain(..drop);
            log.truncated = true;
        }
        let keep = n.min(LIMIT - log.bytes.len());
        log.bytes.extend_from_slice(&buf[..keep]);
        log.truncated |= n > keep;
    }
}
struct Task {
    session: u64,
    id: u64,
    meta: Mutex<Value>,
    stop: AtomicBool,
    stdout: Output,
    stderr: Output,
}
impl Task {
    fn read(&self, logs: bool) -> Value {
        let mut v = self.meta.lock().unwrap().clone();
        if logs {
            for (key, output) in [("stdout", &self.stdout), ("stderr", &self.stderr)] {
                let log = output.lock().unwrap();
                v[key] = json!(String::from_utf8_lossy(&log.bytes));
                v[format!("{key}_truncated")] = json!(log.truncated);
            }
        }
        v
    }
}
#[derive(Clone)]
pub struct Processes {
    root: PathBuf,
    dir: PathBuf,
    live: Arc<Mutex<BTreeMap<u64, Arc<Task>>>>,
    seq: Arc<AtomicU64>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Script {
    command: String,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Target {
    execution_id: u64,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct List {}
fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}
impl Processes {
    pub fn new(root: PathBuf, dir: PathBuf) -> Self {
        Self {
            root,
            dir,
            live: Default::default(),
            seq: Arc::new(AtomicU64::new(now().as_micros() as u64)),
        }
    }
    pub fn list(&self) -> Vec<Value> {
        self.live
            .lock()
            .unwrap()
            .values()
            .map(|t| t.read(false))
            .collect()
    }
    pub fn stop(&self, session: u64, id: u64) -> Result<()> {
        let live = self.live.lock().unwrap();
        let task = live.get(&id).context("任务已结束")?;
        ensure!(
            task.session == session,
            "其他会话的任务需要用户在进程面板中停止"
        );
        task.stop.store(true, Ordering::Release);
        Ok(())
    }
    pub fn delete(&self, session: u64) -> Result<()> {
        ensure!(
            !self
                .live
                .lock()
                .unwrap()
                .values()
                .any(|t| t.session == session),
            "仍有程序运行"
        );
        let dir = self.dir.join(session.to_string());
        if dir.try_exists()? {
            fs::remove_dir_all(dir)?
        }
        Ok(())
    }
    fn path(&self, session: u64, id: u64) -> PathBuf {
        self.dir
            .join(session.to_string())
            .join(format!("{id}.json"))
    }
    fn save(&self, t: &Task) -> Result<()> {
        let path = self.path(t.session, t.id);
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut tmp, &t.read(true))?;
        tmp.persist(path)?;
        Ok(())
    }
    pub fn info(&self, session: u64, id: u64) -> Result<Value> {
        if let Some(t) = self
            .live
            .lock()
            .unwrap()
            .get(&id)
            .filter(|t| t.session == session)
        {
            return Ok(t.read(true));
        }
        let mut v: Value = serde_json::from_slice(&fs::read(self.path(session, id))?)?;
        // Never regain control from a persisted PID.
        if v["duration_ms"].is_null() {
            v["status"] = json!("lost");
            v["pids"] = json!([]);
            v["programs"] = json!([]);
            v["ports"] = json!([])
        }
        Ok(v)
    }
    pub(crate) fn at(&self, root: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            root,
            ..self.clone()
        })
    }
    pub fn scoped(
        self: &Arc<Self>,
        base: &ToolRegistry,
        session: u64,
        report: impl Fn(Value) + Send + Sync + 'static,
    ) -> Result<ToolRegistry> {
        let mut tools = base.clone();
        let Some(shell) = tools.shell else {
            return Ok(tools);
        };
        tools.handlers.remove("shell");
        tools.specs.retain(|s| s["name"] != "shell");
        let report = Arc::new(report);
        for (name, background, desc) in [
            (
                "shell",
                false,
                "Foreground, timeout 120s. Check success, exit_code, timed_out, stdout and stderr.",
            ),
            (
                "process_start",
                true,
                "Start a managed background service; returns immediately. Use instead of Start-Process or shell detachment.",
            ),
        ] {
            let mgr = self.clone();
            let report = report.clone();
            let description = format!(
                "Run a non-interactive {} script from the session working directory, no stdin. {desc} Logs capped at 64 KiB per stream.",
                shell.name()
            );
            tools.register_blocking(name, &description, move |args: Script, active| {
                mgr.start(session, shell, args.command, background, active, &*report)
            })?;
        }
        let mgr = self.clone();
        let summary: Vec<_> = self
            .list()
            .iter()
            .filter(|p| p["cwd"] == self.root.to_string_lossy().as_ref())
            .take(16)
            .map(|p| json!([p["execution_id"], p["pids"], p["ports"]]))
            .collect();
        let description = format!(
            "List current working directory tasks before starting duplicate services. At turn start [execution_id,pids,ports]: {}",
            json!(summary)
        );
        tools.register("process_list", &description, move |_: List| {
            let mut tasks = mgr.list();
            tasks.retain(|p| p["cwd"] == mgr.root.to_string_lossy().as_ref());
            for task in &mut tasks {
                task["own_session"] = json!(task["session"] == session);
                if task["session"] != session {
                    task["command"] = Value::Null;
                }
            }
            Ok(json!(tasks))
        })?;
        let mgr = self.clone();
        tools.register(
            "process_logs",
            "Read this session's task status, stdout and stderr.",
            move |t: Target| mgr.info(session, t.execution_id),
        )?;
        let mgr = self.clone();
        tools.register(
            "process_stop",
            "Request stop of this session's task tree only.",
            move |t: Target| {
                mgr.stop(session, t.execution_id)?;
                Ok(json!({"requested":true}))
            },
        )?;
        Ok(tools)
    }
    fn start(
        self: &Arc<Self>,
        session: u64,
        shell: Shell,
        command: String,
        background: bool,
        active: Weak<()>,
        report: &dyn Fn(Value),
    ) -> Result<Value> {
        ensure!(!command.trim().is_empty(), "empty command");
        ensure!(active.strong_count() > 0, "shell cancelled");
        let id = self.seq.fetch_add(1, Ordering::Relaxed);
        let t = Arc::new(Task {
            session,
            id,
            meta: Mutex::new(
                json!({"session":session,"execution_id":id,"cwd":self.root.to_string_lossy(),"command":command,"background":background,"started":now().as_millis(),"status":"starting","pids":[],"ports":[],"timed_out":false}),
            ),
            stop: AtomicBool::new(false),
            stdout: Output::default(),
            stderr: Output::default(),
        });
        if background {
            t.stdout.lock().unwrap().tail = true;
            t.stderr.lock().unwrap().tail = true;
        }
        {
            let mut live = self.live.lock().unwrap();
            ensure!(
                live.len() < 64,
                "已有 64 个活动任务，请先停止不再需要的程序"
            );
            live.insert(id, t.clone());
        }
        if let Err(e) = self.save(&t) {
            self.live.lock().unwrap().remove(&id);
            return Err(e);
        }
        if active.strong_count() == 0 {
            self.live.lock().unwrap().remove(&id);
            let _ = fs::remove_file(self.path(session, id));
            anyhow::bail!("shell cancelled")
        }
        report(t.read(false));
        let result = (|| -> Result<Value> {
            ensure!(
                active.strong_count() > 0 && !t.stop.load(Ordering::Acquire),
                "shell cancelled"
            );
            #[cfg(windows)]
            let command = match shell {
                Shell::Pwsh => format!("if ([Console]::ReadLine() -ne 'go') {{exit 1}}\n{command}"),
                Shell::Bash => format!("read -r gate && test \"$gate\" = go || exit 1\n{command}"),
            };
            let mut cmd = shell.command(&command);
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            let mut child = cmd
                .current_dir(&self.root)
                .env_remove("OPENAI_API_KEY")
                .stdin(if cfg!(windows) {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let group = group::Group::attach(&mut child).inspect_err(|_| {
                let _ = child.kill();
                let _ = child.wait();
            })?;
            {
                let mut v = t.meta.lock().unwrap();
                v["pid"] = json!(child.id());
                v["pids"] = json!([child.id()]);
                v["status"] = json!(if background { "background" } else { "running" });
            }
            let mgr = self.clone();
            let task = t.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            let initial = t.read(false);
            thread::spawn(move || {
                mgr.watch(
                    task,
                    child,
                    group,
                    active,
                    if background { None } else { Some(tx) },
                )
            });
            if background {
                Ok(initial)
            } else {
                Ok(rx.recv()?)
            }
        })();
        if let Err(e) = &result {
            self.finish(&t, "failed", Some(e.to_string()));
        }
        result
    }
    fn finish(&self, t: &Task, status: &str, error: Option<String>) {
        {
            let mut v = t.meta.lock().unwrap();
            v["status"] = json!(status);
            v["error"] = json!(error);
            v["duration_ms"] =
                json!((now().as_millis() as u64).saturating_sub(v["started"].as_u64().unwrap()));
            v["pids"] = json!([]);
            v["programs"] = json!([]);
            v["ports"] = json!([]);
        }
        if let Err(e) = self.save(t) {
            eprintln!("保存执行记录失败: {e}")
        }
        self.live.lock().unwrap().remove(&t.id);
    }
    fn watch(
        &self,
        t: Arc<Task>,
        mut child: Child,
        group: group::Group,
        active: Weak<()>,
        mut reply: Option<std::sync::mpsc::Sender<Value>>,
    ) {
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let stdout = t.stdout.clone();
        let stderr = t.stderr.clone();
        let a = thread::spawn(move || drain(out, stdout));
        let b = thread::spawn(move || drain(err, stderr));
        let start = Instant::now();
        let mut poll = start;
        let mut checkpoint = start;
        let mut observed = Vec::<String>::new();
        let mut exited = false;
        let mut forced = None;
        let status = loop {
            if forced.is_none() {
                let timeout = reply.is_some() && start.elapsed() >= Duration::from_secs(120);
                if t.stop.load(Ordering::Acquire)
                    || reply.is_some() && active.strong_count() == 0
                    || timeout
                {
                    if let Err(e) = group.stop() {
                        t.meta.lock().unwrap()["error"] = json!(e.to_string());
                        let _ = child.kill();
                    }
                    forced = Some(if timeout { "timeout" } else { "stopped" });
                }
            }
            if !exited {
                match child.try_wait() {
                    Ok(Some(s)) => {
                        exited = true;
                        let mut v = t.meta.lock().unwrap();
                        v["success"] = json!(s.success() && forced.is_none());
                        v["exit_code"] = json!(s.code());
                        v["timed_out"] = json!(forced == Some("timeout"));
                        poll = Instant::now();
                    }
                    Ok(None) => (),
                    Err(e) => {
                        let _ = group.stop();
                        self.finish(&t, "lost", Some(e.to_string()));
                        if let Some(tx) = reply {
                            let _ = tx.send(t.read(true));
                        }
                        return;
                    }
                }
            }
            if Instant::now() >= poll {
                match group.members(exited) {
                    Err(e) => {
                        let _ = group.stop();
                        let _ = child.kill();
                        let _ = child.wait();
                        t.meta.lock().unwrap()["success"] = json!(false);
                        self.finish(&t, "lost", Some(e.to_string()));
                        if let Some(tx) = reply {
                            let _ = tx.send(t.read(true));
                        }
                        return;
                    }
                    Ok(ids) => {
                        if exited && ids.is_empty() {
                            break forced.unwrap_or(if t.meta.lock().unwrap()["success"] == true {
                                "success"
                            } else {
                                "failed"
                            });
                        }
                        let ports = group::ports(&ids);
                        let names = group.names(&ids);
                        for name in &names {
                            if observed.len() < 128 && !observed.contains(name) {
                                observed.push(name.clone());
                            }
                        }
                        let mut v = t.meta.lock().unwrap();
                        v["pids"] = json!(ids);
                        v["ports"] = json!(ports);
                        v["programs"] = json!(names);
                        v["observed"] = json!(observed);
                        if exited {
                            v["status"] = json!("background");
                            t.stdout.lock().unwrap().tail = true;
                            t.stderr.lock().unwrap().tail = true;
                        }
                        drop(v);
                        if exited && let Some(tx) = reply.take() {
                            let _ = tx.send(t.read(true));
                        }
                    }
                }
                if Instant::now() >= checkpoint {
                    if let Err(e) = self.save(&t) {
                        eprintln!("执行记录快照失败: {e}")
                    }
                    checkpoint = Instant::now() + Duration::from_secs(10);
                }
                poll = Instant::now() + Duration::from_millis(800);
            }
            thread::sleep(Duration::from_millis(if exited { 150 } else { 25 }));
        };
        for _ in 0..100 {
            if a.is_finished() && b.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if !a.is_finished() {
            t.stdout.lock().unwrap().truncated = true;
        }
        if !b.is_finished() {
            t.stderr.lock().unwrap().truncated = true;
        }
        if forced.is_some() {
            t.meta.lock().unwrap()["success"] = json!(false);
        }
        self.finish(&t, status, None);
        if let Some(tx) = reply {
            let _ = tx.send(t.read(true));
        }
    }
}
