// Copyright contributors to Ariekei.
// SPDX-License-Identifier: Apache-2.0

//! Agent status from Claude Code hooks.
//!
//! Every `claude` that Ariekei starts gets `--settings <claude-hooks.json>`, which adds
//! `http` hooks (merged with the user's and the project's own hooks) that POST each event
//! to a localhost endpoint. Events name the terminal they come from (a header filled in
//! from the agent's environment), else their session id identifies the work item.
//! A task's agent opening a PR or an issue (`gh pr create`, …) links it to the task.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Manager as _};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentStatus {
    Starting,
    Ready,
    Working,
    WaitingForPermission,
    Finished,
    Error,
    Stopped,
}

/// The fields Ariekei uses from a hook payload; everything else is ignored.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct HookEvent {
    pub hook_event_name: String,
    pub session_id: String,
    #[serde(default)]
    pub transcript_path: Option<PathBuf>,
    #[serde(default)]
    pub notification_type: Option<String>,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_input: Option<serde_json::Value>,
    #[serde(default)]
    pub tool_response: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<serde_json::Value>,
    /// Why a session ended (SessionEnd): `clear`, `resume`, `logout`, `prompt_input_exit`, …
    #[serde(default)]
    pub reason: Option<String>,
    /// The terminal the event came from (its `TERMINAL_ENV`, sent as `TERMINAL_HEADER`).
    #[serde(skip)]
    pub terminal: Option<String>,
}

/// The variable in each agent's environment that names its terminal; the hooks send it
/// back in a header, so events find their terminal whichever conversation it is in
/// (`/clear` and `/resume` change the session id).
pub const TERMINAL_ENV: &str = "ARIEKEI_TERMINAL";
pub(crate) const TERMINAL_HEADER: &str = "X-Ariekei-Terminal";

/// Events registered in the hooks settings file. Not SessionStart: it ignores `http`
/// hooks (only `command` hooks run), so `ready` comes from the terminal's first output.
const EVENTS: [&str; 9] = [
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "Notification",
    "Stop",
    "StopFailure",
    "SessionEnd",
];

/// Tools whose call waits for the user's answer in the terminal (Claude Code's dialogs).
const USER_TOOLS: [&str; 2] = ["AskUserQuestion", "ExitPlanMode"];

/// The status an event implies, if any (e.g. most notification types change nothing).
/// Claude Code sends nothing when the user interrupts a turn (Esc, or "No" at a permission
/// prompt): `TerminalManager` tells that from the terminal (`typed`, `settle_quiet`).
pub fn status_for(event: &HookEvent) -> Option<(AgentStatus, Option<String>)> {
    use AgentStatus::*;
    let tool = || tool_detail(event);
    Some(match event.hook_event_name.as_str() {
        "UserPromptSubmit" => (Working, None),
        // Tools that ask the user something themselves: a question, the plan to approve.
        "PreToolUse" if matches!(event.tool_name.as_deref(), Some(t) if USER_TOOLS.contains(&t)) => {
            (WaitingForPermission, tool())
        }
        // A failed tool call does not end the turn: the agent goes on with the error.
        "PreToolUse" | "PostToolUse" | "PostToolUseFailure" => (Working, tool()),
        "PermissionRequest" => (WaitingForPermission, tool()),
        "Notification" => match event.notification_type.as_deref() {
            Some("permission_prompt") => (WaitingForPermission, None),
            Some("idle_prompt") => (Finished, None),
            _ => return None,
        },
        "Stop" => (Finished, None),
        "StopFailure" => (Error, event.error.as_ref().map(|e| e.to_string())),
        // `/clear` and `/resume` end a conversation, not the process: a new one waits.
        "SessionEnd" => match event.reason.as_deref() {
            Some("clear" | "resume") => (Ready, None),
            _ => (Stopped, None),
        },
        _ => return None,
    })
}

/// The tool an event is about, with what it acts on: `Bash ./gradlew test`, `Edit src/a.rs`.
fn tool_detail(event: &HookEvent) -> Option<String> {
    let name = event.tool_name.clone()?;
    let input = event.tool_input.as_ref();
    let target = ["command", "file_path", "path", "pattern", "url"]
        .iter()
        .find_map(|k| input?.get(*k)?.as_str())
        .map(|t| t.lines().next().unwrap_or_default().trim().to_owned());
    Some(match target {
        Some(t) if !t.is_empty() => {
            let t = if t.chars().count() > 160 {
                format!("{}…", t.chars().take(160).collect::<String>())
            } else {
                t
            };
            format!("{name} {t}")
        }
        _ => name,
    })
}

