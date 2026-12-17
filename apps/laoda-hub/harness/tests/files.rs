use laoda_hub_harness::ToolRegistry;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::fs;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Echo {
    text: String,
}

#[tokio::test]
async fn registry_binds_definition_and_handler_once() {
    let mut tools = ToolRegistry::default();
    tools
        .register("echo", "echo text", |a: Echo| Ok(json!(a.text)))
        .unwrap();
    assert!(
        tools
            .register("echo", "duplicate", |_: Echo| Ok(json!(null)))
            .is_err()
    );
    assert_eq!(tools.definitions().len(), 1);
    assert_eq!(
        tools.definitions()[0]["parameters"]["required"],
        json!(["text"])
    );
    assert_eq!(
        tools.invoke("echo", json!({"text":"test"})).await.unwrap(),
        "test"
    );
    assert!(tools.invoke("missing", json!({})).await.is_err());
    assert!(tools.invoke("echo", json!({"text":3})).await.is_err());
}

#[tokio::test]
async fn files_support_unicode_overwrite_search_and_unique_edits() {
    let root = tempfile::tempdir().unwrap();
    let mut tools = ToolRegistry::default();
    tools.register_files(root.path()).unwrap();
    let path = "子目录/note.txt";
    for content in ["原文", "首行\r\n次行\r\n末行\r\n"] {
        tools
            .invoke("write_file", json!({"path":path,"content":content}))
            .await
            .unwrap();
    }
    let list = tools
        .invoke("list_directory", json!({"path":"."}))
        .await
        .unwrap();
    assert_eq!(
        list["entries"],
        json!([{"name":"子目录","type":"directory"}])
    );
    tools
        .invoke(
            "apply_patch",
            json!({"path":path,"old_text":"首行\n次行","new_text":"第一行\n第二行"}),
        )
        .await
        .unwrap();
    let read = tools
        .invoke("read_file", json!({"path":path}))
        .await
        .unwrap();
    assert_eq!(read["content"], "第一行\r\n第二行\r\n末行\r\n");
    let search = tools
        .invoke("search_files", json!({"path":".","query":"第二行"}))
        .await
        .unwrap();
    assert_eq!(search["matches"][0]["line"], 2);
    let search = tools
        .invoke("search_files", json!({"path":".","query":"note.txt"}))
        .await
        .unwrap();
    assert_eq!(search["matches"].as_array().unwrap().len(), 1);
    for old in ["", "不存在", "行"] {
        assert!(
            tools
                .invoke(
                    "apply_patch",
                    json!({"path":path,"old_text":old,"new_text":"X"})
                )
                .await
                .is_err()
        );
    }
    assert_eq!(
        fs::read_to_string(root.path().join(path)).unwrap(),
        read["content"]
    );
}

#[tokio::test]
async fn invalid_paths_and_arguments_do_not_write() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("work");
    fs::create_dir(&root).unwrap();
    let mut tools = ToolRegistry::default();
    tools.register_files(&root).unwrap();
    for path in [json!("."), json!("")] {
        assert!(
            tools
                .invoke("write_file", json!({"path":path,"content":"X"}))
                .await
                .is_err()
        );
    }
    assert!(!parent.path().join("outside.txt").exists());
    for invalid in [
        json!({"path":"test"}),
        json!({"path":"test","content":"X","extra":0}),
        json!({"path":"test","content":"\0"}),
    ] {
        assert!(tools.invoke("write_file", invalid).await.is_err());
    }
    assert!(!root.join("test").exists());
}

#[cfg(any(unix, windows))]
#[tokio::test]
async fn does_not_follow_directory_links() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("original"), "outside").unwrap();
    let link = root.path().join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_dir(outside.path(), &link) {
        if e.raw_os_error() == Some(1314) {
            return;
        }
        panic!("{e}");
    }
    let mut tools = ToolRegistry::default();
    tools.register_files(root.path()).unwrap();
    assert!(
        tools
            .invoke("read_file", json!({"path":"link/original"}))
            .await
            .is_err()
    );
    assert!(
        tools
            .invoke("write_file", json!({"path":"link/new","content":"X"}))
            .await
            .is_err()
    );
    let found = tools
        .invoke("search_files", json!({"path":".","query":"outside"}))
        .await
        .unwrap();
    assert_eq!(found["matches"], json!([]));
}

#[tokio::test]
async fn absolute_paths_and_parent_paths_are_not_bound_to_a_project() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("default-files");
    fs::create_dir(&root).unwrap();
    let mut tools = ToolRegistry::default();
    tools.register_files(&root).unwrap();
    let absolute = parent.path().canonicalize().unwrap().join("outside.txt");
    tools
        .invoke("write_file", json!({"path":absolute,"content":"first"}))
        .await
        .unwrap();
    let read = tools
        .invoke("read_file", json!({"path":"../outside.txt"}))
        .await
        .unwrap();
    assert_eq!(read["content"], "first");
}
