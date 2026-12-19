use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::{Command, Output},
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
fn run_with(
    events: Vec<Vec<Value>>,
    setup: impl FnOnce(&mut Command, &std::path::Path, &str),
) -> (Output, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let (url, rx) = mock(events);
    let mut command = Command::new(env!("CARGO_BIN_EXE_harness"));
    command
        .current_dir(dir.path())
        .env("LAODA_DATA_DIR", dir.path())
        .env("OPENAI_BASE_URL", &url)
        .env("OPENAI_API_KEY", "offline")
        .env("OPENAI_MODEL", "test")
        .env("NO_PROXY", "127.0.0.1");
    setup(&mut command, dir.path(), &url);
    let output = command.arg("你好").output().unwrap();
    (output, rx.try_iter().collect())
}

fn config(url: &str) -> Value {
    json!({"providers":{"openai-plan":{
        "baseUrl":url, "api":"openai-responses", "apiKey":"offline",
        "models":[{"id":"gpt-6.3-astra","reasoning":true,"thinkingLevelMap":{"minimal":null,"deep":"high"},"contextWindow":272000,"input":["text","image"]},{"id":"other"}]
    }}})
}

#[test]
fn reads_default_file_without_mixing_environment_settings() {
    let (output, requests) = run_with(vec![answer()], |cmd, dir, url| {
        std::fs::write(dir.join("models.json"), config(url).to_string()).unwrap();
        cmd.env("OPENAI_API_KEY", "wrong")
            .env("OPENAI_BASE_URL", "invalid");
    });
    assert!(output.status.success(), "{output:?}");
    assert_eq!(requests[0]["model"], "gpt-6.3-astra");
    assert_eq!(
        requests[0]["include"],
        json!(["reasoning.encrypted_content"])
    );
}

#[test]
fn selects_provider_and_model_from_an_explicit_file() {
    let (output, requests) = run_with(vec![answer()], |cmd, dir, url| {
        let mut file = config(url);
        file["providers"]["unrelated"] = json!({"api":"another-api"});
        std::fs::write(dir.join("custom.json"), file.to_string()).unwrap();
        cmd.env_remove("OPENAI_API_KEY").args([
            "--config",
            "custom.json",
            "--provider",
            "openai-plan",
            "--model",
            "other",
        ]);
    });
    assert!(output.status.success(), "{output:?}");
    assert_eq!(requests[0]["model"], "other");
    assert!(requests[0].get("include").is_none());
}

#[test]
fn invalid_config_never_falls_back_to_environment() {
    for (args, expected) in [
        (vec![], "--provider"),
        (vec!["--provider", "missing"], "missing"),
        (
            vec!["--provider", "openai-plan", "--model", "unknown"],
            "unknown",
        ),
        (vec!["--provider", "bad"], "openai-responses"),
        (vec!["--config", "missing.json"], "missing.json"),
    ] {
        let (output, _) = run_with(vec![], |cmd, dir, url| {
            let mut file = config(url);
            file["providers"]["bad"] = file["providers"]["openai-plan"].clone();
            file["providers"]["bad"]["api"] = json!("unsupported");
            std::fs::write(dir.join("models.json"), file.to_string()).unwrap();
            cmd.args(args);
        });
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(expected), "{error}");
        assert!(!error.contains("offline"));
    }
}

fn assert_default_tools(request: &Value, web: bool) {
    for key in ["instructions", "tool_choice"] {
        assert!(request.get(key).is_none(), "{key} should be omitted");
    }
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

#[test]
fn cli_announces_tools_without_preset_instructions() {
    let (output, requests) = run_with(vec![answer()], |_, _, _| {});
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "完成");
    assert_eq!(requests.len(), 1);
    assert_default_tools(&requests[0], false);
    assert_eq!(
        requests[0]["input"],
        json!([{"role":"user","content":"你好"}])
    );
}

#[test]
fn reports_nested_stream_error_before_proxy_failure_event() {
    let error = json!({
        "code":"invalid_function_parameters",
        "message":"Invalid schema for function 'process_list': object schema must define properties"
    });
    let events = vec![
        json!({"type":"error","error":error}),
        json!({"type":"response.failed","response":{"status":"failed","error":error}}),
    ];
    let (out, requests) = run_with(vec![events], |_, _, _| {});
    assert!(!out.status.success());
    assert_eq!(requests.len(), 1);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("invalid_function_parameters"), "{stderr}");
    assert!(stderr.contains("process_list"), "{stderr}");
    assert!(stderr.contains("must define properties"), "{stderr}");
}

