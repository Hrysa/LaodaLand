use crate::{MAX_BODY, error, safe_headers};
use axum::{
    body::{Body, Bytes},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

pub async fn response(
    mut upstream: reqwest::Response,
    responses: bool,
    wants_stream: bool,
) -> Response {
    let status = upstream.status();
    if status.is_server_error() {
        tracing::error!(status = status.as_u16(), "上游服务错误");
    } else if !status.is_success() {
        tracing::warn!(status = status.as_u16(), "上游返回非成功状态");
    }
    let content = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let mut headers = safe_headers(upstream.headers());
    headers.remove(header::CONTENT_ENCODING);
    headers.insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    let mut first = Vec::new();
    let mut sse = responses && status.is_success() && content.starts_with("text/event-stream");
    if responses && status.is_success() && wants_stream && !sse {
        while first.len() < 512 && !first.contains(&b'\n') {
            match upstream.chunk().await {
                Ok(Some(bytes)) => first.extend_from_slice(&bytes),
                Ok(None) => break,
                Err(err) => {
                    crate::log_transport(&err);
                    return error(StatusCode::BAD_GATEWAY, "上游响应未完整接收");
                }
            }
        }
        let prefix = String::from_utf8_lossy(&first);
        let prefix = prefix.trim_start_matches('\u{feff}').trim_start();
        sse = ["data:", "event:", ":"]
            .iter()
            .any(|s| prefix.starts_with(s));
        if !sse {
            return error(StatusCode::BAD_GATEWAY, "上游未返回 Responses 事件流");
        }
    }
    if sse {
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("text/event-stream"),
        );
    }
    let stream = async_stream::stream! {
        let mut monitor = Monitor::default();
        let mut first = Some(first);
        loop {
            let chunk = if let Some(prefix) = first.take().filter(|p| !p.is_empty()) { Ok(Some(Bytes::from(prefix))) } else { upstream.chunk().await };
            match chunk {
                Ok(Some(bytes)) => {
                    if sse {
                        if monitor.feed(&bytes).is_err() { yield Ok::<Bytes, std::io::Error>(failure("proxy_event_too_large", "上游事件超过 64 MiB")); break; }
                        yield Ok(bytes);
                        if monitor.terminal { if let Some(error) = monitor.error.take() { yield Ok(failure_value(error)); } break; }
                    } else { yield Ok::<Bytes, std::io::Error>(bytes); }
                }
                Ok(None) => {
                    if sse {
                        // Dispatch a final event even when its blank line is missing.
                        let _ = monitor.feed(b"\n\n");
                        yield Ok(Bytes::from_static(b"\n\n"));
                        if let Some(error) = monitor.error.take() { yield Ok(failure_value(error)); }
                        else if !monitor.terminal { yield Ok(failure("proxy_incomplete_stream", "上游在终止事件之前关闭了连接")); }
                    }
                    break;
                }
                Err(err) => {
                    crate::log_transport(&err);
                    if sse { yield Ok(failure("proxy_interrupted_stream", "上游事件流连接中断")); }
                    else { yield Err::<Bytes, _>(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "upstream interrupted")); }
                    break;
                }
            }
        }
    };
    (status, headers, Body::from_stream(stream)).into_response()
}

#[derive(Default)]
struct Monitor {
    pending: Vec<u8>,
    terminal: bool,
    error: Option<Value>,
}
impl Monitor {
    fn feed(&mut self, bytes: &[u8]) -> Result<(), ()> {
        self.pending.extend_from_slice(bytes);
        if self.pending.len() > MAX_BODY {
            return Err(());
        }
        // Normalize after concatenation, so CRLF split across chunks is handled.
        let mut normalized = Vec::with_capacity(self.pending.len());
        let mut at = 0;
        while at < self.pending.len() {
            if self.pending[at..].starts_with(b"\r\n") {
                normalized.push(b'\n');
                at += 2;
            } else {
                normalized.push(self.pending[at]);
                at += 1;
            }
        }
        self.pending = normalized;
        while let Some(end) = self.pending.windows(2).position(|w| w == b"\n\n") {
            let frame: Vec<_> = self.pending.drain(..end + 2).collect();
            let text = String::from_utf8_lossy(&frame);
            let data = text
                .trim_start_matches('\u{feff}')
                .lines()
                .filter_map(|line| line.strip_prefix("data:").map(str::trim_start))
                .collect::<Vec<_>>()
                .join("\n");
            if let Ok(value) = serde_json::from_str::<Value>(&data) {
                match value["type"].as_str() {
                    Some("response.completed") => self.terminal = true,
                    Some("response.failed") => {
                        tracing::error!("上游事件 response.failed");
                        self.terminal = true;
                    }
                    Some("response.incomplete") => {
                        tracing::warn!("上游事件 response.incomplete");
                        self.terminal = true;
                    }
                    Some("error") => {
                        tracing::error!("上游事件 error");
                        self.terminal = true;
                        self.error = Some(value.get("error").cloned().unwrap_or(value));
                    }
                    _ => (),
                }
            }
        }
        Ok(())
    }
}
fn failure(code: &'static str, message: &'static str) -> Bytes {
    tracing::error!("{code}: {message}");
    failure_value(json!({"code":code,"message":message}))
}
fn failure_value(error: Value) -> Bytes {
    Bytes::from(format!(
        "\n\nevent: response.failed\ndata: {}\n\n",
        json!({"type":"response.failed","response":{"status":"failed","error":error}})
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_split_crlf_and_preserves_upstream_errors() {
        let mut monitor = Monitor::default();
        monitor.feed(b"event: error\r").unwrap();
        monitor
            .feed(b"\ndata: {\"type\":\"error\",\"error\":{\"code\":\"quota\"}}\r\n\r")
            .unwrap();
        assert!(!monitor.terminal);
        monitor.feed(b"\n").unwrap();
        assert!(monitor.terminal);
        assert_eq!(monitor.error.unwrap()["code"], "quota");
    }
}
