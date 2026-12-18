use anyhow::Result;
use laoda_hub_harness::{Shell, ToolRegistry};
use serde_json::json;
use std::{fs, process::Command};

#[test]
fn cli_requires_platform_shell() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_harness"))
        .current_dir(dir.path())
        .env("LAODA_DATA_DIR", dir.path())
        .env("PATH", dir.path())
        .env("OPENAI_API_KEY", "test")
        .env("OPENAI_BASE_URL", "http://127.0.0.1:1/v1")
        .arg("test")
        .output()?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected = if cfg!(windows) { "pwsh" } else { "bash" };
    assert!(
        stderr.contains(expected) && stderr.contains("PATH"),
        "{stderr}"
    );
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn empty_registry_has_no_shell() {
    let tools = ToolRegistry::default();
    assert!(tools.shell().is_none());
    assert!(
        tools
            .invoke("shell", json!({"command":"exit 0"}))
            .await
            .is_err()
    );
}

async fn exercise(shell: Shell, script: &str) -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("input file.txt"), "中文 test")?;
    let mut tools = ToolRegistry::default();
    tools.register_shell(dir.path(), shell)?;
    assert_eq!(tools.definitions()[0]["strict"], true);
    assert!(tools.invoke("shell", json!({"command":" "})).await.is_err());
    assert!(
        tools
            .invoke("shell", json!({"command":"exit 0", "cwd":".."}))
            .await
            .is_err()
    );
    let result = tools.invoke("shell", json!({"command":script})).await?;
    assert_eq!(result["success"], false);
    assert_eq!(result["exit_code"], 7);
    assert_eq!(result["timed_out"], false);
    assert_eq!(result["stdout"], "中文 test");
    assert_eq!(result["stderr"], "warning");
    assert_eq!(result["stdout_truncated"], false);
    Ok(())
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn bash() -> Result<()> {
    exercise(
        Shell::Bash,
        "cat 'input file.txt'\nprintf warning >&2\nexit 7",
    )
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn powershell() -> Result<()> {
    // PowerShell is required on Windows and optional on other platforms.
    #[cfg(not(windows))]
    if let Err(e) = Command::new("pwsh").arg("--version").output() {
        if e.kind() == std::io::ErrorKind::NotFound {
            return Ok(());
        }
        return Err(e.into());
    }
    exercise(
        Shell::Pwsh,
        "[Console]::Write((Get-Content -Raw 'input file.txt'))\n[Console]::Error.Write('warning')\nexit 7",
    ).await
}

#[cfg(windows)]
#[tokio::test(flavor = "current_thread")]
async fn managed_tasks_follow_children_and_persist_results() -> Result<()> {
    use laoda_hub_harness::tools::Processes;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    let dir = tempfile::tempdir()?;
    let make = || {
        Arc::new(Processes::new(
            dir.path().to_owned(),
            dir.path().join("logs"),
        ))
    };
    let mgr = make();
    let mut base = ToolRegistry::default();
    base.register_shell(dir.path(), Shell::Pwsh)?;
    let started = Arc::new(Mutex::new(Vec::new()));
    let events = started.clone();
    let tools = mgr.scoped(&base, 1, move |v| events.lock().unwrap().push(v))?;
    let other = mgr.scoped(&base, 2, |_| {})?;
    let result = tools
        .invoke(
            "shell",
            json!({"command":"[Console]::Write('好'); [Console]::Error.Write('err'); exit 7"}),
        )
        .await?;
    assert_eq!(result["exit_code"], 7, "{result}");
    assert_eq!(result["stdout"], "好");
    assert_eq!(result["stderr"], "err");
    assert_eq!(
        make().info(1, result["execution_id"].as_u64().unwrap())?,
        result
    );
    for (name, script) in [
        (
            "shell",
            "Start-Process pwsh -NoNewWindow -ArgumentList '-NoProfile -Command Start-Sleep 15'",
        ),
        (
            "process_start",
            "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();[Console]::Write($l.LocalEndpoint.Port);Start-Sleep 15",
        ),
    ] {
        let r = tools.invoke(name, json!({"command":script})).await?;
        assert_eq!(r["status"], "background", "{r}");
        let id = r["execution_id"].as_u64().unwrap();
        let args = json!({"execution_id":id});
        assert!(mgr.delete(1).is_err());
        assert!(other.invoke("process_stop", args.clone()).await.is_err());
        assert!(other.invoke("process_logs", args.clone()).await.is_err());
        assert_eq!(
            other.invoke("process_list", json!({})).await?[0]["execution_id"],
            id
        );
        if name == "shell" {
            assert_ne!(r["pids"][0], r["pid"]);
            assert!(
                r["programs"]
                    .to_string()
                    .to_lowercase()
                    .contains("pwsh.exe"),
                "{r}"
            );
            assert!(r["pids"][0].is_number());
        } else {
            for _ in 0..60 {
                if mgr.info(1, id)?["ports"][0].is_number() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let info = tools.invoke("process_logs", args.clone()).await?;
            assert!(info["ports"][0].is_number(), "{info}");
            assert_eq!(info["ports"][0].to_string(), info["stdout"]);
        }
        tools.invoke("process_stop", args).await?;
        for _ in 0..50 {
            if mgr.list().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(mgr.list().is_empty());
        assert_eq!(make().info(1, id)?["status"], "stopped");
    }
    assert_eq!(started.lock().unwrap().len(), 3);
    mgr.delete(1)?;
    assert!(
        mgr.info(1, result["execution_id"].as_u64().unwrap())
            .is_err()
    );
    Ok(())
}
