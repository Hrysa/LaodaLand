use async_trait::async_trait;
use laoda_harness::*;
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

#[derive(Default)]
struct Memory(Mutex<Option<Run>>);

impl Memory {
    fn load(&self) -> Run {
        let saved = serde_json::to_vec(self.0.lock().unwrap().as_ref().unwrap()).unwrap();
        serde_json::from_slice(&saved).unwrap()
    }
}

#[async_trait]
impl Store for Memory {
    async fn commit(&self, expected: u64, next: &Run) -> Result<(), Error> {
        let mut db = self.0.lock().unwrap();
        if db.as_ref().map_or(0, |r| r.revision) != expected {
            return Err(Error::Conflict);
        }
        assert_eq!(expected + 1, next.revision);
        *db = Some(next.clone());
        Ok(())
    }
}

pub struct Sensor {
    pub policy: Policy,
    pub count: AtomicUsize,
    pub block: bool,
}
#[async_trait]
impl Tool for Sensor {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "temperature".into(),
            version: "1".into(),
            description: "Read a temperature".into(),
            parameters: json!({"type":"object","properties":{"room":{"type":"string"}},"required":["room"],"additionalProperties":false}),
        }
    }
    fn visible(&self, scope: &Scope) -> bool {
        scope.user == "alice"
    }
    fn authorize(&self, _: &Scope, args: &Value) -> Policy {
        if *args == json!({"room":"study"}) {
            self.policy
        } else {
            Policy::Deny
        }
    }
    async fn execute(&self, _: &Scope, _: &Invocation) -> Result<Value, ToolError> {
        self.count.fetch_add(1, SeqCst);
        if self.block {
            std::future::pending().await
        } else {
            Ok(json!(22.5))
        }
    }
}

struct Fake(Vec<Call>);
#[async_trait]
impl ModelProvider for Fake {
    fn route(&self) -> &str {
        "offline"
    }
    async fn complete(
        &self,
        req: Request<'_>,
        preview: &mut Preview<'_>,
    ) -> Result<Reply, ModelError> {
        assert_eq!(req.instructions, "instructions");
        if req.input.len() == 1 {
            Ok(Reply {
                calls: self.0.clone(),
                ..Default::default()
            })
        } else {
            assert_eq!(req.input.len(), 2 + self.0.len());
            for (idx, call) in self.0.iter().enumerate() {
                let Input::Result { call_id, .. } = &req.input[2 + idx] else {
                    panic!()
                };
                assert_eq!(call_id, &call.id);
            }
            preview("answer");
            Ok(Reply {
                text: "answer".into(),
                ..Default::default()
            })
        }
    }
}

fn call(id: &str) -> Call {
    Call {
        id: id.into(),
        name: "temperature".into(),
        arguments: json!({"room":"study"}).to_string(),
    }
}
async fn setup(
    calls: Vec<Call>,
    policy: Policy,
    block: bool,
) -> (Harness, Arc<Memory>, Arc<Sensor>, Run) {
    let db = Arc::new(Memory::default());
    let tool = Arc::new(Sensor {
        policy,
        count: AtomicUsize::new(0),
        block,
    });
    let mut h = Harness::new(Arc::new(Fake(calls)), db.clone());
    h.register(tool.clone()).unwrap();
    let r = h
        .start(
            Scope {
                run_id: "1".into(),
                user: "alice".into(),
                project: "home".into(),
            },
            "model".into(),
            "instructions".into(),
            "hello".into(),
        )
        .await
        .unwrap();
    (h, db, tool, r)
}
async fn drive(h: &Harness, r: &mut Run) {
    h.drive(r, &CancellationToken::new(), &mut |_| {})
        .await
        .unwrap();
}

#[tokio::test]
async fn two_steps_one_execution_one_answer() {
    let (h, db, t, mut r) = setup(vec![call("a")], Policy::Allow, false).await;
    let mut text = String::new();
    h.drive(&mut r, &CancellationToken::new(), &mut |s| text.push_str(s))
        .await
        .unwrap();
    let mut restored = db.load();
    drive(&h, &mut restored).await;
    assert_eq!(t.count.load(SeqCst), 1);
    assert_eq!(text, "answer");
    assert_eq!(r.steps, 2);
    assert_eq!(restored.status, Status::Completed(text));
    let Input::Result { output, .. } = &restored.history[2] else {
        panic!()
    };
    assert_eq!(output["value"], 22.5);
}

