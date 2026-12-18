use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
    thread,
};

fn call(id: &str, name: &str, args: &str) -> Value {
    json!({"type":"function_call","id":format!("item_{id}"),"call_id":id,
           "name":name,"arguments":args})
}

fn completed(output: Value) -> Value {
    json!({"type":"response.completed","response":{"status":"completed","output":output}})
}

fn answer() -> Vec<Value> {
    vec![
        json!({"type":"response.output_text.delta","delta":"完成"}),
        completed(json!([{"type":"message","content":[{"type":"output_text","text":"完成"}]}])),
    ]
}

// Drive the real CLI over HTTP, with no external service or credentials.
fn config(url: &str) -> Value {
    json!({"providers":{"openai-plan":{
        "baseUrl":url, "api":"openai-responses", "apiKey":"offline",
        "models":[{"id":"gpt-6.3-astra","reasoning":true,"thinkingLevelMap":{"minimal":null,"deep":"high"},"contextWindow":272000,"input":["text","image"]},{"id":"other"}]
    }}})
}

fn assert_deployment_prompt(request: &Value) {
    let prompt = request["instructions"].as_str().unwrap();
    assert!(prompt.contains("AGENTS.md"));
    let instructions = include_str!("../../AGENTS.md");
    assert!(instructions.contains("node make.mjs hub-update"));
    assert!(instructions.contains("避免重复触发更新"));
}

fn assert_default_tools(request: &Value, web: bool) {
    assert!(request.get("tool_choice").is_none());
    assert_deployment_prompt(request);
    let specs = request["tools"].as_array().unwrap();
    for tool in specs {
        assert!(
            tool["parameters"]["properties"].is_object(),
            "{}",
            tool["name"]
        );
    }
    let specs = if web {
        assert_eq!(
            specs[6..]
                .iter()
                .map(|s| s["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "process_start",
                "process_list",
                "process_logs",
                "process_stop"
            ]
        );
        assert_eq!(specs[7]["parameters"]["properties"], json!({}));
        &specs[..6]
    } else {
        specs.as_slice()
    };
    assert_eq!(
        specs
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "list_directory",
            "read_file",
            "search_files",
            "write_file",
            "apply_patch",
            "shell"
        ]
    );
    for spec in specs {
        assert_eq!(spec["type"], "function");
        assert_eq!(spec["strict"], true);
        assert_eq!(spec["parameters"]["additionalProperties"], false);
        let field = if spec["name"] == "shell" {
            "command"
        } else {
            "path"
        };
        assert_eq!(spec["parameters"]["properties"][field]["type"], "string");
    }
    assert_eq!(request["stream"], true);
    assert_eq!(request["store"], false);
}

fn mock(events: Vec<Vec<Value>>) -> (String, std::sync::mpsc::Receiver<Value>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1/", server.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for batch in events {
            let (mut socket, _) = server.accept().unwrap();
            let mut reader = BufReader::new(&socket);
            let mut lines = reader.by_ref().lines().map(Result::unwrap);
            assert_eq!(lines.next().unwrap(), "POST /v1/responses HTTP/1.1");
            let mut length = 0;
            let mut authorized = false;
            for line in lines.take_while(|s| !s.is_empty()) {
                if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                    length = n.parse().unwrap();
                }
                authorized |= line.eq_ignore_ascii_case("authorization: Bearer offline");
            }
            assert!(authorized);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            tx.send(serde_json::from_slice::<Value>(&body).unwrap())
                .unwrap();
            if batch.is_empty() {
                // Hold this request open until the client cancels it.
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(4)))
                    .unwrap();
                let _ = socket.read(&mut [0u8; 1]);
                continue;
            }
            let sse: String = batch.iter().map(|e| format!("data: {e}\n\n")).collect();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{sse}", sse.len()).unwrap();
        }
    });
    (url, rx)
}