/// The PRs and issues of `owner/name` that a finished tool call created, as ("pr" | "issue",
/// number): from what `gh pr create` / `gh issue create` print (their URL), or the response
/// of a GitHub tool that creates one (e.g. an MCP server's `create_pull_request`).
pub fn created_links(event: &HookEvent, owner: &str, name: &str) -> Vec<(&'static str, i64)> {
    if event.hook_event_name != "PostToolUse" {
        return vec![];
    }
    let tool = event
        .tool_name
        .as_deref()
        .unwrap_or_default()
        .to_lowercase();
    let (prs, issues) = if tool == "bash" {
        let command = event
            .tool_input
            .as_ref()
            .and_then(|i| i["command"].as_str())
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (
            command.contains("gh pr create"),
            command.contains("gh issue create"),
        )
    } else {
        // The tool's own name, not a longer one (`create_pull_request_review` creates no PR).
        (
            tool.ends_with("create_pull_request"),
            tool.ends_with("create_issue"),
        )
    };
    if !prs && !issues {
        return vec![];
    }
    let Some(response) = event.tool_response.as_ref() else {
        return vec![];
    };
    let text = response.to_string();
    // ASCII case only: it keeps every byte where it is (`to_lowercase` changes the length of
    // e.g. "İ"), so offsets found in `lower` hold in `text`.
    let prefix = format!("https://github.com/{owner}/{name}/").to_ascii_lowercase();
    let mut found = vec![];
    let lower = text.to_ascii_lowercase();
    for (at, _) in lower.match_indices(&prefix) {
        let rest = &text[at + prefix.len()..];
        let (kind, rest) = if let Some(r) = rest.strip_prefix("pull/").filter(|_| prs) {
            ("pr", r)
        } else if let Some(r) = rest.strip_prefix("issues/").filter(|_| issues) {
            ("issue", r)
        } else {
            continue;
        };
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(number) = digits.parse()
            && !found.contains(&(kind, number))
        {
            found.push((kind, number));
        }
    }
    found
}

/// PRs and issues a task's agent opened on GitHub, to add to the Inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskOpened {
    pub task: i64,
    pub repo: i64,
    /// ("pr" | "issue", number), see `created_links`.
    pub links: Vec<(&'static str, i64)>,
}

/// What the task behind terminal `key` just opened on GitHub, if anything.
fn opened_by_task(state: &crate::AppState, key: &str, event: &HookEvent) -> Option<TaskOpened> {
    let task = state.store.item(key.parse().ok()?).ok()?;
    if !task.is_task() {
        return None;
    }
    let repo = state.store.repo(task.repo_id).ok()??;
    let links = created_links(event, &repo.owner, &repo.name);
    (!links.is_empty()).then_some(TaskOpened {
        task: task.id,
        repo: repo.id,
        links,
    })
}

/// Adds what a task's agent opened on GitHub to the Inbox (fetching each from GitHub), then
/// refreshes it.
pub fn track_opened(state: &crate::AppState, links: &TaskOpened) {
    for (kind, number) in &links.links {
        if let Err(e) = crate::workitem::track_opened(state, links.task, kind, *number) {
            tracing::warn!(
                "could not add {kind} #{number} that task {} opened: {e}",
                links.task
            );
        }
    }
    state.events.inbox_changed(links.repo);
}

/// Hooks settings for `claude --settings`: one http hook per event, posting to `url` with
/// the agent's terminal in a header. Ariekei's own tools (`mcp`) need no permission, except
/// the one that posts the review on GitHub (`drafts::SUBMIT_TOOL`): Claude Code asks the user.
fn settings_json(url: &str) -> serde_json::Value {
    let hook = serde_json::json!([{ "hooks": [{
        "type": "http",
        "url": url,
        "timeout": 5,
        "headers": { TERMINAL_HEADER: format!("${TERMINAL_ENV}") },
        "allowedEnvVars": [TERMINAL_ENV],
    }] }]);
    let hooks: serde_json::Map<String, serde_json::Value> = EVENTS
        .iter()
        .map(|e| (e.to_string(), hook.clone()))
        .collect();
    serde_json::json!({
        "hooks": hooks,
        "permissions": { "allow": allowed_tools() },
    })
}