#[test]
fn ninth_request_can_finish_a_task() {
    let mut events: Vec<_> = (1..=8)
        .map(|i| {
            vec![completed(json!([call(
                &i.to_string(),
                "list_directory",
                r#"{"path":"."}"#
            )]))]
        })
        .collect();
    events.push(answer());
    let (out, requests) = run_with(events, |_, _, _| {});
    assert!(out.status.success(), "{out:?}");
    assert_eq!(requests.len(), 9);
    assert_eq!(requests[8]["input"][16]["call_id"], "8");
    assert!(requests[8].get("tool_choice").is_none());
}

#[test]
fn custom_limit_reserves_a_final_response_and_rejects_zero() {
    let (out, requests) = run_with(vec![], |cmd, _, _| {
        cmd.args(["--max-steps", "0"]);
    });
    assert!(!out.status.success());
    assert!(requests.is_empty());
    let first = completed(json!([call("one", "list_directory", r#"{"path":"."}"#)]));
    let (out, requests) = run_with(vec![vec![first], answer()], |cmd, _, _| {
        cmd.args(["--max-steps", "2"]);
    });
    assert!(out.status.success(), "{out:?}");
    assert_eq!(requests.len(), 2);
    assert!(requests[0].get("tool_choice").is_none());
    assert_eq!(requests[1]["tool_choice"], "none");
    assert_eq!(requests[1]["input"][2]["call_id"], "one");
}

#[tokio::test]
async fn ignoring_tool_choice_cannot_trigger_a_write_or_lose_completed_results() {
    let first = completed(json!([call(
        "one",
        "write_file",
        r#"{"path":"saved.txt","content":"first"}"#
    )]));
    let ignored = completed(json!([call(
        "two",
        "write_file",
        r#"{"path":"saved.txt","content":"overwrite"}"#
    )]));
    let (url, requests) = mock(vec![vec![first], vec![ignored], answer()]);
    let dir = tempfile::tempdir().unwrap();
    let mut tools = laoda_hub_harness::ToolRegistry::default();
    tools.register_files(dir.path()).unwrap();
    let client = laoda_hub_harness::OpenAI::new(&url, "offline".into(), "test".into())
        .unwrap()
        .with_max_steps(2.try_into().unwrap());
    let mut history = laoda_hub_harness::Conversation::default();
    let err = client
        .chat_with_tools(&mut history, "写入", &tools, |_| {}, |_, _, _| {})
        .await
        .unwrap_err();
    assert!(err.to_string().contains("2 次"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("saved.txt")).unwrap(),
        "first"
    );
    client
        .chat_with_tools(&mut history, "继续", &tools, |_| {}, |_, _, _| {})
        .await
        .unwrap();
    let requests: Vec<_> = requests.try_iter().collect();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[1]["tool_choice"], "none");
    assert!(requests[2].get("tool_choice").is_none());
    let resumed = requests[2]["input"].as_array().unwrap();
    assert_eq!(resumed.len(), 4);
    assert_eq!(resumed[2]["type"], "function_call_output");
    assert_eq!(resumed[2]["call_id"], "one");
    assert_eq!(resumed[3]["content"], "继续");
}

#[test]
fn never_writes_on_incomplete_stream_or_duplicate_call() {
    let item = call(
        "x",
        "write_file",
        r#"{"path":"changed.txt","content":"test"}"#,
    );
    for event in [
        json!({"type":"response.output_item.done","item":item}),
        json!({"type":"response.incomplete","response":{"output":[item]}}),
        completed(json!([item, item])),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (out, requests) = run_with(vec![vec![event]], |cmd, _, _| {
            cmd.env("LAODA_DATA_DIR", root.path());
        });
        assert!(!root.path().join("files/changed.txt").exists());
        assert!(!out.status.success());
        assert_eq!(requests.len(), 1);
    }
}

#[tokio::test]
async fn explicit_library_functions_are_opt_in() {
    let batch = vec![
        json!({"type":"response.output_item.done","output_index":1,"item":call("x","echo","{}")}),
        json!({"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","encrypted_content":"opaque"}}),
        completed(json!([])),
    ];
    let (url, rx) = mock(vec![batch, answer()]);
    let client = laoda_hub_harness::OpenAI::new(&url, "offline".into(), "test".into()).unwrap();
    let answer = client
        .run(
            "",
            "hello",
            &[json!({"name":"echo","type":"function"})],
            |_, args| args,
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(answer, "完成");
    let requests: Vec<_> = rx.try_iter().collect();
    assert_eq!(requests[1]["input"][1]["type"], "reasoning");
    assert_eq!(requests[1]["input"][3]["call_id"], "x");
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

fn handoff(summary: &str, keep: &[usize]) -> Vec<Value> {
    let text = json!({"summary":summary,"keep":keep}).to_string();
    vec![completed(
        json!([{"type":"message","content":[{"type":"output_text","text":text}]}]),
    )]
}

#[tokio::test]
async fn invalid_summary_and_failed_commit_do_not_change_history() {
    let (url, rx) = mock(vec![
        answer(),
        handoff("摘要", &[8]),
        handoff("摘要", &[]),
        answer(),
    ]);
    let client = laoda_hub_harness::OpenAI::new(&url, "offline".into(), "test".into())
        .unwrap()
        .on_compact(|event| {
            if matches!(event, laoda_hub_harness::CompactEvent::Commit(_)) {
                anyhow::bail!("disk failed")
            };
            Ok(())
        });
    let mut history = laoda_hub_harness::Conversation::from_exchanges([(
        "旧问题",
        "旧回答，这里包含需要被裁剪的冗余信息，例如文件内容和无关的临时问答。",
    )]);
    for _ in 0..2 {
        assert!(client.compact(&mut history, "").await.is_err());
    }
    assert!(
        client
            .compact(&mut history, "")
            .await
            .unwrap_err()
            .to_string()
            .contains("disk failed")
    );
    client.chat(&mut history, "继续", |_| {}).await.unwrap();
    assert_eq!(
        rx.try_iter().last().unwrap()["input"][0]["content"],
        "旧问题"
    );
}

#[tokio::test]
async fn overflow_retries_request_not_tool_execution() {
    let (url, rx) = mock(vec![
        vec![completed(json!([call("one", "write", "{}")]))],
        vec![json!({"type":"error","code":"context_length_exceeded"})],
        handoff("任务", &[]),
        answer(),
    ]);
    let client = laoda_hub_harness::OpenAI::new(&url, "offline".into(), "test".into()).unwrap();
    let mut history = laoda_hub_harness::Conversation::from_exchanges([(
        "旧问题",
        "旧回答，这里包含需要被裁剪的冗余信息，例如文件内容和无关的临时问答。",
    )]);
    let mut calls = 0;
    client
        .turn(
            &mut history,
            "",
            "继续",
            &[json!({"name":"write"})],
            |_, _| {
                calls += 1;
                std::future::ready(json!({"ok":true}))
            },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(calls, 1);
    let reqs: Vec<_> = rx.try_iter().collect();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs[3]["input"][2]["call_id"], "one");
    assert_eq!(reqs[3]["input"][3]["call_id"], "one");
}

#[test]
fn image_is_native_and_transient_and_citations_are_distinct() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=";
    let cite = json!({"type":"url_citation","url":"https://example.org/source"});
    let (out, req) = run_with(
        vec![
            vec![completed(json!([call(
                "a",
                "view_image",
                r#"{"path":"test.png"}"#
            )]))],
            vec![completed(json!([call(
                "b",
                "view_image",
                r#"{"path":"bad.png"}"#
            )]))],
            vec![completed(
                json!([{"type":"web_search_call","status":"completed"},{"type":"message","content":[{"type":"output_text","text":"OK","annotations":[cite,cite,{"type":"url_citation","url":"javascript:bad"}]}]}]),
            )],
        ],
        |_, dir, _| {
            use base64::Engine;
            let files = dir.join("files");
            std::fs::create_dir_all(&files).unwrap();
            std::fs::write(
                files.join("test.png"),
                base64::engine::general_purpose::STANDARD
                    .decode(png)
                    .unwrap(),
            )
            .unwrap();
            std::fs::write(files.join("bad.png"), "not an image").unwrap();
        },
    );
    assert!(out.status.success(), "{out:?}");
    let image = &req[1]["input"][2]["output"][0];
    assert_eq!(image["type"], "input_image");
    assert_eq!(image["image_url"], format!("data:image/png;base64,{png}"));
    assert!(!req[2].to_string().contains(png));
    assert!(
        req[2]["input"][4]["output"]
            .as_str()
            .unwrap()
            .contains("expected PNG")
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(text.matches("https://example.org/source").count(), 1);
    assert!(!text.contains("javascript:"));
}

#[test]
fn unsupported_search_retries_without_disabling_local_tools() {
    let (out, req) = run_with(
        vec![
            vec![json!({"type":"error","message":"web_search not supported"})],
            answer(),
        ],
        |_, _, _| {},
    );
    assert!(out.status.success(), "{out:?}");
    let mut tools = req[0]["tools"].clone();
    assert_eq!(
        tools.as_array_mut().unwrap().pop(),
        Some(json!({"type":"web_search"}))
    );
    assert_eq!(tools, req[1]["tools"]);
}
