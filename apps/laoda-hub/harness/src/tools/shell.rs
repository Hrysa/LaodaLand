use super::ToolRegistry;
use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Weak},
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug)]
pub enum Shell {
    Bash,
    Pwsh,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Script {
    /// A non-interactive command or multi-line script in the configured shell's syntax.
    command: String,
}

impl Shell {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Pwsh => "pwsh",
        }
    }

    pub(super) fn command(self, script: &str) -> Command {
        let mut cmd = Command::new(self.name());
        match self {
            Self::Bash => {
                cmd.env_remove("BASH_ENV")
                    .args(["--noprofile", "--norc", "-c", script]);
            }
            Self::Pwsh => {
                cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                    .arg(format!(
                        "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n\
                         $OutputEncoding = [Console]::OutputEncoding\n\
                         $ErrorActionPreference = 'Stop'\n{script}\n\
                         if (-not $?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}"
                    ));
            }
        }
        cmd
    }
}

impl ToolRegistry {
    pub fn shell(&self) -> Option<Shell> {
        self.shell
    }

    /// Opt-in only. The working directory is not a sandbox.
    pub fn register_shell(&mut self, root: &Path, shell: Shell) -> Result<()> {
        let root = root
            .canonicalize()
            .context("cannot resolve shell default files directory")?;
        ensure!(
            root.is_dir(),
            "shell default files directory must be a directory"
        );
        let (dialect, probe) = match shell {
            Shell::Bash => ("Bash", "test -n \"$BASH_VERSION\""),
            Shell::Pwsh => (
                "PowerShell 7",
                "if ($PSVersionTable.PSVersion.Major -lt 7) { throw 'PowerShell 7+ required' }",
            ),
        };
        let active = Arc::new(());
        let checked = run(
            shell,
            &root,
            probe,
            &Arc::downgrade(&active),
            Duration::from_secs(10),
        )
        .with_context(|| {
            format!(
                "无法启动 {dialect}，请确认已安装且 PATH 中可找到 {}",
                shell.name()
            )
        })?;
        ensure!(
            checked["success"] == true,
            "{dialect} 启动检查失败：{}",
            checked["stderr"]
        );
        let description = format!(
            "Run a non-interactive {dialect} script in a fresh process starting at the default files directory. \
             Use {dialect} syntax, not another shell. No persistent state or stdin. \
             Timeout 120s. Check success, exit_code, timed_out, stdout and stderr (64 KiB each)."
        );
        self.register_blocking("shell", &description, move |args: Script, active| {
            ensure!(!args.command.trim().is_empty(), "empty command");
            run(shell, &root, &args.command, &active, TIMEOUT)
        })?;
        self.shell = Some(shell);
        Ok(())
    }
}

// Drain both pipes concurrently even after the retained prefix fills. Otherwise
// a child can block forever on a full stderr pipe while we wait on stdout.
fn drain(mut pipe: impl Read) -> io::Result<(String, bool)> {
    let mut bytes = Vec::new();
    pipe.by_ref()
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    let truncated = bytes.len() > LIMIT;
    if truncated {
        bytes.truncate(LIMIT);
        io::copy(&mut pipe, &mut io::sink())?;
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), truncated))
}

fn terminate(child: &mut Child) {
    // Best effort for descendants. The shell is not reaped before this point.
    #[cfg(unix)]
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(windows)]
    let _ = Command::new("taskkill.exe")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

fn run(
    shell: Shell,
    root: &Path,
    script: &str,
    active: &Weak<()>,
    timeout: Duration,
) -> Result<Value> {
    ensure!(active.strong_count() > 0, "shell cancelled");
    let mut cmd = shell.command(script);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .current_dir(root)
        .env_remove("OPENAI_API_KEY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let start = Instant::now();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let readers = thread::Builder::new()
        .spawn(move || drain(stdout))
        .and_then(|out| {
            thread::Builder::new()
                .spawn(move || drain(stderr))
                .map(|err| (out, err))
        });
    let (out, err) = readers.inspect_err(|_| terminate(&mut child))?;
    let status = loop {
        if active.strong_count() == 0 || start.elapsed() >= timeout {
            terminate(&mut child);
            break None;
        }
        if out.is_finished() && err.is_finished() {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => (),
                Err(error) => {
                    terminate(&mut child);
                    return Err(error.into());
                }
            }
        }
        thread::sleep(Duration::from_millis(20));
    };
    // An escaped descendant might keep a pipe open. Never join a live reader
    // indefinitely after cancellation or timeout.
    let collect = |reader: thread::JoinHandle<io::Result<(String, bool)>>| -> Result<_> {
        if !reader.is_finished() {
            return Ok((String::new(), true));
        }
        Ok(reader
            .join()
            .map_err(|_| anyhow::anyhow!("shell reader failed"))??)
    };
    let (stdout, stdout_truncated) = collect(out)?;
    let (stderr, stderr_truncated) = collect(err)?;
    Ok(json!({
        "success": status.is_some_and(|s| s.success()),
        "exit_code": status.and_then(|s| s.code()),
        "timed_out": status.is_none(),
        "stdout": stdout, "stderr": stderr,
        "stdout_truncated": stdout_truncated, "stderr_truncated": stderr_truncated
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_bounded_but_drained() -> Result<()> {
        let bytes = vec![b'x'; LIMIT * 3];
        let mut input = bytes.as_slice();
        let (text, truncated) = drain(&mut input)?;
        assert!(truncated);
        assert_eq!(text.len(), LIMIT);
        assert!(input.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn timeout_stops_bash() -> Result<()> {
        if Command::new("bash").arg("--version").output().is_err() {
            return Ok(());
        }
        let active = Arc::new(());
        let result = run(
            Shell::Bash,
            Path::new("."),
            "sleep 5",
            &Arc::downgrade(&active),
            Duration::from_millis(100),
        )?;
        assert_eq!(result["timed_out"], true);
        assert_eq!(result["success"], false);
        Ok(())
    }
}
