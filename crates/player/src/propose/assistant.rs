//! The step between a request and its answer: text in, text out. [`ClaudeCli`] asks Claude
//! through Claude Code's `claude` command; tests pass a closure instead.

use super::answer::SCHEMA;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Something that answers a prompt.
pub trait Assistant: Send + Sync {
    /// The answer to `prompt` under the standing instructions in `system`. Called off the GUI
    /// thread, and may take long; gives up with an error soon after `cancel` is set.
    fn answer(&self, system: &str, prompt: &str, cancel: &AtomicBool) -> Result<String>;
}

/// A function is an assistant: what tests use in place of the CLI.
impl<F> Assistant for F
where
    F: Fn(&str, &str, &AtomicBool) -> Result<String> + Send + Sync,
{
    fn answer(&self, system: &str, prompt: &str, cancel: &AtomicBool) -> Result<String> {
        self(system, prompt, cancel)
    }
}

/// Claude through the `claude` command, with the login the user has there.
#[derive(Clone, Debug, PartialEq)]
pub struct ClaudeCli {
    /// The command: a name looked up on `PATH`, or a path.
    pub program: PathBuf,
    /// How long an answer may take before the command is stopped.
    pub timeout: Duration,
}

impl Default for ClaudeCli {
    fn default() -> Self {
        Self {
            program: "claude".into(),
            timeout: Duration::from_secs(300),
        }
    }
}

/// How often a running command is checked for its end, a cancel and the timeout.
const CHECK_EVERY: Duration = Duration::from_millis(40);

impl ClaudeCli {
    /// One question, answered and gone:
    ///
    /// - `--print` reads the prompt from stdin, answers and exits; `--output-format json`
    ///   wraps the answer in one JSON object (see [`reply`]).
    /// - `--json-schema` holds the answer to the notes' shape.
    /// - `--system-prompt` replaces Claude Code's own instructions, which are about coding.
    /// - `--tools ""` leaves no built-in tool, so there is nothing to do but answer.
    /// - `--safe-mode` keeps the user's `CLAUDE.md` files, hooks, plugins, skills and MCP
    ///   servers out of it, and unlike `--bare` leaves their login working.
    /// - `--setting-sources user` reads no project settings from the working directory, which
    ///   is a [neutral one](neutral_dir).
    /// - `--no-session-persistence` keeps the question out of the list of sessions to resume.
    fn command(&self, system: &str) -> Command {
        let mut command = Command::new(&self.program);
        command
            .arg("--print")
            .args(["--output-format", "json"])
            .args(["--json-schema", SCHEMA])
            .args(["--system-prompt", system])
            .args(["--tools", ""])
            .arg("--safe-mode")
            .args(["--setting-sources", "user"])
            .arg("--no-session-persistence")
            .current_dir(neutral_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn name(&self) -> String {
        self.program.display().to_string()
    }
}

impl Assistant for ClaudeCli {
    fn answer(&self, system: &str, prompt: &str, cancel: &AtomicBool) -> Result<String> {
        let name = self.name();
        let mut child = self.command(system).spawn().map_err(|e| match e.kind() {
            ErrorKind::NotFound => anyhow!(
                "the {name} command was not found on PATH: install Claude Code, log in with \
                 it, and start Music Maker from where that command runs"
            ),
            _ => anyhow!("could not run the {name} command: {e}"),
        })?;
        // The prompt goes in from a thread of its own, and the output is read by two more: a
        // command that stops reading, or prints much, never blocks this one.
        let mut stdin = child.stdin.take().expect("piped");
        let text = prompt.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
        let stdout = read_all(child.stdout.take().expect("piped"));
        let stderr = read_all(child.stderr.take().expect("piped"));

        let started = Instant::now();
        let status = loop {
            let ended = child.try_wait();
            if let Some(status) = ended.with_context(|| format!("waiting for {name}"))? {
                break status;
            }
            let stop = if cancel.load(Ordering::Relaxed) {
                Some(anyhow!("the request was stopped"))
            } else if started.elapsed() >= self.timeout {
                let seconds = self.timeout.as_secs_f32();
                Some(anyhow!(
                    "no answer within {seconds:.0} s; the {name} command was stopped"
                ))
            } else {
                None
            };
            if let Some(reason) = stop {
                let _ = child.kill();
                let _ = child.wait();
                return Err(reason);
            }
            std::thread::sleep(CHECK_EVERY);
        };
        let (printed, complaints) = (finished(stdout), finished(stderr));
        if status.success() {
            return reply(&printed);
        }
        // What the command reported in its JSON, else the last thing it printed for people.
        let detail = match reply(&printed) {
            Err(error) if !printed.trim().is_empty() => Some(format!("{error:#}")),
            _ => last_line(&complaints).or_else(|| last_line(&printed)),
        };
        match detail {
            Some(detail) => bail!("the {name} command failed ({status}): {detail}"),
            None => bail!("the {name} command failed ({status})"),
        }
    }
}

/// A working directory that is no project. The CLI takes instructions from `CLAUDE.md` files
/// in the folder it runs in and those above it, and a project's are about that project: this
/// repository's forbid agents to write music.
fn neutral_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("music-maker-propose");
    match std::fs::create_dir_all(&dir) {
        Ok(()) => dir,
        Err(_) => std::env::temp_dir(),
    }
}

/// Reads `pipe` to its end on a thread of its own.
fn read_all(mut pipe: impl Read + Send + 'static) -> Receiver<String> {
    let (sender, text) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    text
}

/// What a command that has ended printed. A pipe something else still holds open is given a
/// moment, then left.
fn finished(text: Receiver<String>) -> String {
    text.recv_timeout(Duration::from_secs(2))
        .unwrap_or_default()
}

fn last_line(text: &str) -> Option<String> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    Some(line.trim().to_owned())
}

