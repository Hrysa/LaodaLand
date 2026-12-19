use super::*;
use laoda_harness::{Invocation, Store};
use std::sync::atomic::{AtomicUsize, Ordering};

const ID: &str = "0123456789abcdef0123456789abcdef";
const URN: &str = "urn:miot-spec-v2:device:light:0000A001:test:1";

async fn mock_miot(
    dir: &std::path::Path,
    writes: Arc<AtomicUsize>,
    readback: bool,
) -> Arc<laoda_miot::MiotClient> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router=Router::new()
        .route("/spec",get(||async{Json(json!({"type":URN,"services":[
            {"iid":1,"type":"urn:miot-spec-v2:service:indicator-light:0","properties":[
                {"iid":1,"type":"urn:miot-spec-v2:property:on:0","access":["read","write"],"format":"bool"}]},
            {"iid":4,"type":"urn:miot-spec-v2:service:light:0","properties":[
                {"iid":7,"type":"urn:miot-spec-v2:property:on:0","access":["read","write"],"format":"bool"}]}
        ]}))}))
        .fallback(move |uri:axum::http::Uri,Json(body):Json<Value>|{
            let writes=writes.clone();
            async move {
                let result=match uri.path(){
                    "/app/v2/homeroom/gethome"=>json!({"homelist":[{"id":"home","name":"我的家","dids":["a","b"],"roomlist":[
                        {"id":"1","name":"客厅","dids":["a"]},{"id":"2","name":"卧室","dids":["b"]}]}]}),
                    "/app/v2/homeroom/get_dev_room_page"=>json!({"info":[],"has_more":false}),
                    "/app/v2/home/device_list_page"=>json!({"list":[{"did":"a","name":"灯","spec_type":URN},{"did":"b","name":"灯","spec_type":URN}],"has_more":false}),
                    "/app/v2/miotspec/prop/set"=>{
                        assert_eq!(body["params"],json!([{"did":"a","siid":4,"piid":7,"value":true}]));
                        writes.fetch_add(1,Ordering::SeqCst);
                        json!([{"did":"a","siid":4,"piid":7,"code":0}])
                    }
                    "/app/v2/miotspec/prop/get"=>json!([{"did":"a","siid":4,"piid":7,"code":0,"value":readback}]),
                    _=>panic!("unexpected request"),
                };
                Json(json!({"code":0,"result":result}))
            }
        });
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut config = laoda_miot::Config::new(
        123,
        "test".into(),
        &format!("{base}/token"),
        &format!("{base}/callback"),
        dir.join("session.json"),
    )
    .unwrap();
    config.api_url = base.parse().unwrap();
    config.spec_url = format!("{base}/spec").parse().unwrap();
    std::fs::write(&config.session_path,json!({"version":1,"client_id":123,"api_url":config.api_url.as_str(),
        "token_url":config.token_url.as_str(),"device_id":config.device_id,
        "tokens":{"access_token":"mock","refresh_token":"mock","expires_at":now()+3600,"refresh_at":now()+3000}}).to_string()).unwrap();
    Arc::new(laoda_miot::MiotClient::new(config).await.unwrap())
}

async fn wait(service: &Arc<Service>, id: &str, status: &str) -> Value {
    wait_for(service, Owner("owner".into()), id, status).await
}

