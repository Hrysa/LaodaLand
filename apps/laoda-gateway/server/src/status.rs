use serde::Serialize;
use tokio::sync::watch;

#[derive(Clone, Default, Debug, Serialize)]
pub struct Status {
    #[serde(skip)]
    pub listening: bool,
    pub expose: Activity,
    pub certificate: Activity,
}

#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    state: &'static str,
    pub(crate) message: String,
}

impl Default for Activity {
    fn default() -> Self {
        Self::new("idle", "等待网关启动")
    }
}

impl Activity {
    pub(crate) fn new(state: &'static str, message: impl Into<String>) -> Self {
        Self {
            state,
            message: message.into(),
        }
    }
}

pub(crate) type Monitor = watch::Sender<Status>;

pub(crate) fn report(
    monitor: Option<&Monitor>,
    component: &'static str,
    stage: &'static str,
    state: &'static str,
    message: impl Into<String>,
) {
    let message = message.into();
    if state == "error" {
        tracing::warn!(target: "laoda_gateway_server::status", component, stage, "{message}");
    } else {
        tracing::info!(target: "laoda_gateway_server::status", component, stage, "{message}");
    }
    if let Some(monitor) = monitor {
        monitor.send_modify(|current| {
            let entry = if component == "expose" {
                &mut current.expose
            } else {
                &mut current.certificate
            };
            *entry = Activity::new(state, message);
        });
    }
}