struct Service(std::process::Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn manifest(dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::read_dir(dir.join("harness"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "json"))
        .unwrap()
}

fn start_web(dir: &std::path::Path, args: &[&str]) -> (Service, String) {
    let state = dir.to_path_buf();
    std::fs::create_dir_all(&state).unwrap();
    if !state.join("settings.json").exists() {
        std::fs::write(state.join("settings.json"),json!({"harness":{"enabled":true,"source":"file","tools":!args.contains(&"--no-tools")}}).to_string()).unwrap();
    }
    let reservation = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = reservation.local_addr().unwrap();
    drop(reservation);
    let launch = tempfile::Builder::new()
        .prefix("launch-")
        .tempdir_in(dir)
        .unwrap()
        .keep();
    let mut proc = Service(
        Command::new(env!("CARGO_BIN_EXE_laoda-hub"))
            .current_dir(&launch)
            .env("MIOT_PROFILE", "disabled")
            .env("LAODA_AGENT", "off")
            .env("LAODA_BIND", "127.0.0.1:0")
            .env("LAODA_ADMIN_PORT", address.port().to_string())
            .env("LAODA_ADMIN_BIND", address.to_string())
            .env("LAODA_DATA_DIR", &state)
            .env_remove("HOME")
            .env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, &state)
            .env("CODEX_HOME", launch.join("other-codex"))
            .env_remove("OPENAI_API_KEY")
            .env("NO_PROXY", "127.0.0.1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let base = format!("http://{address}/");
    let mut ready = false;
    for _ in 0..300 {
        assert!(
            proc.0.try_wait().unwrap().is_none(),
            "Hub exited before management listener"
        );
        if std::net::TcpStream::connect(address).is_ok() {
            ready = true;
            break;
        }
        thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(ready, "Hub management listener not ready");
    (proc, base)
}

#[tokio::test]
async fn blank_codex_home_loads_user_catalog_and_stays_blank_after_save() {
    let dir = tempfile::tempdir().unwrap();
    let codex = dir.path().join(".codex");
    std::fs::create_dir(&codex).unwrap();
    std::fs::write(
        codex.join("models_cache.json"),
        json!({"models":[{"slug":"offline-model","context_window":128000}]}).to_string(),
    )
    .unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{}").unwrap();
    let (_service, base) = start_web(dir.path(), &[]);
    let mut settings: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(settings["proxy"]["options"]["codex_home"], "");
    settings["proxy"]["enabled"] = json!(true);
    settings["proxy"]["bind"] = json!("127.0.0.1:0");
    settings["harness"]["enabled"] = json!(true);
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{base}api/settings"))
        .header("origin", base.trim_end_matches('/'))
        .header("x-laoda-console", "1")
        .json(&settings)
        .send()
        .await
        .unwrap();
    let state: Value = response.json().await.unwrap();
    assert_eq!(state["harness"]["running"], true, "{}", state["error"]);
    let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["proxy"]["options"]["codex_home"], "");
}

#[tokio::test]
async fn appearance_is_saved_on_the_server_and_survives_a_new_launch_directory() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _) = mock(vec![]);
    std::fs::write(dir.path().join("models.json"), config(&url).to_string()).unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let (service, base) = start_web(dir.path(), &["--no-tools"]);
    let response = http
        .post(format!("{base}api/appearance"))
        .header("origin", base.trim_end_matches('/'))
        .header("x-laoda-console", "1")
        .json(&json!({"theme":"dark"}))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved["theme"], "dark");
    assert!(saved["harness"].get("workspace").is_none());
    drop(service);
    let (_service, base) = start_web(dir.path(), &["--no-tools"]);
    let state: Value = http
        .get(format!("{base}api/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["settings"]["theme"], "dark");
    assert_eq!(
        state["paths"]["data"],
        dir.path().to_string_lossy().as_ref()
    );
}

#[tokio::test]
async fn web_dialogue_cancellation_and_history() {
    let write = call(
        "create",
        "write_file",
        r#"{"path":"notes/example.txt","content":"first"}"#,
    );
    let patch = call(
        "edit",
        "apply_patch",
        r#"{"path":"notes/example.txt","old_text":"first","new_text":"second"}"#,
    );
    let read = call("read", "read_file", r#"{"path":"notes/example.txt"}"#);
    let (url, requests) = mock(vec![
        answer(),
        answer(),
        answer(),
        vec![],
        answer(),
        vec![completed(json!([write]))],
        vec![completed(json!([patch, read]))],
        answer(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut file = config(&url);
    file["providers"]["openai-plan"]["models"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"id":"other","reasoning":true}),
            json!({"id":"image-only","input":["image"]}),
        ]);
    std::fs::write(dir.path().join("models.json"), file.to_string()).unwrap();
    let (_proc, base) = start_web(dir.path(), &[]);
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .unwrap();
    let page = http.get(&base).send().await.unwrap().text().await.unwrap();
    assert!(page.contains("assets/app-") || page.contains("home-view"));
    let legacy = http
        .get(format!("{base}legacy.html"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(legacy.contains("新建对话"));
    assert!(legacy.contains("id=\"generation-menu\""));
    let post = |body: Value| {
        http.post(format!("{base}api/harness"))
            .header("origin", base.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
    };
    assert_eq!(
        post(json!({"action":"state"}))
            .header("Host", "harness.example.com")
            .header("Origin", "https://harness.example.com")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let api = async |body: Value| {
        post(body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let wait = async |id: u64| {
        for _ in 0..200 {
            let s = api(json!({"action":"state","id":id})).await;
            let chat = &s["current"];
            if chat["run"].is_null() {
                return chat.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("chat did not settle");
    };
    let send = async |id: Option<u64>, text: &str| {
        let s = api(json!({"action":"send","id":id,"text":text})).await;
        assert_eq!(s["model"], "gpt-6.3-astra");
        assert_eq!(s["provider"], "openai-plan");
        assert!(!s.to_string().contains("offline"));
        s["current"]["id"].as_u64().unwrap()
    };
    let a = send(None, "你好").await;
    assert_eq!(wait(a).await["messages"][1]["text"], "完成");
    send(Some(a), "继续").await;
    assert_eq!(wait(a).await["messages"][3]["text"], "完成");
    for model in ["unknown", "image-only"] {
        assert_eq!(
            post(json!({"action":"set_model","id":a,"model":model}))
                .send()
                .await
                .unwrap()
                .status(),
            409
        );
        assert_eq!(
            post(json!({"action":"send","text":"无效","model":model}))
                .send()
                .await
                .unwrap()
                .status(),
            409
        );
    }
    let new_chat = api(json!({"action":"send","text":"另一个对话","model":"other"})).await;
    assert_eq!(new_chat["models"], json!(["gpt-6.3-astra", "other"]));
    let b = new_chat["current"]["id"].as_u64().unwrap();
    assert_eq!(wait(b).await["model"], "other");
    let first: Vec<_> = requests.try_iter().collect();
    assert_eq!(first.len(), 3);
    for req in &first {
        assert_default_tools(req, true)
    }
    assert_eq!(first[1]["input"][0]["content"], "你好");
    assert_eq!(first[1]["input"][1]["content"][0]["text"], "完成");
    assert_eq!(first[1]["input"][2]["content"], "继续");
    assert_eq!(first[2]["input"].as_array().unwrap().len(), 1);
    assert_eq!(first[2]["model"], "other");
    assert!(first[2].get("include").is_none());
    send(Some(b), "取消此轮").await;
    let stalled = requests
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    assert_default_tools(&stalled, true);
    let state = api(json!({"action":"state","id":b})).await;
    assert_eq!(state["current"]["requests"], 1);
    assert_eq!(state["current"]["max_steps"], 64);
    assert_eq!(
        post(json!({"action":"set_model","id":b,"model":"gpt-6.3-astra"}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        post(json!({"action":"send","id":b,"text":"重复"}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    api(json!({"action":"stop","id":b,"run":state["current"]["run"]})).await;
    assert_eq!(wait(b).await["messages"][3]["role"], "notice");
    assert_eq!(wait(a).await["model"], "gpt-6.3-astra");
    api(json!({"action":"set_model","id":b,"model":"gpt-6.3-astra"})).await;
    assert_eq!(wait(b).await["model"], "gpt-6.3-astra");
    assert_eq!(new_chat["levels"]["gpt-6.3-astra"], json!({"deep":"high"}));
    assert_eq!(
        post(json!({"action":"send","id":b,"text":"无效","level":"minimal"}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        post(json!({"action":"set_generation","id":b,"level":"minimal","priority":true}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    api(json!({"action":"send","id":b,"text":"接着聊","level":"deep","priority":true})).await;
    let resumed = wait(b).await;
    assert_eq!(resumed["messages"][5]["text"], "完成");
    assert_eq!(resumed["level"], "deep");
    assert_eq!(resumed["priority"], true);
    assert_eq!(resumed["messages"][1]["model"], "other");
    assert_eq!(resumed["messages"][5]["model"], "gpt-6.3-astra");
    let last = requests.try_recv().unwrap();
    assert_default_tools(&last, true);
    assert_eq!(last["model"], "gpt-6.3-astra");
    assert_eq!(last["reasoning"]["effort"], "high");
    assert_eq!(last["service_tier"], "priority");
    assert!(first[0].get("reasoning").is_none() && first[0].get("service_tier").is_none());
    assert_eq!(last["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(
        last["input"],
        json!([
            {"role":"user","content":"另一个对话"},
            {"role":"assistant","content":"完成"},
            {"role":"user","content":"接着聊"}
        ])
    );
    send(Some(a), "测试文件操作").await;
    let edited = wait(a).await;
    assert_eq!(edited["requests"], 3);
    assert_eq!(edited["messages"][5]["name"], "write_file");
    assert_eq!(edited["messages"][6]["name"], "apply_patch");
    assert_eq!(edited["messages"][7]["name"], "read_file");
    assert_eq!(edited["messages"][8]["text"], "完成");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("files/notes/example.txt")).unwrap(),
        "second"
    );
    let rounds: Vec<_> = requests.try_iter().collect();
    assert_eq!(rounds.len(), 3);
    for req in &rounds {
        assert_default_tools(req, true)
    }
    let read_back = rounds[2]["input"].as_array().unwrap().last().unwrap();
    assert_eq!(read_back["call_id"], "read");
    let out: Value = serde_json::from_str(read_back["output"].as_str().unwrap()).unwrap();
    assert_eq!(out["result"]["content"], "second");
    let saved = std::fs::read_to_string(manifest(dir.path())).unwrap();
    let manifest: Value = serde_json::from_str(&saved).unwrap();
    let logs = dir
        .path()
        .join("harness")
        .join(manifest["directory"].as_str().unwrap());
    let log = std::fs::read_to_string(logs.join(format!("{a}.jsonl"))).unwrap();
    let messages: Vec<Value> = log
        .lines()
        .flat_map(|line| {
            let record: Value = serde_json::from_str(line).unwrap();
            record["messages"].as_array().unwrap().clone()
        })
        .collect();
    assert_eq!(json!(messages), edited["messages"]);
    assert!(!log.contains("second"));
    assert!(!log.contains("offline"));
    let list = api(json!({"action":"delete","id":b})).await;
    assert_eq!(list["chats"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn web_resumes_interrupted_turn_after_kill_with_completed_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = answer();
    first[1]["response"]["usage"] = json!({"input_tokens":100,"output_tokens":23});
    let (url, requests) = mock(vec![first, vec![], answer()]);
    std::fs::write(dir.path().join("models.json"), config(&url).to_string()).unwrap();
    let launch = || start_web(dir.path(), &["--no-tools"]);
    let timeout = std::time::Duration::from_secs(3);
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout)
        .build()
        .unwrap();
    let api = async |base: &str, body: Value| {
        let s = http
            .post(format!("{base}api/harness"))
            .header("origin", base.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(s["files"], false);
        assert_eq!(s["unsaved"], false);
        s
    };
    let wait = async |base: &str, id: u64| {
        for _ in 0..200 {
            let s = api(base, json!({"action":"state","id":id})).await;
            if s["current"]["run"].is_null() {
                return s["current"].clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("chat did not settle");
    };
    let (proc, base) = launch();
    let s = api(&base, json!({"action":"send","text":"你好"})).await;
    let id = s["current"]["id"].as_u64().unwrap();
    assert_eq!(s["context_windows"]["gpt-6.3-astra"], 272000);
    assert_eq!(wait(&base, id).await["context_tokens"], 123);
    assert_eq!(wait(&base, id).await["messages"][1]["text"], "完成");
    let req = requests.recv_timeout(timeout).unwrap();
    assert!(req.get("tools").is_none());
    assert_deployment_prompt(&req);
    api(&base, json!({"action":"set_model","id":id,"model":"other"})).await;
    let settings = api(
        &base,
        json!({"action":"set_generation","id":id,"priority":true}),
    )
    .await;
    assert_eq!(settings["current"]["priority"], true);
    api(&base, json!({"action":"send","id":id,"text":"未完成"})).await;
    requests.recv_timeout(timeout).unwrap();
    drop(proc);

    let (proc, base) = launch();
    let recovered = wait(&base, id).await;

    assert_eq!(recovered["title"], "你好");
    assert_eq!(recovered["model"], "other");
    assert_eq!(recovered["priority"], true);
    assert_eq!(recovered["level"], Value::Null);
    assert_eq!(recovered["messages"][1]["model"], "gpt-6.3-astra");
    assert_eq!(recovered["messages"][2]["text"], "未完成");
    assert_eq!(recovered["messages"].as_array().unwrap().len(), 4);
    assert_eq!(recovered["messages"][3]["role"], "assistant");
    assert_eq!(recovered["messages"][3]["text"], "完成");
    let req = requests.recv_timeout(timeout).unwrap();
    assert_deployment_prompt(&req);
    assert!(req["instructions"].as_str().unwrap().contains("服务重启"));
    assert_eq!(req["model"], "other");
    assert_eq!(req["service_tier"], "priority");
    assert_eq!(
        req["input"],
        json!([
            {"role":"user","content":"你好"},
            {"role":"assistant","content":"完成"},
            {"role":"user","content":"未完成"}
        ])
    );
    api(&base, json!({"action":"delete","id":id})).await;
    drop(proc);

    let (_proc, base) = launch();
    assert_eq!(
        api(&base, json!({"action":"state"})).await["chats"],
        json!([])
    );
}

fn handoff(summary: &str, keep: &[usize]) -> Vec<Value> {
    let text = json!({"summary":summary,"keep":keep}).to_string();
    vec![completed(
        json!([{"type":"message","content":[{"type":"output_text","text":text}]}]),
    )]
}

#[tokio::test]
async fn checkpoint_rolls_forward_pages_and_recovers_pending_user() {
    let temp = tempfile::tempdir().unwrap();
    let mut busy = answer();
    busy[1]["response"]["usage"] = json!({"total_tokens":225000});
    let (url, rx) = mock(vec![
        busy,
        handoff("主线 A", &[]),
        answer(),
        answer(),
        handoff("主线 B", &[1]),
        answer(),
    ]);
    std::fs::write(temp.path().join("models.json"), config(&url).to_string()).unwrap();
    let launch = || start_web(temp.path(), &["--no-tools"]);
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let api = async |base: &str, data: Value| {
        http.post(format!("{base}api/harness"))
            .header("origin", base.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&data)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let send = async |base: &str, id: Value, text: &str| {
        let state = api(base, json!({"action":"send","id":id,"text":text})).await;
        let id = &state["current"]["id"];
        for _ in 0..150 {
            let current = api(base, json!({"action":"state","id":id})).await["current"].take();
            if current["run"].is_null() {
                return current;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("timeout")
    };
    let (proc, base) = launch();
    let side = "无关的临时问答".repeat(1200);
    let id = send(&base, Value::Null, &side).await["id"].clone();
    let state = send(&base, id.clone(), "继续任务 A").await;
    assert_eq!(
        state["messages"][0]["checkpoint"]["summary"], "主线 A",
        "{state}"
    );
    assert_eq!(state["requests"], 1);
    let page = api(
        &base,
        json!({"action":"older","id":id,"before":state["before"]}),
    )
    .await;
    assert_eq!(page["before"], 0);
    assert_eq!(page["messages"][0]["text"], side);
    drop(proc);
    let (proc, base) = launch();
    send(&base, id.clone(), "保留这条原文").await;
    let compact = send(&base, id.clone(), "/compact 重点保留约束").await;
    assert_eq!(
        compact["messages"][0]["checkpoint"]["count"], 2,
        "{compact}"
    );
    assert!(compact["estimate"].is_number());
    assert!(compact["context_tokens"].is_null());
    drop(proc);
    let (_proc, base) = launch();
    send(&base, id, "继续开发").await;
    let requests: Vec<_> = rx.try_iter().collect();
    assert_eq!(requests.len(), 6);
    assert!(requests[1].get("tools").is_none());
    assert!(!requests[2].to_string().contains("临时问答"));
    assert_eq!(requests[3]["input"][1]["content"], "继续任务 A");
    assert!(requests[4].to_string().contains("重点保留约束"));
    assert!(requests[5].to_string().contains("主线 B"));
    assert!(!requests[5].to_string().contains("主线 A"));
    assert_eq!(requests[5]["input"][1]["content"], "保留这条原文");
    assert_eq!(requests[5]["input"][3]["content"], "继续开发");
}

#[tokio::test]
async fn web_background_task_link_logs_stop_and_history() {
    use std::time::Duration;
    let script = if cfg!(windows) {
        "[Console]::Write('ready');Start-Sleep 20"
    } else {
        "printf ready; exec sleep 20"
    };
    let start = call(
        "start",
        "process_start",
        &json!({"command":script}).to_string(),
    );
    let (url, _requests) = mock(vec![vec![completed(json!([start]))], answer()]);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("models.json"), config(&url).to_string()).unwrap();
    let (service, base) = start_web(dir.path(), &[]);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let api = async |base: &str, body: Value| {
        client
            .post(format!("{base}api/harness"))
            .header("origin", base.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let session = api(&base, json!({"action":"send","text":"test"})).await["current"]["id"]
        .as_u64()
        .unwrap();
    let state = json!({"action":"state","id":session});
    let mut data = Value::Null;
    for _ in 0..100 {
        data = api(&base, state.clone()).await;
        if data["current"]["run"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(data["current"]["messages"][2]["text"], "完成", "{data}");
    let id = data["processes"][0]["execution_id"].as_u64().unwrap();
    assert_eq!(data["current"]["messages"][1]["task"]["execution_id"], id);
    let query = json!({"action":"process_info","execution_id":id,"session":session,"logs":true});
    for _ in 0..100 {
        if api(&base, query.clone()).await["stdout"] == "ready" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    api(
        &base,
        json!({"action":"process_stop","execution_id":id,"session":session}),
    )
    .await;
    for _ in 0..100 {
        if api(&base, state.clone()).await["processes"] == json!([]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(service);
    let (_service, base) = start_web(dir.path(), &[]);
    let saved = api(&base, query).await;
    assert_eq!(saved["status"], "stopped");
    assert_eq!(saved["stdout"], "ready");
    assert_eq!(api(&base, state).await["processes"], json!([]));
}

#[tokio::test]
async fn chat_and_workspace_boundaries() {
    use std::{fs, time::Duration};
    let write = call(
        "write",
        "write_file",
        r#"{"path":"relative.txt","content":"ok"}"#,
    );
    let (url, requests) = mock(vec![
        answer(),
        vec![completed(json!([write]))],
        answer(),
        answer(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("models.json"), config(&url).to_string()).unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("AGENTS.md"), "workspace rules marker").unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let api = async |base: &str, body: Value| {
        client
            .post(format!("{base}api/harness"))
            .header("origin", base.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let wait = async |base: &str, id: &Value| {
        assert!(id.is_number());
        for _ in 0..200 {
            let s = api(base, json!({"action":"state","id":id})).await;
            if s["current"]["run"].is_null() {
                return s["current"].clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("timeout")
    };
    let (service, base) = start_web(dir.path(), &[]);
    let a = api(&base, json!({"action":"send","kind":"chat","text":"chat"})).await;
    let chat = &a["current"]["id"];
    assert_eq!(wait(&base, chat).await["kind"], "chat");
    assert!(requests.recv().unwrap().get("tools").is_none());
    let create = api(&base, json!({"action":"workspace","root":root})).await;
    let key = &create["edited"];
    assert!(key.is_number(), "{create}");
    assert!(
        api(
            &base,
            json!({"action":"send","id":chat,"workspace_id":key,"text":"bad"})
        )
        .await["error"]
            .is_string()
    );
    let b = api(
        &base,
        json!({"action":"send","workspace_id":key,"kind":"harness","text":"write"}),
    )
    .await;
    let id = &b["current"]["id"];
    assert_eq!(wait(&base, id).await["workspace_id"], *key);
    assert!(
        requests.recv().unwrap()["instructions"]
            .as_str()
            .unwrap()
            .contains("workspace rules marker")
    );
    requests.recv().unwrap();
    assert_eq!(fs::read_to_string(root.join("relative.txt")).unwrap(), "ok");
    drop(service);
    let (_service, base) = start_web(dir.path(), &[]);
    assert_eq!(wait(&base, id).await["workspace_id"], *key);
    api(&base, json!({"action":"send","id":chat,"text":"again"})).await;
    assert_eq!(wait(&base, chat).await["kind"], "chat");
    assert!(requests.recv().unwrap().get("tools").is_none());
    let moved = dir.path().join("moved");
    fs::rename(&root, &moved).unwrap();
    let retry = json!({"action":"send","id":id,"text":"bad"});
    assert!(api(&base, retry.clone()).await["error"].is_string());
    let edit = api(
        &base,
        json!({"action":"workspace","key":key,"name":"new","root":moved}),
    )
    .await;
    assert_eq!(edit["workspaces"][0]["available"], true);
    api(&base, json!({"action":"workspace","key":key,"remove":true})).await;
    assert!(api(&base, retry).await["error"].is_string());
    assert_eq!(wait(&base, id).await["title"], "write");
    assert!(moved.join("relative.txt").exists());
}
