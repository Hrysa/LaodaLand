pub mod agent;
mod compact;

pub mod server;
use compact::{Budget, estimate};
pub use compact::{Checkpoint, CompactEvent};
mod config;
pub mod tools;
pub use tools::{Shell, ToolRegistry};

use anyhow::{Context, Result, bail, ensure};
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroUsize,
    sync::Arc,
    time::Duration,
};

pub const DEFAULT_MAX_STEPS: NonZeroUsize = NonZeroUsize::new(64).unwrap();

#[derive(Clone, Default)]
pub struct Conversation {
    usage: Option<u64>,
    compactions: u64,
    model: String,
    items: Vec<Value>,
    transcript: Vec<Value>,
}

impl Conversation {
    /// Restore completed question/answer pairs without provider-specific items.
    pub fn from_exchanges<'a>(exchanges: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Self {
            transcript: exchanges
                .into_iter()
                .flat_map(|(user, assistant)| {
                    [
                        json!({"role":"user","content":user}),
                        json!({"role":"assistant","content":assistant}),
                    ]
                })
                .collect(),
            ..Self::default()
        }
    }
}

#[derive(Clone)]
pub struct OpenAI {
    max_steps: NonZeroUsize,
    on_compact: Option<compact::Hook>,
    on_request: Option<Arc<dyn Fn(usize) + Send + Sync>>,
    context_windows: HashMap<String, u64>,
    on_usage: Option<Arc<dyn Fn(Option<u64>) + Send + Sync>>,
    provider: String,
    http: Client,
    endpoint: String,
    key: String,
    model: String,
    reasoning: bool,
    models: Vec<(String, bool)>,
    levels: HashMap<String, HashMap<String, String>>,
    effort: Option<String>,
    priority: bool,
}

