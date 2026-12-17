#![cfg(feature = "responses")]
use laoda_harness::{responses::Responses, *};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

async fn serve(events: Vec<(u16, String)>) -> (Responses, JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, body) in events {
            let (socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("POST /v1/responses "));
            let mut size = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                assert!(!line.is_empty());
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; size];
            reader.read_exact(&mut bytes).await.unwrap();
            requests.push(serde_json::from_slice(&bytes).unwrap());
            let header = format!(
                "HTTP/1.1 {status} Test\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            reader.write_all(header.as_bytes()).await.unwrap();
            for chunk in body.as_bytes().chunks(3) {
                reader.write_all(chunk).await.unwrap();
                tokio::task::yield_now().await;
            }
        }
        requests
    });
    (
        Responses::new(&url, "test".into(), "local".into()).unwrap(),
        handle,
    )
}

fn event(v: Value) -> String {
    format!("data: {v}\r\n\r\n")
}
fn request(input: &[Input]) -> Request<'_> {
    Request {
        model: "local",
        instructions: "test",
        input,
        tools: vec![],
    }
}

#[tokio::test]
async fn replay_in_output_order_and_stream_unicode() {
    let reasoning = json!({"type":"reasoning","encrypted_content":"opaque"});
    let call =
        json!({"type":"function_call","id":"item","call_id":"call","name":"read","arguments":"{}"});
    let first = event(json!({"type":"response.output_item.done","output_index":1,"item":call}))
        + &event(json!({"type":"response.output_item.done","output_index":0,"item":reasoning}))
        + &event(
            json!({"type":"response.completed","response":{"status":"completed","usage":{"total_tokens":15}}}),
        );
    let second = String::from(
        ": ping\r\ndata: {\"type\":\"response.output_text.delta\",\r\ndata: \"delta\":\"温度\"}\r\n\r\n",
    ) + &event(
        json!({"type":"response.completed","response":{"output":[{"type":"message","content":[{"type":"output_text","text":"温度"}]}]}}),
    );
    let (mut provider, server) = serve(vec![(200, first), (200, second)]).await;
    provider.encrypted_reasoning = true;
    let mut input = vec![Input::User("test".into())];
    let reply = provider
        .complete(request(&input), &mut |_| {})
        .await
        .unwrap();
    assert_eq!(reply.total_tokens, Some(15));
    assert_eq!(reply.calls[0].id, "call");
    input.push(Input::Assistant(reply));
    input.push(Input::Result {
        call_id: "call".into(),
        output: json!(22.5),
    });
    let mut preview = String::new();
    let reply = provider
        .complete(request(&input), &mut |s| preview.push_str(s))
        .await
        .unwrap();
    assert_eq!(preview, "温度");
    assert_eq!(reply.text, preview);
    let sent = server.await.unwrap();
    assert_eq!(sent[0]["store"], false);
    assert_eq!(sent[0]["stream"], true);
    assert_eq!(sent[1]["input"][1], reasoning);
    assert_eq!(sent[1]["input"][2], call);
    assert_eq!(
        sent[1]["input"][3],
        json!({"type":"function_call_output","call_id":"call","output":"22.5"})
    );
}

#[tokio::test]
async fn no_calls_released_on_failure_or_incomplete_stream() {
    let pending = event(
        json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"a","name":"read","arguments":"{}"}}),
    );
    for (status, tail, error) in [
        (200, "".to_string(), ModelError::Incomplete),
        (
            200,
            event(json!({"type":"response.failed"})),
            ModelError::Failed,
        ),
        (
            200,
            event(json!({"type":"response.incomplete"})),
            ModelError::Incomplete,
        ),
        (
            200,
            event(json!({"type":"response.completed","response":{"output":[]}})),
            ModelError::Protocol,
        ),
        (429, String::new(), ModelError::Http(429)),
    ] {
        let body = if status == 200 {
            pending.clone() + &tail
        } else {
            String::new()
        };
        let (provider, server) = serve(vec![(status, body)]).await;
        assert_eq!(
            provider.complete(request(&[]), &mut |_| {}).await.err(),
            Some(error)
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn upstream_key_rotation_and_missing_file() {
    use laoda_harness::upstream::{Credential, Endpoint, Upstream};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for expected in ["first-test-key", "second-test-key"] {
            let (socket, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(socket);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert!(stream.read_line(&mut head).await.unwrap() > 0);
            }
            assert!(
                head.to_lowercase()
                    .contains(&format!("authorization: bearer {expected}\r\n"))
            );
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}")
                .await
                .unwrap();
        }
    });
    let file = std::env::temp_dir().join(format!(
        "hub-rotation-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let upstream = Upstream::new(&base, Credential::File(file.clone())).unwrap();
    for key in ["first-test-key\n", "second-test-key\r\n"] {
        tokio::fs::write(&file, key).await.unwrap();
        let res = upstream
            .request(Endpoint::Models, Default::default(), vec![], None)
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
    }
    tokio::fs::remove_file(&file).await.unwrap();
    assert!(matches!(
        upstream
            .request(Endpoint::Models, Default::default(), vec![], None)
            .await,
        Err(ModelError::Credential)
    ));
    task.await.unwrap();
}
