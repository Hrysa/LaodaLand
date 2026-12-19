use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::Mutex,
    time::SystemTime,
};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{EnvFilter, Layer, layer::Context, prelude::*};

pub fn init(dir: PathBuf) {
    let console = tracing_subscriber::fmt::layer()
        .with_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()));
    tracing_subscriber::registry()
        .with(console)
        .with(Log(Mutex::new(dir)))
        .init();
    tracing::info!(target: "laoda_hub::diagnostics", "中枢诊断日志已启动");
}

// Only fixed application messages and explicitly allowed numbers. Never serialize
// span fields (request paths), arbitrary error chains or upstream payloads.
struct Record(Value);
impl Visit for Record {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0["message"] = json!(format!("{value:?}"));
        }
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if self.0["module"] == "laoda_gateway_server::status"
            && matches!(field.name(), "component" | "stage")
        {
            self.0[field.name()] = json!(value);
        }
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        if matches!(field.name(), "session" | "workspace_id" | "status" | "code") {
            self.0[field.name()] = json!(value);
        }
    }
}

struct Log(Mutex<PathBuf>);
const LIMIT: u64 = 5 * 1024 * 1024;
impl Log {
    fn append(&self, line: &[u8]) -> io::Result<()> {
        let dir = self.0.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&*dir)?;
        let path = dir.join("hub.jsonl");
        if fs::metadata(&path).is_ok_and(|m| m.len() + line.len() as u64 > LIMIT) {
            fs::rename(&path, dir.join("hub.previous.jsonl"))?;
        }
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line)
    }
}
impl<S: Subscriber> Layer<S> for Log {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        let gateway_status = meta.target() == "laoda_gateway_server::status";
        if !gateway_status
            && (!meta.target().starts_with("laoda_hub")
                || (*meta.level() > Level::WARN && meta.target() != "laoda_hub::diagnostics"))
        {
            return;
        }
        let mut record = Record(json!({
            "time_ms":SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis(),
            "level":meta.level().as_str(),"module":meta.target(),
        }));
        event.record(&mut record);
        if let Err(err) = self.append(format!("{}\n", record.0).as_bytes()) {
            eprintln!("中枢诊断日志写入失败：{err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_gateway_progress_and_error_without_auxiliary_fields() {
        let dir = tempfile::tempdir().unwrap();
        let subscriber = tracing_subscriber::registry().with(Log(Mutex::new(dir.path().into())));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "laoda_gateway_server::status", component = "expose", stage = "connected", secret = "never-log-this", "Expose connected");
            tracing::warn!(target: "laoda_gateway_server::status", component = "certificate", stage = "retry", "Certificate retry");
        });
        let log = fs::read_to_string(dir.path().join("hub.jsonl")).unwrap();
        assert!(!log.contains("never-log-this"));
        let events: Vec<Value> = log
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events[0]["component"], "expose");
        assert_eq!(events[0]["stage"], "connected");
        assert_eq!(events[1]["level"], "WARN");
        assert_eq!(events[1]["stage"], "retry");
    }

    #[test]
    fn records_only_safe_fields_and_rotates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.jsonl");
        let subscriber = tracing_subscriber::registry().with(Log(Mutex::new(dir.path().into())));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("ignored");
            tracing::error!(target:"other", "ignored");
            tracing::warn!(target:"laoda_hub_proxy", status=429u16, error="secret", "限流");
            let line = fs::read_to_string(&path).unwrap();
            assert!(!line.contains("secret"));
            let row: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(row["status"], 429);
            assert_eq!(row["message"], "限流");
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(LIMIT)
                .unwrap();
            tracing::error!(target:"laoda_hub_harness", session=12u64, "中断");
            assert_eq!(
                fs::metadata(dir.path().join("hub.previous.jsonl"))
                    .unwrap()
                    .len(),
                LIMIT
            );
            let row: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            assert_eq!(row["session"], 12);
            assert_eq!(row["level"], "ERROR");
        });
    }
}