impl OpenAI {
    pub fn new(base_url: &str, key: String, model: String) -> Result<Self> {
        ensure!(!key.trim().is_empty(), "empty OpenAI API key");
        ensure!(!model.trim().is_empty(), "empty model name");
        Ok(Self {
            max_steps: DEFAULT_MAX_STEPS,
            on_request: None,
            on_compact: None,
            context_windows: HashMap::new(),
            on_usage: None,
            provider: "OpenAI".into(),
            http: Client::builder()
                .timeout(Duration::from_secs(120))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            endpoint: format!("{}/responses", base_url.trim_end_matches('/')),
            key,
            models: vec![(model.clone(), false)],
            model,
            reasoning: false,
            levels: HashMap::new(),
            effort: None,
            priority: false,
        })
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn with_max_steps(mut self, limit: NonZeroUsize) -> Self {
        self.max_steps = limit;
        self
    }

    pub fn max_steps(&self) -> usize {
        self.max_steps.get()
    }

    pub fn on_request(mut self, report: impl Fn(usize) + Send + Sync + 'static) -> Self {
        self.on_request = Some(Arc::new(report));
        self
    }

    pub fn context_windows(&self) -> &HashMap<String, u64> {
        &self.context_windows
    }

    pub fn on_usage(mut self, report: impl Fn(Option<u64>) + Send + Sync + 'static) -> Self {
        self.on_usage = Some(Arc::new(report));
        self
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn models(&self) -> Vec<&str> {
        self.models.iter().map(|(id, _)| id.as_str()).collect()
    }

    pub fn levels(&self) -> &HashMap<String, HashMap<String, String>> {
        &self.levels
    }

    pub fn with_generation(mut self, level: Option<&str>, priority: bool) -> Option<Self> {
        self.effort = match level {
            Some(key) => Some(self.levels.get(&self.model)?.get(key)?.clone()),
            None => None,
        };
        self.priority = priority;
        Some(self)
    }

    pub fn for_model(&self, id: &str) -> Option<Self> {
        let (_, reasoning) = self.models.iter().find(|(name, _)| name == id)?;
        Some(Self {
            model: id.to_owned(),
            reasoning: *reasoning,
            effort: None,
            priority: false,
            ..self.clone()
        })
    }

    /// Chat without a preset prompt or registered functions.
    pub async fn chat(
        &self,
        history: &mut Conversation,
        prompt: &str,
        preview: impl FnMut(&str),
    ) -> Result<String> {
        self.turn(
            history,
            "",
            prompt,
            &[],
            |_, _| std::future::ready(Value::Null),
            preview,
        )
        .await
    }

    /// Use definitions and handlers from the same registry throughout a turn.
    pub async fn chat_with_tools(
        &self,
        history: &mut Conversation,
        prompt: &str,
        registry: &ToolRegistry,
        preview: impl FnMut(&str),
        report: impl Fn(&str, &str, &Value),
    ) -> Result<String> {
        self.chat_with_instructions(history, "", prompt, registry, preview, report)
            .await
    }

    async fn chat_with_instructions(
        &self,
        history: &mut Conversation,
        instructions: &str,
        prompt: &str,
        registry: &ToolRegistry,
        preview: impl FnMut(&str),
        report: impl Fn(&str, &str, &Value),
    ) -> Result<String> {
        let report = &report;
        let mut tools = registry.definitions().to_vec();
        if !tools.is_empty() {
            tools.push(json!({"type":"web_search"}));
        }
        self.turn(
            history,
            instructions,
            prompt,
            &tools,
            |name, args| async move {
                let path = if name == "shell" {
                    registry.shell().map_or("shell", Shell::name)
                } else {
                    args["path"].as_str().unwrap_or_default()
                }
                .to_owned();
                let output = match registry.invoke(&name, args).await {
                    Ok(value) if name == "shell" && value["success"] == false => {
                        let error = if value["timed_out"] == true {
                            "执行超时".to_owned()
                        } else if let Some(code) = value["exit_code"].as_i64() {
                            format!("退出码 {code}")
                        } else {
                            "执行中断".to_owned()
                        };
                        json!({"ok":false,"error":error,"result":value})
                    }
                    Ok(value) => json!({"ok":true,"result":value}),
                    Err(error) => json!({"ok":false,"error":format!("{error:#}")}),
                };
                if name == "view_image" && output["ok"] == true {
                    report(
                        &name,
                        &path,
                        &json!({"ok":true,"result":{"bytes":output["result"]["bytes"]}}),
                    );
                } else {
                    report(&name, &path, &output);
                }
                output
            },
            preview,
        )
        .await
    }

    /// Run one task with synchronous tools.
    pub async fn run(
        &self,
        instructions: &str,
        prompt: &str,
        tools: &[Value],
        mut execute: impl FnMut(&str, Value) -> Value,
        preview: impl FnMut(&str),
    ) -> Result<String> {
        self.turn(
            &mut Conversation::default(),
            instructions,
            prompt,
            tools,
            |name, args| std::future::ready(execute(&name, args)),
            preview,
        )
        .await
    }

    /// Only replay complete tool/result pairs. Reserve the last request for text.
    pub async fn turn<F: Future<Output = Value>>(
        &self,
        history: &mut Conversation,
        instructions: &str,
        prompt: &str,
        tools: &[Value],
        mut execute: impl FnMut(String, Value) -> F,
        mut preview: impl FnMut(&str),
    ) -> Result<String> {
        // Encrypted reasoning and tool items belong to the model that produced them.
        let mut input = if history.model == self.model {
            history.items.clone()
        } else {
            history.transcript.clone()
        };
        let user = json!({"role":"user", "content":prompt});
        let mut budget = Budget {
            past: input.len(),
            latest: input.len() + 1,
            overhead: estimate(tools) + estimate(instructions) + 16,
            actual: history.usage.filter(|_| history.model == self.model),
            baseline: estimate(&input) + estimate(tools) + estimate(instructions) + 16,
            forced: false,
        };
        input.push(user.clone());
        let mut seen = HashSet::new();
        // Keep binary data out of text token estimates, compaction and history.
        let mut images = HashMap::<String, Value>::new();
        let mut search = tools.iter().any(|t| t["type"] == "web_search");
        let mut sources = Vec::new();
        let limit = self.max_steps();
        for step in 1..=limit {
            let mut usage = None;
            budget.forced = false;
            let output = loop {
                budget.prepare(self, history, &mut input).await?;
                let mut request = json!({
                    "model": self.model, "input": input, "stream": true, "store": false
                });
                if !images.is_empty() {
                    for item in request["input"].as_array_mut().unwrap() {
                        if item["type"] == "function_call_output"
                            && let Some(url) =
                                item["call_id"].as_str().and_then(|id| images.get(id))
                        {
                            item["output"] =
                                json!([{"type":"input_image","image_url":url,"detail":"auto"}]);
                        }
                    }
                }
                if !instructions.is_empty() {
                    request["instructions"] = json!(instructions);
                }
                if !tools.is_empty() {
                    request["tools"] = Value::Array(
                        tools
                            .iter()
                            .filter(|t| search || t["type"] != "web_search")
                            .cloned()
                            .collect(),
                    );
                    if step == limit {
                        request["tool_choice"] = json!("none");
                    }
                }
                if let Some(effort) = &self.effort {
                    request["reasoning"] = json!({"effort": effort});
                }
                if self.priority {
                    request["service_tier"] = json!("priority");
                }
                if self.reasoning {
                    request["include"] = json!(["reasoning.encrypted_content"]);
                }
                if let Some(report) = &self.on_request {
                    report(step);
                }
                let mut streamed = false;
                match self
                    .respond(
                        &request,
                        &mut |delta| {
                            streamed = true;
                            preview(delta)
                        },
                        &mut usage,
                    )
                    .await
                {
                    Ok(out) => break out,
                    Err(e)
                        if !streamed
                            && !budget.forced
                            && e.to_string().contains("context_length_exceeded") =>
                    {
                        budget.forced = true;
                    }
                    Err(e) if !streamed && search && unsupported_search(&e.to_string()) => {
                        search = false;
                    }
                    Err(e) => return Err(e),
                }
            };
            images.clear();
            for part in output
                .iter()
                .filter(|i| i["type"] == "message")
                .filter_map(|i| i["content"].as_array())
                .flatten()
            {
                for citation in part["annotations"].as_array().into_iter().flatten() {
                    if citation["type"] == "url_citation"
                        && let Some(raw) = citation["url"].as_str()
                        && let Ok(url) = reqwest::Url::parse(raw)
                        && matches!(url.scheme(), "http" | "https")
                        && !sources.contains(&url)
                    {
                        sources.push(url);
                    }
                }
            }
            let mut calls = Vec::new();
            for item in output.iter().filter(|i| i["type"] == "function_call") {
                ensure!(
                    !tools.is_empty(),
                    "unexpected function call in text response"
                );
                let id = item["call_id"].as_str().context("missing call_id")?;
                ensure!(
                    !id.is_empty() && seen.insert(id.to_owned()),
                    "invalid or repeated call_id"
                );
                let name = item["name"].as_str().context("missing tool name")?;
                let args = item["arguments"]
                    .as_str()
                    .context("missing tool arguments")?;
                calls.push((id, name, args));
            }
            if calls.is_empty() {
                let mut text: String = output
                    .iter()
                    .filter(|i| i["type"] == "message")
                    .filter_map(|i| i["content"].as_array())
                    .flatten()
                    .filter_map(|part| part["text"].as_str().or_else(|| part["refusal"].as_str()))
                    .collect();
                ensure!(!text.trim().is_empty(), "OpenAI returned no answer");
                let mut links = String::new();
                for url in &sources {
                    if !text.contains(url.as_str()) {
                        if links.is_empty() {
                            links.push_str("\n\n来源：");
                        }
                        links.push_str(&format!("\n- <{url}>"));
                    }
                }
                if !links.is_empty() {
                    preview(&links);
                    text.push_str(&links);
                }
                input.extend(output);
                history.model.clone_from(&self.model);
                history.usage = usage;
                history.items = input;
                history.transcript.push(user);
                history
                    .transcript
                    .push(json!({"role":"assistant","content":text}));
                return Ok(text);
            }
            if step == limit {
                // A provider may ignore tool_choice. Keep previous results but
                // never execute or replay the unfulfilled calls in this output.
                history.model.clone_from(&self.model);
                history.usage = usage;
                history.items = input;
                history.transcript.push(user);
                bail!(
                    "本轮达到 {limit} 次模型请求上限。已保留此前完成的步骤，最后一批工具未执行。可在同一对话中发送“继续”，或调高 --max-steps。"
                );
            }

            // Replay the entire ordered output, including reasoning, before the results.
            let mut results = Vec::new();
            for (id, name, args) in calls {
                let mut result = match serde_json::from_str::<Value>(args) {
                    _ if !tools.iter().any(|t| t["name"] == name) => {
                        json!({"error":"unknown tool"})
                    }
                    Ok(args) if args.is_object() => execute(name.to_owned(), args).await,
                    _ => json!({"error":"expected a JSON object"}),
                };
                if name == "view_image" && result["result"]["image_url"].is_string() {
                    if images.len() < 4 {
                        images.insert(id.to_owned(), result["result"]["image_url"].take());
                        result["result"]["notice"] =
                            json!("Image shown once; use view_image again if needed.");
                    } else {
                        result = json!({"ok":false,"error":"At most four images per batch"});
                    }
                }
                results.push(json!({
                    "type":"function_call_output", "call_id":id, "output":result.to_string()
                }));
            }
            budget.latest = input.len();
            input.extend(output);
            budget.actual = usage;
            budget.baseline = estimate(&input) + budget.overhead;
            input.extend(results);
        }
        unreachable!("the final request returns before dispatching tools")
    }

    async fn respond(
        &self,
        request: &Value,
        preview: &mut impl FnMut(&str),
        actual: &mut Option<u64>,
    ) -> Result<Vec<Value>> {
        let response = self
            .http
            .post(&self.endpoint)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .bearer_auth(&self.key)
            .json(request)
            .send()
            .await
            .context("OpenAI request failed")?;
        let status = response.status();
        if !status.is_success() {
            let body = response.json::<Value>().await.unwrap_or_default();
            ensure!(
                body["error"]["code"] != "context_length_exceeded",
                "context_length_exceeded"
            );
            bail!(
                "OpenAI HTTP {status}: {}",
                body["error"]["message"]
                    .as_str()
                    .unwrap_or("request failed")
            );
        }

        let mut events = response.bytes_stream().eventsource();
        let mut items = std::collections::BTreeMap::new();
        while let Some(event) = events.next().await {
            let mut data: Value = serde_json::from_str(&event?.data)?;
            match data["type"].as_str() {
                Some("response.output_text.delta" | "response.refusal.delta") => {
                    preview(data["delta"].as_str().context("missing text delta")?);
                }
                Some("response.output_item.done") => {
                    if let Some(index) = data["output_index"].as_u64() {
                        items.insert(index, data["item"].take());
                    }
                }
                Some("response.completed") => {
                    ensure!(
                        data["response"]["status"] == "completed",
                        "invalid completion status"
                    );
                    {
                        let usage = &data["response"]["usage"];
                        *actual = usage["total_tokens"].as_u64().or_else(|| {
                            usage["input_tokens"]
                                .as_u64()?
                                .checked_add(usage["output_tokens"].as_u64()?)
                        });
                        if let Some(report) = &self.on_usage {
                            report(*actual);
                        }
                    }
                    // Some streaming providers put the items only in output_item.done.
                    let output = &mut data["response"]["output"];
                    if !items.is_empty()
                        && (output.is_null() || output.as_array().is_some_and(Vec::is_empty))
                    {
                        ensure!(
                            items.keys().copied().eq(0..items.len() as u64),
                            "missing output item"
                        );
                        return Ok(items.into_values().collect());
                    }
                    return serde_json::from_value(output.take())
                        .context("invalid response output");
                }
                Some("response.failed" | "response.incomplete" | "error") => {
                    let errors = [&data["response"]["error"], &data["error"], &data];
                    let code = errors.iter().find_map(|e| e["code"].as_str());
                    ensure!(
                        code != Some("context_length_exceeded"),
                        "context_length_exceeded"
                    );
                    let reason = errors
                        .iter()
                        .find_map(|e| e["message"].as_str())
                        .or_else(|| data["response"]["incomplete_details"]["reason"].as_str())
                        .unwrap_or("response failed");
                    if let Some(code) = code {
                        bail!("OpenAI ({code}): {reason}");
                    }
                    bail!("OpenAI: {reason}");
                }
                _ => {}
            }
        }
        bail!("OpenAI stream ended before response.completed")
    }
}

fn unsupported_search(error: &str) -> bool {
    let msg = error.to_ascii_lowercase();
    msg.contains("web_search")
        && [
            "unsupported",
            "not supported",
            "unknown tool",
            "invalid value",
            "not allowed",
        ]
        .iter()
        .any(|s| msg.contains(s))
}