/// Ariekei's tools the agent may use without asking (`mcp__<server>__<tool>`).
fn allowed_tools() -> Vec<String> {
    [crate::drafts::tools(), crate::impact::tools()]
        .iter()
        .filter_map(serde_json::Value::as_array)
        .flatten()
        .filter_map(|t| t["name"].as_str())
        .filter(|name| *name != crate::drafts::SUBMIT_TOOL)
        .map(|name| format!("mcp__{}__{name}", crate::mcp::SERVER))
        .collect()
}

pub struct HookServer {
    pub settings_path: PathBuf,
}

impl HookServer {
    /// Binds a localhost port, writes the hooks settings file into `data_dir` and serves
    /// hook requests on a background thread. Each event goes to `on_event`.
    #[cfg(test)]
    pub fn start(
        data_dir: &Path,
        on_event: impl Fn(HookEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::start_deciding(data_dir, |_| None, on_event)
    }

    /// `start`, where `decide` answers each event first: the JSON body Claude Code gets
    /// (e.g. a PreToolUse refusal), or None for no decision (`{}`).
    pub fn start_deciding(
        data_dir: &Path,
        decide: impl Fn(&HookEvent) -> Option<serde_json::Value> + Send + 'static,
        on_event: impl Fn(HookEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let token = uuid::Uuid::new_v4().simple().to_string();
        let path = format!("/hook/{token}");

        let settings_path = data_dir.join("claude-hooks.json");
        let settings = settings_json(&format!("http://127.0.0.1:{port}{path}"));
        std::fs::write(&settings_path, serde_json::to_vec_pretty(&settings)?)?;

        std::thread::Builder::new()
            .name("hook-server".into())
            .spawn(move || {
                // A bug in deciding must not end the server: then there is no decision.
                let decide = |e: &HookEvent| {
                    catch_unwind(AssertUnwindSafe(|| decide(e))).unwrap_or_else(|_| {
                        tracing::error!("deciding on a {} hook event failed", e.hook_event_name);
                        None
                    })
                };
                for stream in listener.incoming().flatten() {
                    match handle(stream, &path, &decide) {
                        // A bug in handling one event must not end the server, and with it
                        // every agent's status.
                        Ok(Some(event)) => {
                            let name = event.hook_event_name.clone();
                            if catch_unwind(AssertUnwindSafe(|| on_event(event))).is_err() {
                                tracing::error!("handling a {name} hook event failed");
                            }
                        }
                        Ok(None) => {}
                        Err(e) => tracing::debug!("hook request failed: {e}"),
                    }
                }
            })?;
        Ok(Self { settings_path })
    }
}

/// One HTTP request to a localhost endpoint of Ariekei (hooks, `mcp`).
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    /// The agent's terminal (`TERMINAL_HEADER`), when given.
    pub terminal: Option<String>,
    pub body: Vec<u8>,
}

/// Reads one HTTP request from `stream`.
pub(crate) fn read_request(stream: &TcpStream) -> std::io::Result<Request> {
    // Generous for a loaded machine; Claude Code sends each event in one small request.
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));

    let mut content_length = 0usize;
    let mut terminal = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let (name, value) = (name.trim(), value.trim());
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case(TERMINAL_HEADER) && !value.is_empty() {
                // Empty where Claude Code may not fill it in (`httpHookAllowedEnvVars`).
                terminal = Some(value.to_owned());
            }
        }
    }
    // Requests are small; refuse anything absurd rather than buffering it.
    let mut body = vec![0; content_length.min(1 << 20)];
    reader.read_exact(&mut body)?;
    Ok(Request {
        method: method.to_owned(),
        path: path.to_owned(),
        terminal,
        body,
    })
}

