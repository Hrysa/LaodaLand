mod processes;
pub use processes::Processes;
mod files;
mod shell;

pub use shell::Shell;

use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

// The invocation owns the only strong reference. A blocking handler can
// detect when the caller dropped its future (e.g. the Web Stop button).
type Handler = Arc<dyn Fn(Value, Weak<()>) -> Result<Value> + Send + Sync>;

#[derive(Clone, Default)]
pub struct ToolRegistry {
    specs: Vec<Value>,
    handlers: HashMap<String, Handler>,
    shell: Option<Shell>,
}

impl ToolRegistry {
    /// Register an object-shaped argument type and its local implementation together.
    pub fn register<T: DeserializeOwned + JsonSchema>(
        &mut self,
        name: &str,
        description: &str,
        handler: impl Fn(T) -> Result<Value> + Send + Sync + 'static,
    ) -> Result<()> {
        self.register_blocking(name, description, move |args, _| handler(args))
    }

    fn register_blocking<T: DeserializeOwned + JsonSchema>(
        &mut self,
        name: &str,
        description: &str,
        handler: impl Fn(T, Weak<()>) -> Result<Value> + Send + Sync + 'static,
    ) -> Result<()> {
        ensure!(
            (1..=64).contains(&name.len())
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
            "invalid function name"
        );
        ensure!(!self.handlers.contains_key(name), "duplicate tool: {name}");
        let mut schema = serde_json::to_value(schemars::schema_for!(T))?;
        ensure!(
            schema["type"] == "object",
            "tool arguments must be an object"
        );
        let map = schema.as_object_mut().context("invalid schema")?;
        map.remove("$schema");
        map.remove("title");
        // Schemars omits properties for empty structs. Responses requires it even for {}.
        map.entry("properties").or_insert_with(|| json!({}));
        let strict = schema["additionalProperties"] == false
            && schema["properties"].as_object().map_or(0, |m| m.len())
                == schema["required"].as_array().map_or(0, Vec::len);
        self.specs.push(json!({
            "type":"function", "name":name, "description":description,
            "parameters":schema, "strict":strict
        }));
        self.handlers.insert(
            name.to_owned(),
            Arc::new(move |args, active| {
                let args = serde_json::from_value(args).context("invalid arguments")?;
                handler(args, active)
            }),
        );
        Ok(())
    }

    pub fn definitions(&self) -> &[Value] {
        &self.specs
    }

    pub async fn invoke(&self, name: &str, args: Value) -> Result<Value> {
        let handler = self.handlers.get(name).context("unknown tool")?.clone();
        let active = Arc::new(());
        let token = Arc::downgrade(&active);
        let result = tokio::task::spawn_blocking(move || handler(args, token))
            .await
            .context("tool execution failed")?;
        drop(active);
        result
    }
}
