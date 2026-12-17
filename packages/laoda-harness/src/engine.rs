use crate::*;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct Harness {
    pub limits: Limits,
    provider: Arc<dyn ModelProvider>,
    store: Arc<dyn Store>,
    tools: BTreeMap<String, (ToolSpec, Arc<dyn Tool>)>,
}

impl Harness {
    pub fn new(provider: Arc<dyn ModelProvider>, store: Arc<dyn Store>) -> Self {
        Self {
            provider,
            store,
            tools: BTreeMap::new(),
            limits: Limits::default(),
        }
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), Error> {
        let spec = tool.spec();
        if spec.name.is_empty() || spec.version.is_empty() || self.tools.contains_key(&spec.name) {
            return Err(Error::Registration);
        }
        self.tools.insert(spec.name.clone(), (spec, tool));
        Ok(())
    }

    pub async fn start(
        &self,
        scope: Scope,
        model: String,
        instructions: String,
        input: String,
    ) -> Result<Run, Error> {
        let run = Run {
            scope,
            model,
            instructions,
            history: vec![Input::User(input)],
            revision: 1,
            route: self.provider.route().to_owned(),
            status: Status::Ready,
            steps: 0,
            calls: 0,
            tokens: 0,
            deadline: now().saturating_add(self.limits.run_timeout.as_secs()),
            pending: Default::default(),
        };
        self.store.commit(0, &run).await?;
        Ok(run)
    }

    async fn save(&self, run: &mut Run, mut next: Run) -> Result<(), Error> {
        next.revision = run.revision + 1;
        self.store.commit(run.revision, &next).await?;
        *run = next;
        Ok(())
    }

    /// The host authenticates the approver and binds their decision to the displayed revision.
    pub async fn decide(&self, run: &mut Run, revision: u64, accept: bool) -> Result<(), Error> {
        let Status::Waiting { call, expires_at } = &run.status else {
            return Err(Error::Approval);
        };
        if revision != run.revision {
            return Err(Error::Approval);
        }
        let mut next = run.clone();
        if accept && now() < *expires_at && now() < run.deadline {
            next.status = Status::Approved(call.clone());
        } else {
            record(&mut next, json!({"error":"approval_denied"}));
        }
        self.save(run, next).await
    }

    /// Run until an approval, terminal status or uncertain side effect. Resume from a trusted checkpoint.
    pub async fn drive(
        &self,
        run: &mut Run,
        cancel: &CancellationToken,
        preview: &mut Preview<'_>,
    ) -> Result<(), Error> {
        if run.route != self.provider.route() {
            return Err(Error::Route);
        }
        loop {
            let mut next = run.clone();
            match &run.status {
                Status::Executing(call) => next.status = Status::NeedsReview(call.clone()),
                Status::Ready | Status::Approved(_) | Status::Waiting { .. } => {
                    if cancel.is_cancelled() {
                        next.status = Status::Cancelled;
                    } else if now() >= run.deadline {
                        next.status = Status::BudgetExceeded;
                    } else if let Status::Waiting { expires_at, .. } = run.status {
                        if now() < expires_at {
                            return Ok(());
                        }
                        record(&mut next, json!({"error":"approval_expired"}));
                    } else if let Some(call) = run.pending.front() {
                        self.dispatch(run, &mut next, call.clone(), cancel).await?;
                    } else if run.steps >= self.limits.steps || run.tokens >= self.limits.tokens {
                        next.status = Status::BudgetExceeded;
                    } else {
                        let request = Request {
                            model: &run.model,
                            instructions: &run.instructions,
                            input: &run.history,
                            tools: self
                                .tools
                                .values()
                                .filter(|(_, t)| t.visible(&run.scope))
                                .map(|(s, _)| s.clone())
                                .collect(),
                        };
                        let result = tokio::select! {
                            biased;
                            _=cancel.cancelled()=>Err(Status::Cancelled),
                            _=tokio::time::sleep(remaining(run))=>Err(Status::BudgetExceeded),
                            reply=self.provider.complete(request,preview)=>reply.map_err(Status::Failed),
                        };
                        match result {
                            Ok(reply) => self.accept_reply(&mut next, reply),
                            Err(status) => next.status = status,
                        }
                    }
                }
                _ => return Ok(()),
            }
            self.save(run, next).await?;
        }
    }

