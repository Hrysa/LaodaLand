use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Serialize, Deserialize)]
pub struct Scope {
    pub run_id: String,
    pub user: String,
    pub project: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// Only the adapter may interpret replay. Never expose it via UI events.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<Call>,
    pub replay: Vec<Value>,
    pub total_tokens: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Input {
    User(String),
    Assistant(Reply),
    Result { call_id: String, output: Value },
}

#[derive(Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub version: String,
}

pub struct Request<'a> {
    pub model: &'a str,
    pub instructions: &'a str,
    pub input: &'a [Input],
    pub tools: Vec<ToolSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ModelError {
    #[error("upstream authentication unavailable")]
    Credential,
    #[error("upstream HTTP {0}")]
    Http(u16),
    #[error("model transport failed")]
    Transport,
    #[error("incomplete response")]
    Incomplete,
    #[error("upstream rejected response")]
    Failed,
    #[error("invalid model output")]
    Protocol,
    #[error("request or response exceeds limit")]
    TooLarge,
}

pub type Preview<'a> = dyn FnMut(&str) + Send + 'a;

#[expect(
    clippy::double_must_use,
    reason = "async_trait adds must_use to boxed futures"
)]
#[async_trait]
pub trait ModelProvider: Send + Sync {
    /// Stable, non-secret route identifier. Change it when switching accounts or endpoints.
    fn route(&self) -> &str;
    /// Dropping the future must stop consuming the stream. Return only a verified final reply.
    async fn complete(
        &self,
        request: Request<'_>,
        preview: &mut Preview<'_>,
    ) -> Result<Reply, ModelError>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Allow,
    Ask,
    Deny,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub run_id: String,
    pub step: u32,
    pub call_id: String,
    pub tool: String,
    pub version: String,
    pub args: Value,
}

pub enum ToolError {
    /// The executor knows the operation did not take effect.
    Rejected,
    /// The operation may already have taken effect. Do not retry.
    Unknown,
}

#[expect(
    clippy::double_must_use,
    reason = "async_trait adds must_use to boxed futures"
)]
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    fn visible(&self, scope: &Scope) -> bool;
    /// Validate all arguments (including unknown fields) and check current permissions.
    fn authorize(&self, scope: &Scope, args: &Value) -> Policy;
    /// Use (run_id, step, call_id) as the device idempotency key.
    async fn execute(&self, scope: &Scope, call: &Invocation) -> Result<Value, ToolError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Ready,
    Waiting { call: Invocation, expires_at: u64 },
    Approved(Invocation),
    Executing(Invocation),
    NeedsReview(Invocation),
    Completed(String),
    Cancelled,
    BudgetExceeded,
    Failed(ModelError),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Run {
    pub scope: Scope,
    pub route: String,
    pub model: String,
    pub instructions: String,
    pub history: Vec<Input>,
    pub revision: u64,
    pub status: Status,
    pub steps: u32,
    pub calls: u32,
    pub tokens: u64,
    pub deadline: u64,
    pub(crate) pending: std::collections::VecDeque<Call>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("checkpoint conflict; reload before continuing")]
    Conflict,
    #[error("checkpoint storage failed")]
    Storage,
    #[error("wrong provider route")]
    Route,
    #[error("invalid or stale approval")]
    Approval,
    #[error("invalid tool registration")]
    Registration,
}

#[expect(
    clippy::double_must_use,
    reason = "async_trait adds must_use to boxed futures"
)]
#[async_trait]
pub trait Store: Send + Sync {
    /// Atomically persist next only if the saved revision equals expected.
    /// A missing run has revision 0. Reject stale writes with Error::Conflict.
    async fn commit(&self, expected: u64, next: &Run) -> Result<(), Error>;
}

pub struct Limits {
    pub steps: u32,
    pub calls: u32,
    pub tokens: u64,
    pub tool_output_bytes: usize,
    pub tool_timeout: Duration,
    pub approval_timeout: Duration,
    pub run_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            steps: 12,
            calls: 24,
            tokens: 200_000,
            tool_output_bytes: 32_768,
            tool_timeout: Duration::from_secs(30),
            approval_timeout: Duration::from_secs(300),
            run_timeout: Duration::from_secs(900),
        }
    }
}
