//! Responses API adapter. Does not run tools or manage sessions.
use crate::upstream::{Credential, Endpoint, Upstream};
use crate::*;
use async_trait::async_trait;
use reqwest::header::HeaderMap;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

pub struct Responses {
    upstream: Arc<Upstream>,
    route: String,
    pub encrypted_reasoning: bool,
    pub max_bytes: usize,
}

impl Responses {
    pub fn new(base: &str, key: String, route: String) -> Result<Self, ModelError> {
        let auth = if key.is_empty() {
            Credential::Anonymous
        } else {
            Credential::ApiKey(key)
        };
        Self::from_upstream(Arc::new(Upstream::new(base, auth)?), route)
    }

    pub fn from_upstream(upstream: Arc<Upstream>, route: String) -> Result<Self, ModelError> {
        if route.is_empty() {
            return Err(ModelError::Protocol);
        }
        Ok(Self {
            upstream,
            route,
            encrypted_reasoning: false,
            max_bytes: 16 * 1024 * 1024,
        })
    }
}

#[async_trait]
impl ModelProvider for Responses {
    fn route(&self) -> &str {
        &self.route
    }

    async fn complete(
        &self,
        r: Request<'_>,
        preview: &mut Preview<'_>,
    ) -> Result<Reply, ModelError> {
        let body = request_body(r, self.encrypted_reasoning);
        let bytes = serde_json::to_vec(&body).map_err(|_| ModelError::Protocol)?;
        if bytes.len() > self.max_bytes {
            return Err(ModelError::TooLarge);
        }
        let mut headers = HeaderMap::new();
        headers.insert("accept", "text/event-stream".parse().unwrap());
        let mut res = self
            .upstream
            .request(Endpoint::Responses, headers, bytes, None)
            .await?;
        if !res.status().is_success() {
            return Err(ModelError::Http(res.status().as_u16()));
        }
        let mut decoder = Decoder::default();
        let mut remaining = self.max_bytes;
        while let Some(chunk) = res.chunk().await.map_err(|_| ModelError::Transport)? {
            remaining = remaining
                .checked_sub(chunk.len())
                .ok_or(ModelError::TooLarge)?;
            if let Some(reply) = decoder.feed(&chunk, preview)? {
                return Ok(reply);
            }
        }
        Err(ModelError::Incomplete)
    }
}

#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    data: Vec<u8>,
    cr: bool,
    done: BTreeMap<u64, Value>,
}

impl Decoder {
    fn feed(
        &mut self,
        bytes: &[u8],
        preview: &mut Preview<'_>,
    ) -> Result<Option<Reply>, ModelError> {
        for &b in bytes {
            let previous_cr = std::mem::replace(&mut self.cr, b == b'\r');
            if previous_cr && b == b'\n' {
                continue;
            }
            if b != b'\r' && b != b'\n' {
                self.line.push(b);
                continue;
            }
            if self.line.is_empty() && !self.data.is_empty() {
                let event: Value =
                    serde_json::from_slice(&self.data).map_err(|_| ModelError::Protocol)?;
                self.data.clear();
                match field(&event, "type")? {
                    "response.output_text.delta" => preview(field(&event, "delta")?),
                    "response.output_item.done" => {
                        let index = event["output_index"].as_u64().ok_or(ModelError::Protocol)?;
                        if self.done.insert(index, event["item"].clone()).is_some() {
                            return Err(ModelError::Protocol);
                        }
                    }
                    "response.completed" => {
                        let response = &event["response"];
                        if response.get("status").is_some_and(|s| s != "completed") {
                            return Err(ModelError::Failed);
                        }
                        let items = match response.get("output") {
                            Some(Value::Array(items))
                                if self
                                    .done
                                    .iter()
                                    .all(|(i, v)| items.get(*i as usize) == Some(v)) =>
                            {
                                items.clone()
                            }
                            None if self.done.keys().copied().eq(0..self.done.len() as u64) => {
                                std::mem::take(&mut self.done).into_values().collect()
                            }
                            _ => return Err(ModelError::Protocol),
                        };
                        let mut reply = parse_items(items)?;
                        reply.total_tokens = response["usage"]["total_tokens"].as_u64();
                        return Ok(Some(reply));
                    }
                    "response.incomplete" => return Err(ModelError::Incomplete),
                    "response.failed" | "error" => return Err(ModelError::Failed),
                    _ => {}
                }
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
                self.data.push(b'\n');
            }
            self.line.clear();
        }
        Ok(None)
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    value[key].as_str().ok_or(ModelError::Protocol)
}

pub fn request_body(r: Request<'_>, encrypted_reasoning: bool) -> Value {
    let mut input = Vec::new();
    for item in r.input {
        match item {
            Input::User(text) => input.push(serde_json::json!({"role":"user","content":text})),
            Input::Assistant(reply) => input.extend(reply.replay.iter().cloned()),
            Input::Result { call_id, output } => input.push(serde_json::json!({
                "type":"function_call_output","call_id":call_id,"output":output.to_string()
            })),
        }
    }
    let tools: Vec<_> = r.tools.iter().map(|s|serde_json::json!({
        "type":"function","name":s.name,"description":s.description,"parameters":s.parameters,"strict":false
    })).collect();
    let mut body = serde_json::json!({"model":r.model,"instructions":r.instructions,"input":input,"tools":tools,"stream":true,"store":false});
    if encrypted_reasoning {
        body["include"] = serde_json::json!(["reasoning.encrypted_content"]);
    }
    body
}

pub fn parse_items(items: Vec<Value>) -> Result<Reply, ModelError> {
    let mut reply = Reply::default();
    for item in &items {
        match field(item, "type")? {
            "function_call" => {
                if item.get("status").is_some_and(|s| s != "completed") {
                    return Err(ModelError::Incomplete);
                }
                reply.calls.push(Call {
                    id: field(item, "call_id")?.into(),
                    name: field(item, "name")?.into(),
                    arguments: field(item, "arguments")?.into(),
                });
            }
            "message" => {
                for part in item["content"].as_array().ok_or(ModelError::Protocol)? {
                    match field(part, "type")? {
                        "output_text" => reply.text.push_str(field(part, "text")?),
                        "refusal" => reply.text.push_str(field(part, "refusal")?),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    reply.replay = items;
    Ok(reply)
}