/// Answers a request with `status` (e.g. "200 OK") and a JSON `body`, if any, and closes the
/// connection.
pub(crate) fn respond(
    mut stream: &TcpStream,
    status: &str,
    body: Option<&[u8]>,
) -> std::io::Result<()> {
    let mut response = format!("HTTP/1.1 {status}\r\n");
    if body.is_some() {
        response.push_str("Content-Type: application/json\r\n");
    }
    response.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.map_or(0, <[u8]>::len)
    ));
    let mut bytes = response.into_bytes();
    bytes.extend_from_slice(body.unwrap_or_default());
    stream.write_all(&bytes)?;
    // Close our side cleanly so the client reads the whole answer (Windows otherwise may
    // reset a connection closed right after the write).
    let _ = stream.shutdown(std::net::Shutdown::Write);
    Ok(())
}

/// Reads one HTTP request, answers it right away, and returns the parsed event.
/// Requests for any other path (wrong token) are rejected with 404.
fn handle(
    stream: TcpStream,
    expected_path: &str,
    decide: &dyn Fn(&HookEvent) -> Option<serde_json::Value>,
) -> std::io::Result<Option<HookEvent>> {
    let request = read_request(&stream)?;
    let accepted = request.method == "POST" && request.path == expected_path;
    if !accepted {
        respond(&stream, "404 Not Found", None)?;
        return Ok(None);
    }
    let event = serde_json::from_slice(&request.body)
        .ok()
        .map(|event| HookEvent {
            terminal: request.terminal,
            ..event
        });
    let answer = event.as_ref().and_then(decide);
    let body = answer.map_or_else(|| b"{}".to_vec(), |a| a.to_string().into_bytes());
    respond(&stream, "200 OK", Some(&body))?;
    Ok(event)
}

/// What Claude Code gets for an event (`HookServer::start_deciding`), if anything.
pub fn decide(app: &AppHandle, event: &HookEvent) -> Option<serde_json::Value> {
    decide_for(&*app.try_state::<crate::AppState>()?, event)
}

/// For a prompt, what is noted for the agent (`store::add_agent_note`), as context that
/// comes with it; for a PreToolUse event, a refusal of a shell command of a private mirror's
/// agent that would take its work elsewhere (`mirror::refusal`), with the reason, which the
/// agent sees.
pub(crate) fn decide_for(state: &crate::AppState, event: &HookEvent) -> Option<serde_json::Value> {
    if event.hook_event_name == "UserPromptSubmit" {
        let key = state
            .terminals
            .key_for(event.terminal.as_deref(), &event.session_id)?;
        let notes = state.store.take_agent_notes(key.parse().ok()?).ok()?;
        return (!notes.is_empty()).then(|| {
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit",
                    "additionalContext": format!("Note from Ariekei: {}", notes.join("\n\n")),
                }
            })
        });
    }
    if event.hook_event_name != "PreToolUse" || event.tool_name.as_deref() != Some("Bash") {
        return None;
    }
    let command = event.tool_input.as_ref()?["command"].as_str()?;
    let key = state
        .terminals
        .key_for(event.terminal.as_deref(), &event.session_id)?;
    let id: i64 = key.parse().ok()?;
    let item = state.store.item(id).ok()?;
    let repo = state.store.repo(item.repo_id).ok()??;
    repo.mirror_of?;
    let reason = crate::mirror::refusal(command, &repo.slug())?;
    tracing::info!("{}: refused `{command}`: {reason}", item.short_name());
    Some(refusal_answer(&reason))
}

/// Claude Code's PreToolUse answer that refuses the tool call, telling the agent why.
fn refusal_answer(reason: &str) -> serde_json::Value {
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }
    })
}

/// Routes a hook event to its work item and updates the item's status. What a task's agent
/// opened on GitHub is added to the Inbox in the background (it fetches each from GitHub), and
/// so are worktrees it made noticed (`agent_worktrees`).
pub fn dispatch(app: &AppHandle, event: HookEvent) {
    // Events can arrive before the app state exists (startup race): drop those.
    let Some(state) = app.try_state::<crate::AppState>() else {
        return;
    };
    if let Some(links) = record(&state, &event) {
        let app = app.clone();
        std::thread::spawn(move || track_opened(&app.state::<crate::AppState>(), &links));
    }
    crate::agent_worktrees::after_event(app, &state, &event);
}