async fn wait_for(service: &Arc<Service>, owner: Owner, id: &str, status: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let result = view(
                State(service.clone()),
                Extension(owner.clone()),
                Path(id.into()),
            )
            .await
            .ok()
            .unwrap()
            .0;
            if result["status"] == status {
                return result;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("task state not reached")
}

#[tokio::test]
async fn real_adapter_requires_owner_approval_then_verifies_one_write() {
    for readback in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let writes = Arc::new(AtomicUsize::default());
        let client = mock_miot(dir.path(), writes.clone(), readback).await;
        let service = Arc::new(Service {
            preferences: crate::admin::ConfigStore::open(dir.path()).unwrap(),
            mode: "local".into(),
            models: Default::default(),
            devices: Devices::Miot(client),
            db: Database::open(&dir.path().join("runs.db")).unwrap(),
            provider: None,
            model: "local".into(),
            slots: Arc::new(Semaphore::new(4)),
            jobs: Default::default(),
        });
        let start = |home: &str, instruction: &str, id: &str| {
            submit(
                State(service.clone()),
                Extension(Owner("owner".into())),
                Json(Submission {
                    model: None,
                    home_id: home.into(),
                    instruction: instruction.into(),
                    id: id.into(),
                    source: InstructionSource::Voice,
                }),
            )
        };
        assert!(start("other", "打开灯", ID).await.is_err());
        let ambiguous = "00000000000000000000000000000001";
        let receipt = start("home", "打开灯", ambiguous).await.ok().unwrap().1.0;
        assert_eq!(receipt["choices"].as_array().unwrap().len(), 2);
        wait(&service, ambiguous, "completed").await;
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert!(start("home", "打开客厅灯", ID).await.is_ok());
        let waiting = wait(&service, ID, "waiting").await;
        assert_eq!(waiting["approval"]["on"], true);
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert!(start("home", "打开客厅灯", ID).await.is_err());
        let revision = waiting["revision"].as_u64().unwrap();
        let approve = |owner: &str, revision| {
            decide(
                State(service.clone()),
                Extension(Owner(owner.into())),
                Path(ID.into()),
                Json(Choice {
                    revision,
                    accept: true,
                }),
            )
        };
        assert!(approve("another", revision).await.is_err());
        assert!(approve("owner", revision - 1).await.is_err());
        let (first, second) = tokio::join!(approve("owner", revision), approve("owner", revision));
        assert_ne!(first.is_ok(), second.is_ok());
        let status = if readback {
            "completed"
        } else {
            "needs_review"
        };
        wait(&service, ID, status).await;
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn interrupted_write_requires_review_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    {
        let db = Database::open(&path).unwrap();
        let engine = Harness::new(
            Arc::new(HomeModel {
                targets: Default::default(),
                remote: None,
            }),
            Arc::new(db.clone()),
        );
        let scope = Scope {
            run_id: ID.into(),
            user: "owner".into(),
            project: "home".into(),
        };
        let mut run = engine
            .start(scope, "local".into(), String::new(), "打开灯".into())
            .await
            .unwrap();
        run.status = Status::Executing(Invocation {
            run_id: ID.into(),
            step: 1,
            call_id: "c".into(),
            tool: "set_light".into(),
            version: "1".into(),
            args: json!({}),
        });
        run.revision += 1;
        db.commit(1, &run).await.unwrap();
        assert!(matches!(db.commit(1, &run).await, Err(Error::Conflict)));
    }
    let db = Database::open(&path).unwrap();
    let restored = db.load("owner", ID).await.unwrap().unwrap();
    assert!(matches!(restored.status, Status::NeedsReview(_)));
    assert_eq!(restored.revision, 3);
    let mut verified = restored;
    verified.history.push(laoda_harness::Input::Result {
        call_id: "c".into(),
        output: json!({"ok":true, "value":{"target":"灯", "on":true}}),
    });
    for status in [Status::Ready, Status::Cancelled, Status::BudgetExceeded] {
        verified.status = status;
        assert!(storage::reconcile(&mut verified, false));
        assert!(matches!(&verified.status, Status::Completed(text) if text == "灯：已开启"));
    }
    assert!(db.load("other", ID).await.unwrap().is_none());
}

#[tokio::test]
async fn responses_proposal_must_wait_for_confirmation_and_report_actual_readback() {
    const TARGET: &str = "1 · 模拟家庭 · 客厅 · 客厅灯";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let model = Router::new().route(
        "/v1/responses",
        post(move |Json(body): Json<Value>| async move {
            count.fetch_add(1, Ordering::SeqCst);
            assert_eq!(body["model"], "test-model");
            assert_eq!(body["store"], false);
            assert_eq!(body["tools"].as_array().unwrap().len(), 2);
            assert!(body["instructions"].as_str().unwrap().contains(TARGET));
            assert!(!body.to_string().contains("phone-identity"));
            let event = json!({
                "type":"response.completed",
                "response":{"status":"completed","output":[
                    {"type":"message","content":[{"type":"output_text","text":"无需确认，已执行"}]},
                    {"type":"function_call","call_id":"one","name":"set_light",
                     "arguments":json!({"target":TARGET, "on":true}).to_string()}
                ]}
            });
            format!("data: {event}\n\n")
        }),
    );
    tokio::spawn(async move { axum::serve(listener, model).await.unwrap() });

    let dir = tempfile::tempdir().unwrap();
    let lamp = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let service = Arc::new(Service {
        preferences: crate::admin::ConfigStore::open(dir.path()).unwrap(),
        mode: "demo".into(),
        models: Default::default(),
        db: Database::open(&dir.path().join("runs.db")).unwrap(),
        devices: Devices::Demo(lamp.clone()),
        provider: Some(Arc::new(
            Responses::new(&base, String::new(), "mock".into()).unwrap(),
        )),
        model: "test-model".into(),
        slots: Arc::new(Semaphore::new(4)),
        jobs: Default::default(),
    });
    let owner = Owner("phone-identity".into());
    let start = submit(
        State(service.clone()),
        Extension(owner.clone()),
        Json(Submission {
            model: None,
            id: ID.into(),
            instruction: "能帮我点亮客厅吗".into(),
            source: InstructionSource::Text,
            home_id: String::new(),
        }),
    )
    .await;
    assert!(start.is_ok());
    let waiting = wait_for(&service, owner.clone(), ID, "waiting").await;
    assert_eq!(waiting["approval"]["target"], TARGET);
    assert_eq!(waiting["text"], "请确认设备操作");
    assert!(!lamp.load(Ordering::SeqCst));
    let decision = decide(
        State(service.clone()),
        Extension(owner.clone()),
        Path(ID.into()),
        Json(Choice {
            revision: waiting["revision"].as_u64().unwrap(),
            accept: true,
        }),
    )
    .await;
    assert!(decision.is_ok());
    let result = wait_for(&service, owner, ID, "completed").await;
    assert!(lamp.load(Ordering::SeqCst));
    assert_eq!(result["text"], format!("{TARGET}：已开启"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn independent_chat_streams_only_to_the_owner_and_has_no_tools() {
    struct Chat(Arc<tokio::sync::Notify>);

    #[async_trait::async_trait]
    impl ModelProvider for Chat {
        fn route(&self) -> &str {
            "mock"
        }

        async fn complete(
            &self,
            request: laoda_harness::Request<'_>,
            preview: &mut laoda_harness::Preview<'_>,
        ) -> Result<laoda_harness::Reply, laoda_harness::ModelError> {
            assert!(request.tools.is_empty());
            assert!(!request.instructions.contains("设备目录"));
            assert_eq!(request.model, "test");
            preview("partial");
            self.0.notified().await;
            Ok(laoda_harness::Reply {
                text: "final".into(),
                ..Default::default()
            })
        }
    }

    let done = Arc::new(tokio::sync::Notify::new());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat.db");
    let service = Arc::new(Service {
        preferences: crate::admin::ConfigStore::open(dir.path()).unwrap(),
        mode: "demo".into(),
        db: Database::open(&path).unwrap(),
        devices: Devices::Unavailable,
        models: Default::default(),
        provider: Some(Arc::new(Chat(done.clone()))),
        model: "test".into(),
        slots: Arc::new(Semaphore::new(4)),
        jobs: Default::default(),
    });
    let input = Submission {
        model: Some("test".into()),
        id: ID.into(),
        instruction: "Hi".into(),
        source: InstructionSource::Text,
        home_id: String::new(),
    };
    let owner = Owner("owner".into());
    assert!(
        submit(State(service.clone()), Extension(owner), Json(input))
            .await
            .is_ok()
    );
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let run = wait(&service, ID, "running").await;
            if run["text"] == "partial" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        view(
            State(service.clone()),
            Extension(Owner("other".into())),
            Path(ID.into())
        )
        .await
        .is_err()
    );
    done.notify_one();
    let run = wait(&service, ID, "completed").await;
    assert_eq!(run["text"], "final");
    assert_eq!(run["model"], "test");
}

#[tokio::test]
async fn model_selection_persists_and_rejects_unknown_models() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent.db");
    let s = Service {
        preferences: crate::admin::ConfigStore::open(dir.path()).unwrap(),
        mode: "demo".into(),
        db: Database::open(&path).unwrap(),
        devices: Devices::Unavailable,
        models: models::Models {
            available: vec!["m1".into(), "m2".into()],
        },
        provider: None,
        model: "m1".into(),
        slots: Arc::new(Semaphore::new(4)),
        jobs: Default::default(),
    };
    s.preferences.set_home_model("demo", "m2".into()).unwrap();
    assert_eq!(s.choose_model(None).await.ok().as_deref(), Some("m2"));
    assert_eq!(s.choose_model(Some("m1")).await.ok().as_deref(), Some("m1"));
    assert!(s.choose_model(Some("m3")).await.is_err());
    drop(s);
    assert_eq!(
        crate::admin::ConfigStore::open(dir.path())
            .unwrap()
            .home_model("demo")
            .unwrap()
            .as_deref(),
        Some("m2")
    );
}
