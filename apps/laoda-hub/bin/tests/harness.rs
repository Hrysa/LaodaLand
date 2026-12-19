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

// Exercise the actual Hub Proxy with an offline upstream and native Codex catalog.
fn configure_proxy(dir: &std::path::Path, url: &str) {
    let codex = dir.join(".codex");
    std::fs::create_dir(&codex).unwrap();
    std::fs::write(
        codex.join("config.toml"),
        format!(
            r#"
model_provider = "offline"
[model_providers.offline]
base_url = {url:?}
experimental_bearer_token = "offline"
"#
        ),
    )
    .unwrap();
    std::fs::write(codex.join("models_cache.json"), json!({"models":[
        {"slug":"gpt-6.3-astra","supported_reasoning_levels":["high"],"context_window":272000,"input_modalities":["text","image"]},
        {"slug":"other"},
        {"slug":"image-only","visibility":"hide"}
    ]}).to_string()).unwrap();
    std::fs::write(
        dir.join("config.json"),
        json!({
            "proxy":{"enabled":true,"bind":"127.0.0.1:0","options":{"codex_home":codex}},
            "harness":{"enabled":true}
        })
        .to_string(),
    )
    .unwrap();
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
    let (search, specs) = specs.split_last().unwrap();
    assert_eq!(search, &json!({"type":"web_search"}));
    for tool in specs {
        assert!(
            tool["parameters"]["properties"].is_object(),
            "{}",
            tool["name"]
        );
    }
    let specs = if web {
        assert_eq!(
            specs[7..]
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
        assert_eq!(specs[8]["parameters"]["properties"], json!({}));
        &specs[..7]
    } else {
        specs
    };
    assert_eq!(
        specs
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "list_directory",
            "read_file",
            "view_image",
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
    std::fs::read_dir(dir.join("data/harness"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "json"))
        .unwrap()
}

struct Web {
    url: String,
    http: reqwest::Client,
}
impl std::fmt::Display for Web {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.url)
    }
}
async fn start_web(dir: &std::path::Path) -> (Service, Web) {
    let state = dir.to_path_buf();
    std::fs::create_dir_all(&state).unwrap();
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
            .env_remove("LAODA_BIND")
            .env_remove("LAODA_SUPERVISOR_READY")
            .env_remove("LAODA_SUPERVISOR_PID")
            .env_remove("LAODA_GATEWAY_ADMIN_PASSWORD")
            .env("LAODA_HTTPS_BIND", address.to_string())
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
    let base = format!("https://{address}/");
    let cert_path = state.join("data/tls/self-signed/localhost/cert.pem");
    let mut ready = false;
    for _ in 0..300 {
        assert!(
            proc.0.try_wait().unwrap().is_none(),
            "Hub exited before management listener"
        );
        if cert_path.is_file() && std::net::TcpStream::connect(address).is_ok() {
            ready = true;
            break;
        }
        thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(ready, "Hub management listener not ready");
    let cert = reqwest::Certificate::from_pem(&std::fs::read(cert_path).unwrap()).unwrap();
    let builder = || {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(6))
            .add_root_certificate(cert.clone())
    };
    let guest = builder().build().unwrap();
    assert_eq!(
        guest
            .get(format!("{base}api/state"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert!(
        guest
            .get(&base)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
            .contains("data-session=\"login\"")
    );
    let password = std::fs::read_to_string(state.join("data/identity/initial-password")).unwrap();
    let response = guest
        .post(format!("{base}api/gateway-admin/login"))
        .header("origin", base.trim_end_matches('/'))
        .header("x-laoda-console", "1")
        .json(&json!({"name":"admin","password":password}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let cookie = response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("cookie", cookie.parse().unwrap());
    let http = builder().default_headers(headers).build().unwrap();
    (proc, Web { url: base, http })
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
    let path = dir.path().join("config.json");
    std::fs::write(&path, "{}").unwrap();
    let (_service, base) = start_web(dir.path()).await;
    let mut settings: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(settings["proxy"]["options"]["codex_home"], "");
    settings["proxy"]["enabled"] = json!(true);
    settings["proxy"]["bind"] = json!("127.0.0.1:0");
    settings["harness"]["enabled"] = json!(true);
    let response = base
        .http
        .post(format!("{base}api/settings"))
        .header("origin", base.url.trim_end_matches('/'))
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
    let (service, base) = start_web(dir.path()).await;
    let response = base
        .http
        .post(format!("{base}api/appearance"))
        .header("origin", base.url.trim_end_matches('/'))
        .header("x-laoda-console", "1")
        .json(&json!({"theme":"dark"}))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["theme"], "dark");
    assert!(saved["harness"].get("workspace").is_none());
    drop(service);
    let (_service, base) = start_web(dir.path()).await;
    let state: Value = base
        .http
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
    configure_proxy(dir.path(), &url);
    let (_proc, base) = start_web(dir.path()).await;
    let page = base
        .http
        .get(&base.url)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("assets/app-"));
    for retired in [
        "legacy.html",
        "hub.js",
        "harness.js",
        "configuration.js",
        "hub.css",
    ] {
        let response = base
            .http
            .get(format!("{base}{retired}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404, "{retired}");
    }
    let post = |body: Value| {
        base.http
            .post(format!("{base}api/harness"))
            .header("origin", base.url.trim_end_matches('/'))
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
        421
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
        assert_eq!(s["provider"], "hub-proxy");
        assert!(!s.to_string().contains("Bearer"));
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
    assert_eq!(new_chat["levels"]["gpt-6.3-astra"], json!({"high":"high"}));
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
    api(json!({"action":"send","id":b,"text":"接着聊","level":"high","priority":true})).await;
    let resumed = wait(b).await;
    assert_eq!(resumed["messages"][5]["text"], "完成");
    assert_eq!(resumed["level"], "high");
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
        .join("data/harness")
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
    configure_proxy(dir.path(), &url);
    let launch = || start_web(dir.path());
    let timeout = std::time::Duration::from_secs(3);
    let api = async |base: &Web, body: Value| {
        let s = base
            .http
            .post(format!("{base}api/harness"))
            .header("origin", base.url.trim_end_matches('/'))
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
        assert_eq!(s["files"], true);
        assert_eq!(s["unsaved"], false);
        s
    };
    let wait = async |base: &Web, id: u64| {
        for _ in 0..200 {
            let s = api(base, json!({"action":"state","id":id})).await;
            if s["current"]["run"].is_null() {
                return s["current"].clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("chat did not settle");
    };
    let (proc, base) = launch().await;
    let s = api(&base, json!({"action":"send","text":"你好"})).await;
    let id = s["current"]["id"].as_u64().unwrap();
    assert_eq!(s["context_windows"]["gpt-6.3-astra"], 272000);
    assert_eq!(wait(&base, id).await["context_tokens"], 123);
    assert_eq!(wait(&base, id).await["messages"][1]["text"], "完成");
    let req = requests.recv_timeout(timeout).unwrap();
    assert_default_tools(&req, true);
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

    let (proc, base) = launch().await;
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

    let (_proc, base) = launch().await;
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
    configure_proxy(temp.path(), &url);
    let launch = || start_web(temp.path());
    let api = async |base: &Web, data: Value| {
        base.http
            .post(format!("{base}api/harness"))
            .header("origin", base.url.trim_end_matches('/'))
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
    let send = async |base: &Web, id: Value, text: &str| {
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
    let (proc, base) = launch().await;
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
    let (proc, base) = launch().await;
    send(&base, id.clone(), "保留这条原文").await;
    let compact = send(&base, id.clone(), "/compact 重点保留约束").await;
    assert_eq!(
        compact["messages"][0]["checkpoint"]["count"], 2,
        "{compact}"
    );
    assert!(compact["estimate"].is_number());
    assert!(compact["context_tokens"].is_null());
    drop(proc);
    let (_proc, base) = launch().await;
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
    configure_proxy(dir.path(), &url);
    let (service, base) = start_web(dir.path()).await;
    let api = async |base: &Web, body: Value| {
        base.http
            .post(format!("{base}api/harness"))
            .header("origin", base.url.trim_end_matches('/'))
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
    let (_service, base) = start_web(dir.path()).await;
    let saved = api(&base, query).await;
    assert_eq!(saved["status"], "stopped");
    assert_eq!(saved["stdout"], "ready");
    assert_eq!(api(&base, state).await["processes"], json!([]));
}

#[tokio::test]
async fn workspace_explorer_lists_directories_for_same_origin_admin_only() {
    let home = tempfile::tempdir().unwrap();
    let projects = home.path().join("projects");
    std::fs::create_dir_all(projects.join("测试项目")).unwrap();
    std::fs::create_dir(projects.join("alpha")).unwrap();
    let file = projects.join("notes.txt");
    std::fs::write(&file, "not returned").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(projects.join("alpha"), projects.join("link")).unwrap();
    let (_service, base) = start_web(home.path()).await;
    let endpoint = format!("{base}api/explorer");
    let browse = async |query: Value| {
        base.http
            .post(&endpoint)
            .header("origin", base.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&query)
            .send()
            .await
            .unwrap()
    };
    let response = browse(json!({})).await.error_for_status().unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let data: Value = response.json().await.unwrap();
    assert_eq!(data["path"], json!(home.path().canonicalize().unwrap()));
    let projects_path = data["directories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dir| dir["name"] == "projects")
        .unwrap()["path"]
        .clone();
    let data: Value = browse(json!({"path": projects_path}))
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(data["parent"], json!(home.path().canonicalize().unwrap()));
    let children = data["directories"].as_array().unwrap();
    assert_eq!(
        children
            .iter()
            .map(|d| d["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["alpha", "测试项目"]
    );
    let leaf: Value = browse(json!({"path": children[1]["path"]}))
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(leaf["parent"], projects_path);
    assert_eq!(leaf["directories"], json!([]));
    for (path, status) in [
        (json!("projects"), 400),
        (json!(file), 404),
        (json!(projects.join("missing")), 404),
    ] {
        assert_eq!(browse(json!({"path":path})).await.status(), status);
    }
    let guest = reqwest::Client::builder()
        .no_proxy()
        .add_root_certificate(
            reqwest::Certificate::from_pem(
                &std::fs::read(home.path().join("data/tls/self-signed/localhost/cert.pem"))
                    .unwrap(),
            )
            .unwrap(),
        )
        .build()
        .unwrap();
    assert_eq!(
        guest
            .post(&endpoint)
            .header("origin", base.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    for origin in [None, Some("https://example.invalid")] {
        let mut request = base
            .http
            .post(&endpoint)
            .header("x-laoda-console", "1")
            .json(&json!({}));
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        assert_eq!(request.send().await.unwrap().status(), 403);
    }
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
    configure_proxy(dir.path(), &url);
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("AGENTS.md"), "workspace rules marker").unwrap();
    let api = async |base: &Web, body: Value| {
        base.http
            .post(format!("{base}api/harness"))
            .header("origin", base.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let wait = async |base: &Web, id: &Value| {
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
    let (service, base) = start_web(dir.path()).await;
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
    let (_service, base) = start_web(dir.path()).await;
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

// Set LAODA_TEST_WORKSPACE_AGENT to the absolute path of the separately built binary.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the separately built workspace-agent bin"]
async fn workspace_agents_execute_only_the_bound_terminal_turn() {
    use std::time::Duration;
    let binary = std::env::var_os("LAODA_TEST_WORKSPACE_AGENT")
        .expect("build workspace-agent and set LAODA_TEST_WORKSPACE_AGENT");
    let dir = tempfile::tempdir().unwrap();
    let (upstream, received) = mock(vec![
        vec![completed(json!([call(
            "agent-read",
            "read_file",
            r#"{"path":"terminal.txt"}"#
        )]))],
        answer(),
        answer(),
    ]);
    configure_proxy(dir.path(), &upstream);
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    fn private(dir: &std::path::Path, name: &str, data: Value) -> std::path::PathBuf {
        let mut file = tempfile::NamedTempFile::new_in(dir).unwrap();
        serde_json::to_writer(file.as_file_mut(), &data).unwrap();
        let path = dir.join(name);
        file.persist(&path).unwrap();
        path
    }
    private(
        dir.path(),
        "agents.json",
        json!({
            "a":{"name":"终端 A","token":a},
            "b":{"name":"终端 B","token":b}
        }),
    );
    let (hub, web) = start_web(dir.path()).await;
    let request = |body: Value| {
        web.http
            .post(format!("{web}api/harness"))
            .header("origin", web.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
    };
    for (device, token) in [("a", b.as_str()), ("b", a.as_str())] {
        let rejected = web
            .http
            .post(format!("{web}api/agent/v1/poll"))
            .header("x-laoda-agent", device)
            .bearer_auth(token)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), 401);
    }
    let ca = dir.path().join("data/tls/self-signed/localhost/cert.pem");
    let spawn = |device: &str, token: &str, marker: &str| {
        let home = dir.path().join(device);
        let root = home.join("same-project");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("terminal.txt"), marker).unwrap();
        let path = private(
            dir.path(),
            &format!("{device}.json"),
            json!({
                "hub":web.url, "device":device,"token":token,"ca":ca,"browse_root":home
            }),
        );
        Service(
            Command::new(&binary)
                .args([std::ffi::OsStr::new("--config"), path.as_os_str()])
                .env("NO_PROXY", "127.0.0.1")
                .spawn()
                .unwrap(),
        )
    };
    let agent_a = spawn("a", &a, "REMOTE_ONLY_A");
    let _agent_b = spawn("b", &b, "REMOTE_ONLY_B");
    let wait = |id: Option<u64>, condition: fn(&Value) -> bool| {
        let request = &request;
        async move {
            for _ in 0..100 {
                let state: Value = request(json!({"action":"state","id":id}))
                    .send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap()
                    .json()
                    .await
                    .unwrap();
                if condition(&state) {
                    return state;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panic!("状态未更新：{id:?}");
        }
    };
    let both = wait(None, |state| {
        state["devices"][0]["online"] == true && state["devices"][1]["online"] == true
    })
    .await;
    let first_name = both["devices"][0]["name"].as_str().unwrap();
    let second_name = both["devices"][1]["name"].as_str().unwrap();
    assert_eq!(
        first_name.strip_suffix(" (a)"),
        second_name.strip_suffix(" (b)")
    );
    assert!(first_name.ends_with(" (a)") && second_name.ends_with(" (b)"));
    let mut workspaces = vec![];
    for device in ["a", "b"] {
        let listing: Value = web
            .http
            .post(format!("{web}api/explorer"))
            .header("origin", web.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&json!({"device":device}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(listing["directories"][0]["name"], "same-project");
        let path = listing["directories"][0]["path"].as_str().unwrap();
        assert!(path.ends_with(&format!("/{device}/same-project")));
        let created: Value =
            request(json!({"action":"workspace","device":device,"root":path,"name":"相同名称"}))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
        workspaces.push(created["edited"].as_u64().unwrap());
    }
    assert_ne!(workspaces[0], workspaces[1]);
    let reassignment = request(json!({"action":"workspace", "key":workspaces[0],"device":"b","root":dir.path().join("b/same-project")}))
        .send().await.unwrap();
    assert_eq!(reassignment.status(), 409);
    let unsolicited = web
        .http
        .post(format!("{web}api/agent/v1/9/responses"))
        .header("x-laoda-agent", "a")
        .header("x-laoda-agent-instance", "0".repeat(32))
        .bearer_auth(&a)
        .json(&json!({"model":"gpt-6.3-astra"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unsolicited.status(), 403);
    let state: Value =
        request(json!({"action":"send","workspace_id":workspaces[0],"text":"读终端文件"}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
    let id = state["current"]["id"].as_u64().unwrap();
    let end = wait(Some(id), |s| s["current"]["run"].is_null()).await;
    assert_eq!(end["current"]["device"], "a");
    assert_eq!(end["current"]["messages"][1]["name"], "read_file");
    assert_eq!(end["current"]["messages"][2]["text"], "完成");
    let first = received.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tool| tool["name"] != "shell")
    );
    let second = received
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .to_string();
    assert!(second.contains("REMOTE_ONLY_A"));
    assert!(!second.contains("REMOTE_ONLY_B"));
    let global: Value = request(json!({"action":"send","kind":"chat","text":"全局对话"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    wait(global["current"]["id"].as_u64(), |s| {
        s["current"]["run"].is_null()
    })
    .await;
    assert!(
        received
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .get("tools")
            .is_none()
    );
    drop(agent_a);
    drop(hub);
    let (_hub, restarted) = start_web(dir.path()).await;
    let old: Value = restarted
        .http
        .post(format!("{restarted}api/harness"))
        .header("origin", restarted.url.trim_end_matches('/'))
        .header("x-laoda-console", "1")
        .json(&json!({"action":"state","id":id}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(old["current"]["messages"][2]["text"], "完成");
    assert_eq!(old["workspaces"][0]["available"], false);
    let blocked = restarted
        .http
        .post(format!("{restarted}api/harness"))
        .header("origin", restarted.url.trim_end_matches('/'))
        .header("x-laoda-console", "1")
        .json(&json!({"action":"send","id":id,"text":"不能在中枢跑"}))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), 409);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the separately built workspace-agent bin"]
async fn workspace_agent_init_requires_approval_and_persists_the_connection() {
    use std::time::Duration;
    let binary = std::env::var_os("LAODA_TEST_WORKSPACE_AGENT").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (upstream, _received) = mock(vec![]);
    configure_proxy(dir.path(), &upstream);
    let (hub, web) = start_web(dir.path()).await;
    let terminal_home = dir.path().join("terminal-home");
    let client_dir = terminal_home.join("agent-data");
    let ca = dir.path().join("data/tls/self-signed/localhost/cert.pem");
    let guest = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(&ca).unwrap()).unwrap())
        .build()
        .unwrap();
    let command = || {
        let mut command = Command::new(&binary);
        command
            .current_dir(dir.path())
            .env("LAODA_DATA_DIR", &client_dir)
            .env("HOME", &terminal_home)
            .env("USERPROFILE", &terminal_home)
            .env("NO_PROXY", "127.0.0.1");
        command
    };
    let launch_init = || {
        command()
            .args(["init", &web.url, "--ca"])
            .arg(&ca)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut init = Service(launch_init());
    let mut output = BufReader::new(init.0.stderr.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let code = line
        .trim()
        .strip_prefix("配对码：")
        .expect("init did not print its pairing code");
    let config = client_dir.join("workspace-agent.json");
    let approve = |http: &reqwest::Client, code: &str| {
        http.post(format!("{web}api/workspace-agents/approve"))
            .header("origin", web.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&json!({"code":code}))
    };
    let denied = approve(&guest, code).send().await.unwrap().status();
    assert!(matches!(denied.as_u16(), 401 | 403));
    assert_eq!(
        approve(&web.http, "000000000000")
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    assert!(!config.exists() && !dir.path().join("agents.json").exists());
    assert_eq!(approve(&web.http, code).send().await.unwrap().status(), 204);
    assert_eq!(
        guest
            .post(format!("{web}api/agent/v1/pair/claim"))
            .json(&json!({"code":code,"secret":"0".repeat(64)}))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    for _ in 0..100 {
        if init.0.try_wait().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        init.0
            .try_wait()
            .unwrap()
            .is_some_and(|status| status.success())
    );
    let contents = std::fs::read(&config).unwrap();
    let settings: Value = serde_json::from_slice(&contents).unwrap();
    assert!(settings.get("workspaces").is_none());
    let registry: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("agents.json")).unwrap()).unwrap();
    let device_id = settings["device"].as_str().unwrap();
    assert!(registry[device_id].get("workspaces").is_none());
    let hostname = registry[device_id]["name"].as_str().unwrap();
    assert_ne!(hostname, device_id);
    assert!(laoda_hub_harness::agent::valid_hostname(hostname));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            config.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(!launch_init().wait_with_output().unwrap().status.success());
    assert_eq!(std::fs::read(&config).unwrap(), contents);
    let agent = Service(command().spawn().unwrap());
    let mut online = false;
    for _ in 0..100 {
        let state: Value = web
            .http
            .post(format!("{web}api/harness"))
            .header("origin", web.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&json!({"action":"state"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if state["devices"][0]["id"] == settings["device"] && state["devices"][0]["online"] == true
        {
            assert!(
                state["workspaces"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|w| w["device"] != device_id)
            );
            online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        online,
        "paired Agent must be online without restarting the Hub"
    );
    assert!(
        !command()
            .arg("add-workspace")
            .output()
            .unwrap()
            .status
            .success()
    );
    let project = terminal_home.join("shared-project");
    let hidden = terminal_home.join(".hidden");
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&hidden).unwrap();
    std::fs::write(terminal_home.join("not-a-directory"), "private").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path(), terminal_home.join("out-of-root")).unwrap();
    let browse = |client: &reqwest::Client, path: Value| {
        client
            .post(format!("{web}api/explorer"))
            .header("origin", web.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&json!({"device":device_id,"path":path}))
    };
    assert!(matches!(
        browse(&guest, Value::Null)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16(),
        401 | 403
    ));
    let token = settings["token"].as_str().unwrap();
    assert!(matches!(
        browse(&guest, Value::Null)
            .header("x-laoda-agent", device_id)
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16(),
        401 | 403
    ));
    let listing: Value = browse(&web.http, Value::Null)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listing["directories"].as_array().unwrap().len(), 1);
    assert_eq!(listing["directories"][0]["name"], "shared-project");
    assert!(listing["parent"].is_null());
    assert_eq!(listing["selectable"], false);
    for invalid in [
        &client_dir,
        &hidden,
        &terminal_home.join("out-of-root"),
        &dir.path().to_owned(),
    ] {
        assert_eq!(
            browse(&web.http, json!(invalid))
                .send()
                .await
                .unwrap()
                .status(),
            409
        );
    }
    let workspace_post = |web: &Web, body: Value| {
        web.http
            .post(format!("{web}api/harness"))
            .header("origin", web.url.trim_end_matches('/'))
            .header("x-laoda-console", "1")
            .json(&body)
    };
    let denied = workspace_post(
        &web,
        json!({"action":"workspace","device":device_id,"root":terminal_home}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(denied.status(), 409);
    let workspace_state = |web: &Web| workspace_post(web, json!({"action":"state"}));
    let created: Value = workspace_post(
        &web,
        json!({"action":"workspace","device":device_id,"root":listing["directories"][0]["path"]}),
    )
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
    let id = created["edited"].as_u64().unwrap();
    assert_eq!(created["workspaces"][0]["device"], device_id);
    assert_eq!(created["workspaces"][0]["available"], true);
    assert_eq!(std::fs::read(&config).unwrap(), contents);
    drop(guest);
    drop(agent);
    drop(hub);
    let (hub, web) = start_web(dir.path()).await;
    let guest = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(&ca).unwrap()).unwrap())
        .build()
        .unwrap();
    let state: Value = workspace_state(&web)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        state["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["id"] == id && w["device"] == device_id && w["available"] == false)
    );
    let poll = |web: &Web| {
        web.http
            .post(format!("{web}api/agent/v1/poll"))
            .header("x-laoda-agent", device_id)
            .bearer_auth(token)
            .json(&json!({"instance":"a".repeat(32),"hostname":"new-hostname.local","directory":null}))
    };
    let list = || web.http.get(format!("{web}api/workspace-agents"));
    let offline: Value = list().send().await.unwrap().json().await.unwrap();
    assert_eq!(
        offline,
        json!({"devices":[{"id":device_id,"name":hostname,"online":false}]})
    );
    assert_eq!(poll(&web).send().await.unwrap().status(), 200);
    let online: Value = list().send().await.unwrap().json().await.unwrap();
    assert_eq!(online["devices"][0]["online"], true);
    assert_eq!(online["devices"][0]["name"], "new-hostname.local");
    let updated: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("agents.json")).unwrap()).unwrap();
    assert_eq!(updated[device_id]["name"], "new-hostname.local");
    assert_eq!(updated[device_id]["token"], token);
    assert!(matches!(
        guest
            .get(format!("{web}api/workspace-agents"))
            .send()
            .await
            .unwrap()
            .status()
            .as_u16(),
        401 | 403
    ));
    let revoke = |http: &reqwest::Client| {
        http.post(format!("{web}api/workspace-agents/revoke"))
            .header("x-laoda-console", "1")
            .json(&json!({"id":device_id}))
    };
    let origin = web.url.trim_end_matches('/');
    assert!(matches!(
        revoke(&guest)
            .header("origin", origin)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16(),
        401 | 403
    ));
    assert_eq!(revoke(&web.http).send().await.unwrap().status(), 403);
    assert_eq!(
        revoke(&web.http)
            .header("origin", origin)
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(poll(&web).send().await.unwrap().status(), 401);
    let deleted: Value = list().send().await.unwrap().json().await.unwrap();
    assert_eq!(deleted, json!({"devices":[]}));
    assert_eq!(std::fs::read(&config).unwrap(), contents);
    drop(hub);
    let (_hub, restarted) = start_web(dir.path()).await;
    assert_eq!(poll(&restarted).send().await.unwrap().status(), 401);
}