    fn accept_reply(&self, run: &mut Run, reply: Reply) {
        run.steps += 1;
        run.tokens = run
            .tokens
            .saturating_add(reply.total_tokens.unwrap_or_default());
        let mut ids = HashSet::new();
        if reply
            .calls
            .iter()
            .any(|c| c.id.is_empty() || c.name.is_empty() || !ids.insert(&c.id))
        {
            run.status = Status::Failed(ModelError::Protocol);
            return;
        }
        run.status = if reply.calls.is_empty() {
            if reply.text.trim().is_empty() {
                Status::Failed(ModelError::Protocol)
            } else {
                Status::Completed(reply.text.clone())
            }
        } else if reply.calls.len() > self.limits.calls.saturating_sub(run.calls) as usize
            || run.steps >= self.limits.steps
            || run.tokens >= self.limits.tokens
        {
            Status::BudgetExceeded
        } else {
            run.calls += reply.calls.len() as u32;
            run.pending = reply.calls.clone().into();
            Status::Ready
        };
        run.history.push(Input::Assistant(reply));
    }

    async fn dispatch(
        &self,
        run: &mut Run,
        next: &mut Run,
        call: Call,
        cancel: &CancellationToken,
    ) -> Result<(), Error> {
        let Some((spec, tool)) = self
            .tools
            .get(&call.name)
            .filter(|(_, t)| t.visible(&run.scope))
        else {
            record(next, json!({"error":"unavailable"}));
            return Ok(());
        };
        let Ok(args @ Value::Object(_)) = serde_json::from_str(&call.arguments) else {
            record(next, json!({"error":"invalid_arguments"}));
            return Ok(());
        };
        let invocation = Invocation {
            run_id: run.scope.run_id.clone(),
            step: run.steps,
            call_id: call.id,
            tool: call.name,
            version: spec.version.clone(),
            args,
        };
        let approved = matches!(&run.status,Status::Approved(c) if c==&invocation);
        match tool.authorize(&run.scope, &invocation.args) {
            Policy::Deny => record(next, json!({"error":"denied"})),
            Policy::Ask if !approved => {
                next.status = Status::Waiting {
                    call: invocation,
                    expires_at: run
                        .deadline
                        .min(now().saturating_add(self.limits.approval_timeout.as_secs())),
                };
            }
            _ => {
                // Only the winner of the durable CAS may cross this side-effect boundary.
                next.status = Status::Executing(invocation.clone());
                self.save(run, next.clone()).await?;
                if cancel.is_cancelled() || now() >= run.deadline {
                    next.status = if cancel.is_cancelled() {
                        Status::Cancelled
                    } else {
                        Status::BudgetExceeded
                    };
                    return Ok(());
                }
                let result = tokio::select! {
                    biased;
                    _=cancel.cancelled()=>Err(ToolError::Unknown),
                    _=tokio::time::sleep(self.limits.tool_timeout.min(remaining(run)))=>Err(ToolError::Unknown),
                    r=tool.execute(&run.scope,&invocation)=>r,
                };
                match result {
                    Ok(value) => {
                        let output = if value.to_string().len() > self.limits.tool_output_bytes {
                            json!({"ok":true,"output_omitted":true})
                        } else {
                            json!({"ok":true,"value":value})
                        };
                        record(next, output);
                    }
                    Err(ToolError::Rejected) => record(next, json!({"error":"rejected"})),
                    Err(ToolError::Unknown) => next.status = Status::NeedsReview(invocation),
                }
            }
        }
        Ok(())
    }
}

fn remaining(run: &Run) -> Duration {
    Duration::from_secs(run.deadline.saturating_sub(now()))
}

fn record(run: &mut Run, output: Value) {
    let call = run
        .pending
        .pop_front()
        .expect("checkpoint must contain a pending call");
    run.history.push(Input::Result {
        call_id: call.id,
        output,
    });
    run.status = Status::Ready;
}