/// The answer in what `claude --print --output-format json` printed: one JSON object of type
/// `result` (or a list of messages ending in one), on a line of its own. It holds the answer
/// as `structured_output` when a schema was given and the model kept to it, and as text in
/// `result`; `is_error` says the run failed, with the reason in `result`. Anything else
/// printed is passed on as the answer, for [`parse`](super::answer::parse) to judge.
pub fn reply(printed: &str) -> Result<String> {
    let printed = printed.trim();
    if printed.is_empty() {
        bail!("the claude command printed nothing");
    }
    let Some(result) = result_message(printed) else {
        return Ok(printed.to_owned());
    };
    let text = result.get("result").and_then(Value::as_str).unwrap_or("");
    let kind = result.get("subtype").and_then(Value::as_str).unwrap_or("");
    if result.get("is_error").and_then(Value::as_bool) == Some(true) {
        let errors: Vec<&str> = result
            .get("errors")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let reason = [text, &errors.join("; "), kind]
            .into_iter()
            .find(|reason| !reason.trim().is_empty())
            .unwrap_or("no reason given")
            .to_owned();
        bail!("Claude Code reported an error: {reason}");
    }
    match result.get("structured_output") {
        Some(structured) if !structured.is_null() => Ok(structured.to_string()),
        _ if !text.trim().is_empty() => Ok(text.to_owned()),
        _ if kind.is_empty() || kind == "success" => bail!("Claude Code gave no answer"),
        _ => bail!("Claude Code gave no answer ({kind})"),
    }
}

/// The `result` message in the CLI's JSON output, if `printed` is that output: all of it, or
/// its last line of JSON when a notice was printed before it.
fn result_message(printed: &str) -> Option<Value> {
    let is_result = |value: &Value| value.get("type").and_then(Value::as_str) == Some("result");
    let json = |text: &str| serde_json::from_str::<Value>(text).ok();
    let lines = printed.lines().rev().filter_map(json);
    json(printed)
        .into_iter()
        .chain(lines)
        .find_map(|value| match value {
            Value::Array(messages) => messages.into_iter().rev().find(is_result),
            value => is_result(&value).then_some(value),
        })
}