/// The part of `dispatch` that needs no app: records the session start and the status of
/// the event's terminal, and returns what a task's agent opened on GitHub, to be added
/// (`track_opened`).
pub fn record(state: &crate::AppState, event: &HookEvent) -> Option<TaskOpened> {
    // Hooks of terminals Ariekei did not start (or already closed) are ignored.
    let key = state
        .terminals
        .key_for(event.terminal.as_deref(), &event.session_id)?;
    let id: Option<i64> = key.parse().ok();
    // A new conversation in the terminal. After `/clear` it is the item's from now on (the
    // one to resume); one picked with `/resume` may be anyone's, so the item keeps its own.
    if let Some(ended) = state.terminals.follow(&key, &event.session_id)
        && ended.as_deref() == Some("clear")
        && let Some(id) = id
        && let Err(e) = state.store.switch_session(id, &event.session_id)
    {
        tracing::warn!("failed to record the new session: {e}");
    }
    if event.hook_event_name == "SessionEnd" {
        state.terminals.session_ended(&key, event.reason.clone());
    }
    if event.hook_event_name == "UserPromptSubmit" {
        state.terminals.prompt_submitted(&key);
    }
    if event.hook_event_name == "UserPromptSubmit"
        && let Some(id) = id
        && state
            .store
            .item(id)
            .is_ok_and(|i| i.session_id.as_deref() == Some(event.session_id.as_str()))
        && let Err(e) = state
            .store
            .mark_session_started(id, event.transcript_path.as_deref())
    {
        tracing::warn!("failed to record session start: {e}");
    }
    let links = opened_by_task(state, &key, event);
    if let Some((status, detail)) = status_for(event) {
        state.report(&key, status, detail);
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str, extra: serde_json::Value) -> HookEvent {
        let mut v = serde_json::json!({ "hook_event_name": name, "session_id": "s1", "cwd": "/w" });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn links_what_gh_and_github_tools_created_in_this_repo() {
        let bash = |command: &str, stdout: &str| {
            event(
                "PostToolUse",
                serde_json::json!({
                    "tool_name": "Bash",
                    "tool_input": { "command": command },
                    "tool_response": { "stdout": stdout, "stderr": "" }
                }),
            )
        };
        let pr = bash(
            "git push -u origin HEAD && gh  pr create --fill",
            "Creating pull request for task-1 into main in Owner/Proj\n\nhttps://github.com/owner/proj/pull/12\n",
        );
        assert_eq!(created_links(&pr, "owner", "proj"), [("pr", 12)]);
        let issue = bash(
            "gh issue create --title x --body 'see #3'",
            "https://github.com/owner/proj/issues/13\n",
        );
        assert_eq!(created_links(&issue, "owner", "proj"), [("issue", 13)]);
        // Another repo's, and URLs of a command that creates nothing.
        let elsewhere = bash("gh pr create", "https://github.com/other/proj/pull/5\n");
        assert!(created_links(&elsewhere, "owner", "proj").is_empty());
        let view = bash("gh pr view 12", "https://github.com/owner/proj/pull/12\n");
        assert!(created_links(&view, "owner", "proj").is_empty());
        let before = HookEvent {
            hook_event_name: "PreToolUse".into(),
            ..pr.clone()
        };
        assert!(created_links(&before, "owner", "proj").is_empty());
        let mcp = event(
            "PostToolUse",
            serde_json::json!({
                "tool_name": "mcp__github__create_issue",
                "tool_response": [{ "type": "text", "text": "{\"html_url\":\"https://github.com/owner/proj/issues/14\"}" }]
            }),
        );
        assert_eq!(created_links(&mcp, "owner", "proj"), [("issue", 14)]);
        // Text before the URL that lowercases to more bytes ("İ" to "i̇") shifts nothing.
        let wide = bash(
            "gh pr create --title 'İİİİ'",
            "İİİİİİİİ https://github.com/owner/proj/pull/15\n",
        );
        assert_eq!(created_links(&wide, "owner", "proj"), [("pr", 15)]);
        // A review of an existing PR, or a comment on an issue, creates neither.
        for tool in [
            "mcp__github__create_pull_request_review",
            "mcp__github__create_issue_comment",
        ] {
            let other = HookEvent {
                tool_name: Some(tool.into()),
                ..mcp.clone()
            };
            assert!(created_links(&other, "owner", "proj").is_empty(), "{tool}");
        }
    }

    #[test]
    fn details_name_the_tool_and_its_target() {
        let ask = event(
            "PermissionRequest",
            serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": "./gradlew test\necho done" } }),
        );
        assert_eq!(tool_detail(&ask).as_deref(), Some("Bash ./gradlew test"));
        let edit = event(
            "PreToolUse",
            serde_json::json!({ "tool_name": "Edit", "tool_input": { "file_path": "src/a.rs" } }),
        );
        assert_eq!(tool_detail(&edit).as_deref(), Some("Edit src/a.rs"));
        let bare = event("PreToolUse", serde_json::json!({ "tool_name": "Task" }));
        assert_eq!(tool_detail(&bare).as_deref(), Some("Task"));
    }

    #[test]
    fn maps_hook_events_to_status() {
        use AgentStatus::*;
        let none = serde_json::json!({});
        let cases = [
            (
                event("UserPromptSubmit", serde_json::json!({ "prompt": "hi" })),
                Some(Working),
            ),
            (
                event("PreToolUse", serde_json::json!({ "tool_name": "Bash" })),
                Some(Working),
            ),
            (
                event(
                    "PermissionRequest",
                    serde_json::json!({ "tool_name": "Write" }),
                ),
                Some(WaitingForPermission),
            ),
            (
                event(
                    "Notification",
                    serde_json::json!({ "notification_type": "permission_prompt" }),
                ),
                Some(WaitingForPermission),
            ),
            (
                event(
                    "Notification",
                    serde_json::json!({ "notification_type": "idle_prompt" }),
                ),
                Some(Finished),
            ),
            (
                event(
                    "Notification",
                    serde_json::json!({ "notification_type": "auth_success" }),
                ),
                None,
            ),
            (
                event(
                    "PostToolUseFailure",
                    serde_json::json!({ "tool_name": "Bash", "error": "exit 1" }),
                ),
                Some(Working),
            ),
            (
                event(
                    "PreToolUse",
                    serde_json::json!({ "tool_name": "AskUserQuestion" }),
                ),
                Some(WaitingForPermission),
            ),
            (event("Stop", none.clone()), Some(Finished)),
            (
                event("StopFailure", serde_json::json!({ "error": "rate_limit" })),
                Some(Error),
            ),
            (event("SessionEnd", none.clone()), Some(Stopped)),
            (event("PreCompact", none), None),
        ];
        for (e, expected) in cases {
            assert_eq!(
                status_for(&e).map(|(s, _)| s),
                expected,
                "{}",
                e.hook_event_name
            );
        }
        let pre = event("PreToolUse", serde_json::json!({ "tool_name": "Bash" }));
        assert_eq!(status_for(&pre).unwrap().1.as_deref(), Some("Bash"));
    }

    fn post(port: u16, path: &str, body: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        // One write, like a real HTTP client.
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn server_accepts_only_the_token_path_and_writes_settings() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = HookServer::start(dir.path(), move |e| tx.send(e).unwrap()).unwrap();

        let settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&server.settings_path).unwrap()).unwrap();
        let url = settings["hooks"]["Stop"][0]["hooks"][0]["url"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(settings["hooks"].as_object().unwrap().len(), EVENTS.len());
        let (port, path) = url
            .trim_start_matches("http://127.0.0.1:")
            .split_once('/')
            .unwrap();
        let (port, path) = (port.parse().unwrap(), format!("/{path}"));

        let body = r#"{"hook_event_name":"Stop","session_id":"abc"}"#;
        assert!(post(port, "/hook/wrong-token", body).starts_with("HTTP/1.1 404"));
        let ok = post(port, &path, body);
        assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with("{}"), "{ok}");

        let received = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            (
                received.hook_event_name.as_str(),
                received.session_id.as_str()
            ),
            ("Stop", "abc")
        );
        assert!(
            rx.try_recv().is_err(),
            "the rejected request must not produce an event"
        );
    }

    #[test]
    fn the_agent_asks_before_it_posts_a_review_and_not_for_the_rest() {
        let settings = settings_json("http://127.0.0.1:1/h");
        let allowed: Vec<&str> = settings["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(allowed.contains(&"mcp__ariekei__add_review_comment"));
        assert!(allowed.contains(&"mcp__ariekei__add_impact"));
        assert!(!allowed.contains(&"mcp__ariekei__submit_review"));
        assert!(!allowed.contains(&"mcp__ariekei"), "not the whole server");
    }

    #[test]
    fn a_decision_is_the_answer_to_its_event() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = HookServer::start_deciding(
            dir.path(),
            |e| {
                let command = e.tool_input.as_ref()?["command"].as_str()?;
                crate::mirror::refusal(command, "o/sec").map(|r| refusal_answer(&r))
            },
            move |e| tx.send(e).unwrap(),
        )
        .unwrap();
        let settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&server.settings_path).unwrap()).unwrap();
        let url = settings["hooks"]["PreToolUse"][0]["hooks"][0]["url"]
            .as_str()
            .unwrap()
            .to_owned();
        let (port, path) = url
            .trim_start_matches("http://127.0.0.1:")
            .split_once('/')
            .unwrap();
        let (port, path) = (port.parse().unwrap(), format!("/{path}"));
        let call = |command: &str| {
            let body = serde_json::json!({
                "hook_event_name": "PreToolUse", "session_id": "s", "tool_name": "Bash",
                "tool_input": { "command": command },
            });
            let answer = post(port, &path, &body.to_string());
            let json = answer.split("\r\n\r\n").nth(1).unwrap().to_owned();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        let refused = call("gh pr create -R o/proj");
        assert_eq!(
            refused["hookSpecificOutput"]["permissionDecision"], "deny",
            "{refused}"
        );
        assert!(
            refused["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .contains("o/sec")
        );
        assert_eq!(call("gh pr create"), serde_json::json!({}));
        // Decided or not, the event is handled as ever.
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn an_event_that_fails_to_be_handled_does_not_end_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let server = HookServer::start(dir.path(), move |e| {
            assert_ne!(e.session_id, "bad", "a bug");
            tx.send(e).unwrap();
        })
        .unwrap();
        let settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&server.settings_path).unwrap()).unwrap();
        let url = settings["hooks"]["Stop"][0]["hooks"][0]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("http://127.0.0.1:")
            .to_owned();
        let (port, path) = url.split_once('/').unwrap();
        let (port, path) = (port.parse().unwrap(), format!("/{path}"));
        let body =
            |session: &str| format!(r#"{{"hook_event_name":"Stop","session_id":"{session}"}}"#);
        post(port, &path, &body("bad"));
        post(port, &path, &body("good"));
        let received = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(received.session_id, "good");
    }

    mod with_app {
        use super::super::*;
        use crate::events::Sent;
        use crate::testkit::TestApp;
        use crate::workitem::create_task;
        use serde_json::json;

        fn hook(session: &str, name: &str, extra: serde_json::Value) -> HookEvent {
            let mut v = json!({"hook_event_name": name, "session_id": session});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value(v).unwrap()
        }

        #[test]
        fn hooks_of_a_tasks_agent_set_its_status_and_add_what_it_opened() {
            let app = TestApp::new();
            let task = create_task(&app.state, Some(app.repo.clone()), "Hooks", "", "").unwrap();
            app.start_agent(task);
            let key = task.to_string();
            let session = app.state.store.item(task).unwrap().session_id.unwrap();

            assert_eq!(
                record(
                    &app.state,
                    &hook(
                        &session,
                        "UserPromptSubmit",
                        json!({"transcript_path": "/t.jsonl"})
                    )
                ),
                None
            );
            assert_eq!(app.state.terminals.status(&key), Some(AgentStatus::Working));
            assert!(app.state.store.item(task).unwrap().session_started);
            record(
                &app.state,
                &hook(
                    &session,
                    "PermissionRequest",
                    json!({"tool_name": "Bash", "tool_input": {"command": "rm -r build"}}),
                ),
            );
            assert_eq!(
                app.state.terminals.status(&key),
                Some(AgentStatus::WaitingForPermission)
            );
            assert!(
                app.events
                    .notices()
                    .iter()
                    .any(|(kind, title, body)| kind == "needs-you"
                        && title == "T1 Hooks"
                        && body.contains("rm -r build"))
            );

            app.add_pr(json!({"number": 30, "title": "From the task", "head_ref": "main"}));
            let links = record(
                &app.state,
                &hook(
                    &session,
                    "PostToolUse",
                    json!({
                        "tool_name": "Bash",
                        "tool_input": {"command": "gh pr create --fill"},
                        "tool_response": {"stdout": "https://github.com/owner/proj/pull/30\n"}
                    }),
                ),
            )
            .expect("a PR to add");
            assert_eq!(
                links,
                TaskOpened {
                    task,
                    repo: app.repo.id,
                    links: vec![("pr", 30)]
                }
            );
            track_opened(&app.state, &links);
            let pr = app.item(30);
            assert!(pr.tracked && pr.origin.is_some());
            assert!(app.events.take().contains(&Sent::InboxChanged(app.repo.id)));

            // Hooks of sessions Ariekei did not start change nothing.
            assert_eq!(
                record(&app.state, &hook("someone-else", "Stop", json!({}))),
                None
            );
            assert_eq!(
                app.state.terminals.status(&key),
                Some(AgentStatus::Working),
                "PostToolUse said working"
            );
        }

        #[test]
        fn the_terminal_is_followed_into_a_new_conversation() {
            let app = TestApp::new();
            let task = create_task(&app.state, Some(app.repo.clone()), "Clear", "", "").unwrap();
            app.start_agent(task);
            let key = task.to_string();
            let first = app.state.store.item(task).unwrap().session_id.unwrap();
            let token = app.state.terminals.token(&key).unwrap();
            let from_terminal = |session: &str, name: &str, extra: serde_json::Value| {
                let event = HookEvent {
                    terminal: Some(token.clone()),
                    ..hook(session, name, extra)
                };
                record(&app.state, &event);
            };
            let status = || app.state.terminals.status(&key);
            from_terminal(
                &first,
                "UserPromptSubmit",
                json!({"transcript_path": "/t1.jsonl"}),
            );

            // `/clear` ends the conversation, not the agent; the next one is the item's.
            from_terminal(&first, "SessionEnd", json!({"reason": "clear"}));
            assert_eq!(status(), Some(AgentStatus::Ready));
            from_terminal(
                "second",
                "UserPromptSubmit",
                json!({"transcript_path": "/t2.jsonl"}),
            );
            assert_eq!(status(), Some(AgentStatus::Working));
            let item = app.state.store.item(task).unwrap();
            assert_eq!(
                (
                    item.session_id.as_deref(),
                    item.session_started,
                    item.transcript_path.as_deref(),
                    item.past_transcripts
                ),
                (
                    Some("second"),
                    true,
                    Some(Path::new("/t2.jsonl")),
                    vec![PathBuf::from("/t1.jsonl")]
                )
            );
            from_terminal("second", "Stop", json!({}));
            assert_eq!(status(), Some(AgentStatus::Finished));

            // A conversation picked with `/resume` is followed, but the item keeps its own.
            from_terminal("second", "SessionEnd", json!({"reason": "resume"}));
            from_terminal(
                "someone's",
                "UserPromptSubmit",
                json!({"transcript_path": "/t3.jsonl"}),
            );
            assert_eq!(status(), Some(AgentStatus::Working));
            let item = app.state.store.item(task).unwrap();
            assert_eq!(
                (item.session_id.as_deref(), item.transcript_path.as_deref()),
                (Some("second"), Some(Path::new("/t2.jsonl")))
            );

            // Without the header, an event finds its terminal by its current session only.
            record(&app.state, &hook("second", "Stop", json!({})));
            assert_eq!(status(), Some(AgentStatus::Working));
            record(&app.state, &hook("someone's", "Stop", json!({})));
            assert_eq!(status(), Some(AgentStatus::Finished));

            // Quitting ends the process.
            from_terminal(
                "someone's",
                "SessionEnd",
                json!({"reason": "prompt_input_exit"}),
            );
            assert_eq!(status(), Some(AgentStatus::Stopped));
        }

        #[test]
        fn a_pr_agent_opening_a_pr_adds_nothing() {
            let app = TestApp::new();
            let (id, _) = app.pr_with_worktree(10, "feature/x");
            app.start_agent(id);
            let session = app.state.store.item(id).unwrap().session_id.unwrap();
            app.add_pr(json!({"number": 31, "title": "Other", "head_ref": "main"}));
            let links = record(
                &app.state,
                &hook(
                    &session,
                    "PostToolUse",
                    json!({
                        "tool_name": "Bash",
                        "tool_input": {"command": "gh pr create --fill"},
                        "tool_response": {"stdout": "https://github.com/owner/proj/pull/31\n"}
                    }),
                ),
            );
            assert_eq!(links, None, "only a task's agent links what it opens");
        }
    }
}