#[tokio::test]
async fn resume_approval_and_only_one_worker_can_execute() {
    let (h, db, t, mut r) = setup(vec![call("a")], Policy::Ask, false).await;
    drive(&h, &mut r).await;
    assert!(matches!(r.status, Status::Waiting { .. }));
    assert_eq!(t.count.load(SeqCst), 0);
    let mut resumed = db.load();
    h.decide(&mut resumed, r.revision, true).await.unwrap();
    assert!(matches!(
        h.decide(&mut resumed, r.revision, true).await,
        Err(Error::Approval)
    ));
    let mut duplicate = db.load();
    let cancel = CancellationToken::new();
    let mut p = |_: &str| {};
    let mut q = |_: &str| {};
    let (a, b) = tokio::join!(
        h.drive(&mut resumed, &cancel, &mut p),
        h.drive(&mut duplicate, &cancel, &mut q)
    );
    assert!(matches!(
        (a, b),
        (Ok(()), Err(Error::Conflict)) | (Err(Error::Conflict), Ok(()))
    ));
    assert_eq!(t.count.load(SeqCst), 1);
}

#[tokio::test]
async fn rejected_then_malformed_then_unknown() {
    let mut bad = call("b");
    bad.arguments = "[]".into();
    let mut unknown = call("c");
    unknown.name = "other".into();
    let (h, _, t, mut r) = setup(vec![call("a"), bad, unknown], Policy::Ask, false).await;
    drive(&h, &mut r).await;
    let rev = r.revision;
    h.decide(&mut r, rev, false).await.unwrap();
    drive(&h, &mut r).await;
    assert_eq!(t.count.load(SeqCst), 0);
    assert_eq!(r.status, Status::Completed("answer".into()));
    for (item, expected) in
        r.history[2..5]
            .iter()
            .zip(["approval_denied", "invalid_arguments", "unavailable"])
    {
        assert!(matches!(item,Input::Result{output,..} if output["error"]==expected));
    }
}

#[tokio::test]
async fn expired_approval_does_not_execute() {
    let (mut h, _, t, mut r) = setup(vec![call("a")], Policy::Ask, false).await;
    h.limits.approval_timeout = std::time::Duration::ZERO;
    drive(&h, &mut r).await;
    assert_eq!(t.count.load(SeqCst), 0);
    assert!(
        matches!(&r.history[2],Input::Result{output,..} if output["error"]=="approval_expired")
    );
}

#[tokio::test]
async fn duplicate_call_ids_in_batch_reject_entire_step() {
    let (h, _, t, mut r) = setup(vec![call("a"), call("a")], Policy::Allow, false).await;
    drive(&h, &mut r).await;
    assert_eq!(r.status, Status::Failed(ModelError::Protocol));
    assert_eq!(t.count.load(SeqCst), 0);
}

#[tokio::test]
async fn budget_rejects_entire_batch() {
    let (mut h, _, t, mut r) = setup(vec![call("a"), call("b")], Policy::Allow, false).await;
    h.limits.calls = 1;
    drive(&h, &mut r).await;
    assert_eq!(r.status, Status::BudgetExceeded);
    assert_eq!(t.count.load(SeqCst), 0);
}

#[tokio::test]
async fn cancellation_before_model_request() {
    let (h, _, t, mut r) = setup(vec![call("a")], Policy::Allow, false).await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    h.drive(&mut r, &cancel, &mut |_| {}).await.unwrap();
    assert_eq!(r.status, Status::Cancelled);
    assert_eq!(r.steps, 0);
    assert_eq!(t.count.load(SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn crash_with_unconfirmed_effect_is_not_replayed() {
    let (h, db, t, mut r) = setup(vec![call("a")], Policy::Allow, true).await;
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), drive(&h, &mut r))
            .await
            .is_err()
    );
    let mut restored = db.load();
    assert!(matches!(restored.status, Status::Executing(_)));
    drive(&h, &mut restored).await;
    assert!(matches!(restored.status, Status::NeedsReview(_)));
    assert_eq!(t.count.load(SeqCst), 1);
}
