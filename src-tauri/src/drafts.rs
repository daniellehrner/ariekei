// Copyright contributors to Ariekei.
// SPDX-License-Identifier: Apache-2.0

//! Review drafts: the line comments of a review until it is submitted to GitHub, the user's
//! (made in the Review tab) and those the item's agent drafts with Ariekei's tools (`mcp`).
//! The Review tab shows them all at their lines, where the user edits them, sends one back
//! to the agent, and submits them.

use crate::AppState;
use crate::github::{LineComment, ThreadReply};
use crate::store::{DraftAnchor, ReviewDraft, ThreadRef};
use crate::workitem::InPr;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

pub fn list(state: &AppState, id: i64) -> Result<Vec<ReviewDraft>, String> {
    state.store.drafts(id)
}

/// The user's new draft on item `id`.
pub fn add(state: &AppState, id: i64, at: &DraftAnchor, text: &str) -> Result<i64, String> {
    let draft = state.store.add_draft(id, at, text, "user", None)?;
    state.events.drafts_changed(id);
    Ok(draft)
}

/// The user changed the text of a draft.
pub fn edit(state: &AppState, id: i64, draft: i64, text: &str) -> Result<(), String> {
    if !state.store.edit_draft(id, draft, text, true)? {
        return Err("the draft is gone".into());
    }
    state.events.drafts_changed(id);
    Ok(())
}

pub fn delete(state: &AppState, id: i64, drafts: &[i64]) -> Result<(), String> {
    state.store.delete_drafts(id, drafts)?;
    state.events.drafts_changed(id);
    Ok(())
}

// --- submitting ----------------------------------------------------------------------

/// How a review's drafts go to GitHub: line comments, and replies into their threads. Nothing
/// goes into the review's text instead: a draft GitHub would not take on its lines stops the
/// review (`problems`), with what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub line: Vec<LineComment>,
    pub replies: Vec<ThreadReply>,
    /// The commit the review goes on: the one its line drafts were written on (see
    /// `review_commit`).
    pub commit: String,
    /// The drafts submitted.
    pub drafts: Vec<ReviewDraft>,
    /// Why drafts cannot go on their lines, each saying what to do. The review does not go
    /// while there are any.
    pub problems: Vec<String>,
}

/// Line ranges GitHub takes line comments on, per path, on each side of the diff
/// (`workitem::comment_ranges`).
#[derive(Debug, Clone, Default)]
pub struct Ranges {
    pub new: HashMap<String, Vec<(u32, u32)>>,
    pub old: HashMap<String, Vec<(u32, u32)>>,
}

/// A commit as people read it.
fn short(commit: &str) -> &str {
    &commit[..commit.len().min(8)]
}

/// A draft as the problems name it: its id, file and lines.
fn named(d: &ReviewDraft) -> String {
    let at = &d.anchor;
    let file = at.path.rsplit('/').next().unwrap_or(&at.path);
    let lines = match at.from_line == at.to_line {
        true => at.to_line.to_string(),
        false => format!("{}–{}", at.from_line, at.to_line),
    };
    let before = if at.old() { " (before the change)" } else { "" };
    format!("#{} on {file}:{lines}{before}", d.id)
}

/// "#1", "#1 and #2", "#1, #2 and #3".
fn ids(drafts: &[&ReviewDraft]) -> String {
    let ids: Vec<String> = drafts.iter().map(|d| format!("#{}", d.id)).collect();
    match ids.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// The commit a review of `drafts` goes on. GitHub takes a review's line comments on one
/// commit of the PR: the one its drafts on the version after the change were written on, even
/// when the author pushed since (GitHub carries them over to the newer head). With drafts on
/// the version before the change only, the head the Review tab shows (`shown`); without line
/// drafts, `fallback`. Drafts on uncommitted changes, or on several commits, stop the review.
pub fn review_commit(
    drafts: &[ReviewDraft],
    shown: &str,
    fallback: &str,
) -> Result<String, Vec<String>> {
    let lines: Vec<&ReviewDraft> = drafts.iter().filter(|d| d.reply_to.is_none()).collect();
    let mut problems: Vec<String> = lines
        .iter()
        .filter(|d| !d.anchor.old() && d.anchor.rev.is_none())
        .map(|d| {
            format!(
                "{} is on uncommitted changes in the worktree, which GitHub does not have. \
                 Commit them, or remove the draft and write it again on the PR's last commit \
                 (pick it in the Review tab's scope).",
                named(d)
            )
        })
        .collect();
    let mut on: Vec<(&str, Vec<&ReviewDraft>)> = vec![];
    for d in lines.iter().filter(|d| !d.anchor.old()) {
        let Some(rev) = d.anchor.rev.as_deref() else {
            continue;
        };
        match on.iter_mut().find(|(r, _)| *r == rev) {
            Some((_, these)) => these.push(d),
            None => on.push((rev, vec![d])),
        }
    }
    if on.len() > 1 {
        let versions: Vec<String> = on
            .iter()
            .map(|(rev, these)| format!("{} on {}", ids(these), short(rev)))
            .collect();
        let elsewhere: Vec<&ReviewDraft> = on
            .iter()
            .filter(|(rev, _)| *rev != shown)
            .flat_map(|(_, these)| these.iter().copied())
            .collect();
        let them = if elsewhere.len() == 1 { "it" } else { "them" };
        problems.push(format!(
            "The drafts are on different versions of the PR ({}), and a review goes on one. \
             Remove {} and write {them} again on {}, the version the Review tab shows (or ask \
             the agent to move {them}).",
            versions.join("; "),
            ids(&elsewhere),
            short(shown)
        ));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(match on.first() {
        Some((rev, _)) => (*rev).to_owned(),
        None if !lines.is_empty() => shown.to_owned(),
        None => fallback.to_owned(),
    })
}

/// GitHub takes a line comment only on lines of the PR's diff at the review's `commit`
/// (`ranges`: its hunks with the 3 lines around them): on the new side at `commit`, on the old
/// side at `base` (the version before the change, where that diff starts), as LEFT comments.
/// Any other draft is a problem that stops the review. A reply goes into its thread, wherever
/// that is.
pub fn classify(drafts: Vec<ReviewDraft>, commit: &str, base: &str, ranges: &Ranges) -> Plan {
    let mut plan = Plan {
        line: vec![],
        replies: vec![],
        commit: commit.to_owned(),
        drafts: vec![],
        problems: vec![],
    };
    for d in drafts {
        if let Some(r) = &d.reply_to {
            plan.replies.push(ThreadReply {
                thread: r.thread.clone(),
                body: d.text.trim().to_owned(),
            });
            plan.drafts.push(d);
            continue;
        }
        let at = &d.anchor;
        let (side, version, ranges) = match at.old() {
            true => ("LEFT", base, &ranges.old),
            false => ("RIGHT", commit, &ranges.new),
        };
        let hunks = ranges.get(&at.path).filter(|r| !r.is_empty());
        let in_hunk = hunks.is_some_and(|r| {
            r.iter()
                .any(|&(first, last)| first <= at.from_line && at.to_line <= last)
        });
        let rev = match at.rev.as_deref() {
            Some(rev) => short(rev),
            None => "uncommitted changes",
        };
        let elsewhere = at.rev.as_deref() != Some(version);
        let problem = if elsewhere && at.old() {
            Some(format!(
                "{} is on the version before the change as it was at {}, but the PR's diff at \
                 {} starts at {} (the base branch was merged into it since). Remove it and \
                 write it again in the Review tab as it is now.",
                named(&d),
                rev,
                short(commit),
                short(base)
            ))
        } else if elsewhere {
            Some(format!(
                "{} is on {}, not on {}, which the review goes on. Remove it and write it again \
                 on {}.",
                named(&d),
                rev,
                short(commit),
                short(commit)
            ))
        } else if hunks.is_none() {
            Some(format!(
                "{} is in a file this PR does not change, and GitHub takes line comments only on \
                 the PR's diff. Remove it and say it in the summary instead.",
                named(&d)
            ))
        } else if !in_hunk && at.old() {
            Some(format!(
                "{} is not on a deleted line or within 3 lines of one, which is where GitHub \
                 takes comments on the version before the change. Remove it and comment on the \
                 deleted lines it is about, or say it in the summary instead.",
                named(&d)
            ))
        } else if !in_hunk {
            Some(format!(
                "{} is not on a changed line or within 3 lines of one, which is where GitHub \
                 takes line comments. Remove it and comment on the changed lines it is about, \
                 or say it in the summary instead.",
                named(&d)
            ))
        } else {
            None
        };
        match problem {
            Some(problem) => plan.problems.push(problem),
            None => plan.line.push(LineComment {
                path: at.path.clone(),
                line: at.to_line,
                start_line: (at.from_line < at.to_line).then_some(at.from_line),
                side: side.into(),
                body: d.text.trim().to_owned(),
            }),
        }
        plan.drafts.push(d);
    }
    plan
}

/// How item `id`'s drafts (`only` those, if given) would go to GitHub: on the commit they were
/// written on (see `review_commit`), checked against the PR on GitHub. Without line drafts the
/// review is of `commit` (the PR's head as the user's form showed it), by default the head
/// GitHub has now.
pub fn plan(
    state: &AppState,
    id: i64,
    only: Option<&[i64]>,
    commit: Option<&str>,
) -> Result<Plan, String> {
    let item = state.store.item(id)?;
    if item.kind != "pr" {
        return Err("only a pull request's review goes to GitHub".into());
    }
    let drafts: Vec<ReviewDraft> = state
        .store
        .drafts(id)?
        .into_iter()
        .filter(|d| only.is_none_or(|ids| ids.contains(&d.id)))
        .collect();
    let pr_head = crate::workitem::summary(&item)?.head_sha;
    let fallback = commit
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| pr_head.clone());
    let lines: Vec<&ReviewDraft> = drafts.iter().filter(|d| d.reply_to.is_none()).collect();
    let stopped = |commit: String, problems: Vec<String>| Plan {
        line: vec![],
        replies: vec![],
        commit,
        drafts: drafts.clone(),
        problems,
    };
    if lines.is_empty() {
        return Ok(classify(drafts.clone(), &fallback, "", &Ranges::default()));
    }
    let (dir, _, shown) = crate::workitem::review_range(state, id)?;
    let commit = match review_commit(&drafts, &shown, &fallback) {
        Ok(commit) => commit,
        Err(problems) => return Ok(stopped(fallback, problems)),
    };
    if !crate::git::commit_exists(&dir, &commit) {
        return Ok(stopped(
            commit.clone(),
            vec![format!(
                "{}, the version {} are on, is no longer in the clone. Remove them and write \
                 them again on {}, the version the Review tab shows.",
                short(&commit),
                ids(&lines),
                short(&shown)
            )],
        ));
    }
    let problem = match crate::workitem::in_pr(state, id, &commit, &pr_head)? {
        InPr::Yes => None,
        InPr::Ahead => Some(format!(
            "{}, the version {} are on, has commits GitHub does not have yet (the worktree is \
             ahead of the PR), so GitHub would not take them there. Push those commits first, \
             or remove the drafts and write them again on {}, the PR's head on GitHub.",
            short(&commit),
            ids(&lines),
            short(&pr_head)
        )),
        InPr::No => Some(format!(
            "{}, the version {} are on, is no longer part of the PR on GitHub (its history was \
             rewritten, e.g. by a force-push), so GitHub would not take them there. Bring the \
             review up to the PR's new version first (Update in the bar about GitHub's commits, \
             or Reload in the Review tab), then remove them and write them again where they \
             belong now (or ask the agent to move them).",
            short(&commit),
            ids(&lines)
        )),
    };
    if let Some(problem) = problem {
        return Ok(stopped(commit.clone(), vec![problem]));
    }
    let paths = |old: bool| {
        let mut paths: Vec<String> = lines
            .iter()
            .filter(|d| d.anchor.old() == old)
            .map(|d| d.anchor.path.clone())
            .collect();
        paths.sort();
        paths.dedup();
        paths
    };
    let ranges_of = |old: bool| -> Result<HashMap<String, Vec<(u32, u32)>>, String> {
        let paths = paths(old);
        if paths.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(
            crate::workitem::comment_ranges(state, id, &paths, &commit, old)?
                .into_iter()
                .collect(),
        )
    };
    let ranges = Ranges {
        new: ranges_of(false)?,
        old: ranges_of(true)?,
    };
    let base = if ranges.old.is_empty() {
        String::new()
    } else {
        crate::workitem::base_at(state, id, &commit)?
    };
    Ok(classify(drafts, &commit, &base, &ranges))
}

/// What the Submit form shows before the review goes: how many drafts go where, and which,
/// or what stops them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub line: usize,
    pub replies: usize,
    /// The commit the review goes on.
    pub commit: String,
    /// The PR's head on GitHub: newer than `commit` when the author pushed since the drafts.
    pub pr_head: String,
    pub drafts: Vec<i64>,
    /// What stops the review, each saying what to do (see `Plan::problems`).
    pub problems: Vec<String>,
}

pub fn preview(state: &AppState, id: i64) -> Result<Preview, String> {
    let p = plan(state, id, None, None)?;
    let pr_head = crate::workitem::summary(&state.store.item(id)?)?.head_sha;
    Ok(Preview {
        line: p.line.len(),
        replies: p.replies.len(),
        drafts: p.drafts.iter().map(|d| d.id).collect(),
        commit: p.commit,
        pr_head,
        problems: p.problems,
    })
}

/// A review submitted: where it is, and how its drafts went.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Submitted {
    pub url: String,
    pub line: usize,
    pub replies: usize,
}

/// Submits item `id`'s drafts (`only` those, as the user's Submit form showed them; else all)
/// to GitHub as a review (see `plan`; `commit`: the PR's head as the form showed it), `summary`
/// its text, and deletes them. A draft GitHub would not take on its lines stops it: the error
/// names each and says what to do. Drafts of the agent's that the user submitted are noted for it (`by_agent`:
/// it submitted them itself, and its tool's answer says so).
pub fn submit(
    state: &AppState,
    id: i64,
    event: &str,
    summary: &str,
    only: Option<&[i64]>,
    commit: Option<&str>,
    by_agent: bool,
) -> Result<Submitted, String> {
    let plan = plan(state, id, only, commit)?;
    if !plan.problems.is_empty() {
        let problems: Vec<String> = plan.problems.iter().map(|p| format!("- {p}")).collect();
        return Err(format!("Not submitted to GitHub:\n{}", problems.join("\n")));
    }
    let body = summary.trim().to_owned();
    if event == "REQUEST_CHANGES"
        && body.is_empty()
        && plan.line.is_empty()
        && plan.replies.is_empty()
    {
        return Err("To request changes, add a summary or a line comment.".into());
    }
    let url = crate::workitem::submit_review(
        state,
        id,
        event,
        &body,
        &plan.line,
        &plan.replies,
        &plan.commit,
    )?;
    let ids: Vec<i64> = plan.drafts.iter().map(|d| d.id).collect();
    // On GitHub now: drafts left behind would be submitted twice.
    if let Err(e) = state.store.delete_drafts(id, &ids) {
        tracing::warn!("item {id}: submitted, but its drafts stay: {e}");
    }
    state.events.drafts_changed(id);
    let agents: Vec<&ReviewDraft> = plan.drafts.iter().filter(|d| d.author == "agent").collect();
    if !by_agent && !agents.is_empty() {
        let note = submitted_note(event, &url, &agents);
        if let Err(e) = state.store.add_agent_note(id, &note) {
            tracing::warn!("item {id}: could not note the submitted drafts for its agent: {e}");
        }
    }
    Ok(Submitted {
        url,
        line: plan.line.len(),
        replies: plan.replies.len(),
    })
}

fn event_words(event: &str) -> &'static str {
    match event {
        "APPROVE" => "approving it",
        "REQUEST_CHANGES" => "requesting changes",
        _ => "commenting",
    }
}

/// What the agent is told when the user submitted drafts of its.
fn submitted_note(event: &str, url: &str, agents: &[&ReviewDraft]) -> String {
    let drafts: Vec<String> = agents
        .iter()
        .map(|d| match &d.reply_to {
            Some(r) => format!(
                "#{} (a reply in {}'s thread on {})",
                d.id,
                r.author,
                place(&d.anchor)
            ),
            None => format!("#{} on {}", d.id, place(&d.anchor)),
        })
        .collect();
    format!(
        "The user submitted their review of this pull request to GitHub, {} ({url}), with \
         your draft{} {}. {} on GitHub now, no longer drafts: update_review_comment and \
         delete_review_comment no longer reach {}.",
        event_words(event),
        if drafts.len() == 1 { "" } else { "s" },
        drafts.join(", "),
        if drafts.len() == 1 {
            "It is"
        } else {
            "They are"
        },
        if drafts.len() == 1 { "it" } else { "them" },
    )
}

/// `answer` with what is noted for the agent in terminal `terminal` (`store::add_agent_note`)
/// after it: it learns with the next tool call, if that comes before its next prompt.
pub fn with_notes(state: &AppState, terminal: Option<&str>, answer: String) -> String {
    let notes = agent_item(state, terminal)
        .and_then(|(id, _)| state.store.take_agent_notes(id))
        .unwrap_or_default();
    if notes.is_empty() {
        return answer;
    }
    format!("{answer}\n\nNote from Ariekei: {}", notes.join("\n\n"))
}

// --- the agent's tools ---------------------------------------------------------------

/// What every agent is told about the tools (MCP `instructions`): a resumed conversation does
/// not get the item's context again, the tools are all it knows.
pub const INSTRUCTIONS: &str = "Ariekei is the review workbench the user runs you in. When the \
user reviews a pull request someone else wrote and you draft review comments for them, add \
each one with add_review_comment instead of only listing it in your reply, and an answer in a \
thread someone already started with reply_to_review_thread: the user reads, edits and submits \
the drafts to GitHub from Ariekei's Review tab. Submit them yourself only when the user asks \
you to, with submit_review; never post review comments or replies to GitHub any other way.";

/// The tool that asks the user's permission each time (Claude Code's own prompt): it posts the
/// review on GitHub, for everyone to see.
pub const SUBMIT_TOOL: &str = "submit_review";

/// The tools (MCP `tools/list`).
pub fn tools() -> Value {
    let lines = "Line numbers are those of the file as committed at the worktree's HEAD (the PR's \
new version), or with `side` \"old\" those of the file before the change, at the PR's base \
(for lines the PR deletes): `line` is the last line commented on, `start_line` the first one \
when it is several.";
    let side = json!({
        "type": "string",
        "enum": ["new", "old"],
        "description": "\"old\": lines the PR deletes (or the ones around them), numbered as in the file before the change. \"new\" (the default): the PR's version.",
    });
    json!([
        {
            "name": "add_review_comment",
            "description": format!("Drafts a line comment of the review the user is writing of \
    this pull request; Ariekei shows it at those lines, where the user edits it and submits it to \
    GitHub with the rest. Write it as it should appear on GitHub, one point per comment. {lines} \
    GitHub takes line comments only on lines of the diff and the 3 lines around them; the answer \
    says when a draft is not on one. To answer in an existing thread instead, use \
    reply_to_review_thread."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The file, relative to the repository's root" },
                    "line": { "type": "integer", "minimum": 1 },
                    "start_line": { "type": "integer", "minimum": 1 },
                    "side": side,
                    "body": { "type": "string", "description": "The comment (GitHub Markdown)" },
                },
                "required": ["path", "line", "body"],
            },
        },
        {
            "name": "list_review_threads",
            "description": "Lists the PR's review threads on GitHub as they are now, resolved ones \
    too: each one's id (for reply_to_review_thread), its lines, and its comments.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "reply_to_review_thread",
            "description": "Drafts a reply in an existing review thread of this pull request, \
    e.g. to answer another reviewer or join their point; it is submitted with the user's review, \
    in that thread. The thread's id is in your context's list of unresolved threads, or from \
    list_review_threads.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thread": { "type": "string", "description": "The thread's id (PRRT_…)" },
                    "body": { "type": "string", "description": "The reply (GitHub Markdown)" },
                },
                "required": ["thread", "body"],
            },
        },
        {
            "name": "list_review_comments",
            "description": "Lists the drafts of the review, the user's and yours, replies \
    included, with their ids.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "update_review_comment",
            "description": format!("Changes a draft of the review (yours or the user's, e.g. \
    when they ask you to): its text, its lines, or both; a reply stays in its thread. {lines}"),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "body": { "type": "string" },
                    "path": { "type": "string", "description": "Another file (with `line`)" },
                    "line": { "type": "integer", "minimum": 1 },
                    "start_line": { "type": "integer", "minimum": 1 },
                    "side": side,
                },
                "required": ["id"],
            },
        },
        {
            "name": "delete_review_comment",
            "description": "Deletes a draft of the review.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "integer" } },
                "required": ["id"],
            },
        },
        {
            "name": SUBMIT_TOOL,
            "description": "Submits the review to GitHub, for everyone to see: every draft (the \
    user's and yours) goes as a line comment, replies in their threads; then they are no longer \
    drafts. A draft GitHub would not take on its lines (not in the PR's diff, or on another \
    version of the PR than the other drafts) stops the review, and the error says what to do. \
    Only when the user asks you to submit the review; they are asked to allow it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "event": {
                        "type": "string",
                        "enum": ["COMMENT", "APPROVE", "REQUEST_CHANGES"],
                        "description": "COMMENT, unless the user said to approve or to request changes",
                    },
                    "body": { "type": "string", "description": "The review's summary (GitHub Markdown), if any" },
                },
            },
        },
    ])
}

/// Runs tool `name` with `args` for the agent in terminal `terminal`: the answer for the agent,
/// or why it failed (also for the agent).
pub fn call(
    state: &AppState,
    terminal: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let (id, item) = agent_item(state, terminal)?;
    let dir = item
        .worktree_path
        .clone()
        .filter(|p| p.exists() && item.kind == "pr")
        .ok_or("Review comments can be drafted only in a pull request's worktree")?;
    let answer = match name {
        "add_review_comment" => {
            let at = anchor(state, id, &dir, &string(args, "path")?, args, false)?;
            let text = string(args, "body")?;
            let draft = state.store.add_draft(id, &at, &text, "agent", None)?;
            format!(
                "Drafted #{draft} on {}.{}",
                place(&at),
                note(state, id, &at)
            )
        }
        "list_review_threads" => {
            let threads = threads(state, id)?;
            if threads.is_empty() {
                return Ok("The pull request has no review threads.".into());
            }
            return Ok(threads
                .iter()
                .map(|t| {
                    let mut text = format!("Thread {} on {}", t.id, thread_place(t));
                    if t.resolved {
                        text.push_str(" (resolved)");
                    }
                    if t.outdated {
                        text.push_str(" (outdated: the code changed since)");
                    }
                    for c in &t.comments {
                        text.push_str(&format!("\n{}: {}", c.author, c.body.trim()));
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join("\n\n"));
        }
        "reply_to_review_thread" => {
            let wanted = string(args, "thread")?;
            let text = string(args, "body")?;
            let t = threads(state, id)?
                .into_iter()
                .find(|t| t.id == wanted.trim())
                .ok_or(format!(
                    "The pull request has no review thread {wanted}: list_review_threads lists them"
                ))?;
            let first = t.comments.first();
            let reply_to = ThreadRef {
                thread: t.id.clone(),
                author: first.map(|c| c.author.clone()).unwrap_or_default(),
                text: first
                    .map(|c| crate::context::truncate(c.body.trim(), 300).to_owned())
                    .unwrap_or_default(),
            };
            let at = thread_anchor(state, id, &dir, &t);
            let draft = state
                .store
                .add_draft(id, &at, &text, "agent", Some(&reply_to))?;
            format!(
                "Drafted #{draft}, a reply in {}'s thread on {}.",
                reply_to.author,
                thread_place(&t)
            )
        }
        "list_review_comments" => {
            let drafts = state.store.drafts(id)?;
            if drafts.is_empty() {
                return Ok("The review has no drafts.".into());
            }
            let by = |d: &ReviewDraft| match (d.author.as_str(), d.edited) {
                ("agent", false) => "you",
                ("agent", true) => "you, edited by the user",
                _ => "the user",
            };
            return Ok(drafts
                .iter()
                .map(|d| match &d.reply_to {
                    Some(r) => format!(
                        "#{} by {}, a reply in {}'s thread {} on {}:\n{}",
                        d.id,
                        by(d),
                        r.author,
                        r.thread,
                        place(&d.anchor),
                        d.text
                    ),
                    None => format!(
                        "#{} by {} on {}:\n{}",
                        d.id,
                        by(d),
                        place(&d.anchor),
                        d.text
                    ),
                })
                .collect::<Vec<_>>()
                .join("\n\n"));
        }
        "update_review_comment" => {
            let draft = int(args, "id")?.ok_or("`id` is missing")?.into();
            let current = state
                .store
                .drafts(id)?
                .into_iter()
                .find(|d| d.id == draft)
                .ok_or(format!("There is no draft #{draft}"))?;
            let mut answer = format!("Changed #{draft}.");
            let moves = ["line", "path", "start_line", "side"]
                .iter()
                .any(|k| args.get(k).is_some());
            if moves && current.reply_to.is_some() {
                return Err(format!(
                    "#{draft} is a reply in a thread: it stays there, only its body changes"
                ));
            }
            if args.get("line").is_some() {
                let path = match args.get("path") {
                    Some(_) => string(args, "path")?,
                    None => current.anchor.path.clone(),
                };
                let at = anchor(state, id, &dir, &path, args, current.anchor.old())?;
                state.store.move_draft(id, draft, &at)?;
                answer = format!("Moved #{draft} to {}.{}", place(&at), note(state, id, &at));
            } else if ["path", "start_line", "side"]
                .iter()
                .any(|k| args.get(k).is_some())
            {
                return Err("Give `line` too, to move the draft".into());
            }
            if args.get("body").is_some() {
                state
                    .store
                    .edit_draft(id, draft, &string(args, "body")?, false)?;
            }
            answer
        }
        "submit_review" => {
            let event = match args.get("event") {
                None | Some(Value::Null) => "COMMENT".to_owned(),
                Some(_) => string(args, "event")?,
            };
            if !matches!(event.as_str(), "COMMENT" | "APPROVE" | "REQUEST_CHANGES") {
                return Err("`event` is COMMENT, APPROVE or REQUEST_CHANGES".into());
            }
            let summary = match args.get("body") {
                Some(Value::String(s)) => s.clone(),
                _ => String::new(),
            };
            let done = submit(state, id, &event, &summary, None, None, true)?;
            return Ok(format!(
                "Submitted the review to GitHub, {}: {} line comment{}, {} repl{} in threads \
                 ({}). Its drafts are gone.",
                event_words(&event),
                done.line,
                if done.line == 1 { "" } else { "s" },
                done.replies,
                if done.replies == 1 { "y" } else { "ies" },
                done.url
            ));
        }
        "delete_review_comment" => {
            let draft = int(args, "id")?.ok_or("`id` is missing")?.into();
            if state.store.delete_drafts(id, &[draft])? == 0 {
                return Err(format!("There is no draft #{draft}"));
            }
            format!("Deleted #{draft}.")
        }
        _ => return Err(format!("There is no tool {name}")),
    };
    state.events.drafts_changed(id);
    Ok(answer)
}

/// The work item whose agent runs in terminal `terminal`.
pub(crate) fn agent_item(
    state: &AppState,
    terminal: Option<&str>,
) -> Result<(i64, crate::store::WorkItem), String> {
    let id = terminal
        .and_then(|t| state.terminals.key_for(Some(t), ""))
        .and_then(|key| key.parse::<i64>().ok())
        .ok_or("Ariekei does not know this agent: its tools work only in agents it started")?;
    Ok((id, state.store.item(id)?))
}

pub(crate) fn string(args: &Value, key: &str) -> Result<String, String> {
    match args.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.clone()),
        Some(_) => Err(format!("`{key}` must be a text")),
        None => Err(format!("`{key}` is missing")),
    }
}

pub(crate) fn int(args: &Value, key: &str) -> Result<Option<u32>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0)
            .map(Some)
            .ok_or(format!("`{key}` must be a line number")),
    }
}

/// `path:3` or `path:3–5`, "(before the change)" on the old side.
fn place(at: &DraftAnchor) -> String {
    let lines = if at.from_line == at.to_line {
        format!("{}:{}", at.path, at.to_line)
    } else {
        format!("{}:{}–{}", at.path, at.from_line, at.to_line)
    };
    match at.old() {
        true => format!("{lines} (before the change)"),
        false => lines,
    }
}

/// The lines `args` name (`line`, `start_line`) of `path` as committed at the HEAD of `dir`,
/// or with `side` "old" (`old`: if `args` has none) at the base of item `id`'s change: the
/// file before the change.
fn anchor(
    state: &AppState,
    id: i64,
    dir: &Path,
    path: &str,
    args: &Value,
    old: bool,
) -> Result<DraftAnchor, String> {
    let to = int(args, "line")?.ok_or("`line` is missing")?;
    let from = int(args, "start_line")?.unwrap_or(to);
    let old = match args.get("side") {
        None | Some(Value::Null) => old,
        Some(_) => match string(args, "side")?.as_str() {
            "old" => true,
            "new" => false,
            _ => return Err("`side` is \"new\" or \"old\"".into()),
        },
    };
    let (rev, version) = match old {
        true => {
            let base = crate::workitem::review_range(state, id)?.1;
            let version = format!("before the change (at the PR's base, {})", &base[..8]);
            (base, version)
        }
        false => {
            let head = crate::git::head(dir)?;
            let version = format!("at HEAD ({})", &head[..8]);
            (head, version)
        }
    };
    let path = path.trim_start_matches("./");
    let content = crate::git::git(dir, &["show", &format!("{rev}:{path}")]).map_err(|_| {
        format!(
            "{path} is not in the repository {version}: give its path from the repository's root, as committed"
        )
    })?;
    let content = String::from_utf8_lossy(&content);
    let lines: Vec<&str> = content.lines().collect();
    if from > to || to as usize > lines.len() {
        return Err(format!(
            "{path} has {} lines {version}: there are no lines {from}–{to}",
            lines.len()
        ));
    }
    Ok(DraftAnchor {
        path: path.to_owned(),
        from_line: from,
        to_line: to,
        code: lines[from as usize - 1..to as usize].join("\n"),
        rev: Some(rev),
        side: if old { "old" } else { "new" }.into(),
    })
}

/// The PR's review threads on GitHub now.
fn threads(state: &AppState, id: i64) -> Result<Vec<crate::github::Thread>, String> {
    let (item, repo) = crate::workitem::item_repo(state, id)?;
    Ok(crate::github::pr_detail(&repo.owner, &repo.name, item.number)?.threads)
}

/// `path:12`, or the path of a thread on no line.
fn thread_place(t: &crate::github::Thread) -> String {
    match t.line {
        Some(line) => format!("{}:{line}", t.path),
        None => t.path.clone(),
    }
}

/// Where a reply shows: its thread's line, in the PR's head on GitHub, or for a thread on the
/// old side (lines the PR deletes) in the version before the change (an outdated thread's line
/// is in an older version: no commit is known for it).
fn thread_anchor(state: &AppState, id: i64, dir: &Path, t: &crate::github::Thread) -> DraftAnchor {
    let line = t.line.and_then(|l| u32::try_from(l).ok()).unwrap_or(0);
    let rev = match t.left {
        _ if t.outdated => None,
        true => crate::workitem::review_range(state, id).ok().map(|r| r.1),
        false => state
            .store
            .item(id)
            .and_then(|i| crate::workitem::summary(&i))
            .ok()
            .map(|s| s.head_sha),
    }
    .filter(|sha| !sha.is_empty());
    let code = rev
        .as_ref()
        .filter(|_| line > 0)
        .and_then(|rev| crate::git::git(dir, &["show", &format!("{rev}:{}", t.path)]).ok())
        .and_then(|content| {
            String::from_utf8_lossy(&content)
                .lines()
                .nth(line as usize - 1)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    DraftAnchor {
        path: t.path.clone(),
        from_line: line,
        to_line: line,
        code,
        rev,
        side: if t.left { "old" } else { "new" }.into(),
    }
}

/// What stands in the way of a draft becoming a line comment on GitHub, or what to know about
/// it (empty when nothing): GitHub takes a review's line comments on one commit, and only on
/// lines of the PR's diff there (see `review_commit`, `workitem::comment_ranges`).
fn note(state: &AppState, id: i64, at: &DraftAnchor) -> String {
    let rev = at.rev.as_deref().unwrap_or_default();
    if at.old() {
        return old_note(state, id, at);
    }
    let pr_head = state
        .store
        .item(id)
        .and_then(|item| crate::workitem::summary(&item))
        .map(|s| s.head_sha)
        .unwrap_or_default();
    let mut notes = String::new();
    let ranges =
        crate::workitem::comment_ranges(state, id, std::slice::from_ref(&at.path), rev, false);
    let on_diff = ranges.is_ok_and(|r| {
        r.iter()
            .flat_map(|(_, ranges)| ranges)
            .any(|&(first, last)| first <= at.from_line && at.to_line <= last)
    });
    if !on_diff {
        notes.push_str(
            " Note: these lines are not all in one hunk of the PR's diff (changed lines and the \
             3 around them), so GitHub would not take it as a line comment: the review cannot \
             go with it until you move it.",
        );
    }
    let elsewhere: Vec<ReviewDraft> = state
        .store
        .drafts(id)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.reply_to.is_none() && !d.anchor.old() && d.anchor.rev.as_deref() != Some(rev))
        .collect();
    if let Some(other) = elsewhere.first() {
        let them = if elsewhere.len() == 1 {
            "it is"
        } else {
            "they are"
        };
        notes.push_str(&format!(
            " Note: {} {} on another version of the PR ({}), and a review goes on one: it \
             cannot go until {them} written again on {} (the worktree's HEAD).",
            ids(&elsewhere.iter().collect::<Vec<_>>()),
            if elsewhere.len() == 1 { "is" } else { "are" },
            short(other.anchor.rev.as_deref().unwrap_or("uncommitted changes")),
            short(rev)
        ));
    }
    if !pr_head.is_empty() && rev != pr_head {
        let behind = crate::workitem::review_range(state, id).is_ok_and(|(dir, _, _)| {
            crate::git::commit_exists(&dir, &pr_head)
                && crate::git::is_ancestor(&dir, rev, &pr_head)
        });
        notes.push_str(&match behind {
            true => format!(
                " Note: the PR has newer commits on GitHub ({}) than the worktree's HEAD ({}), \
                 where this draft is. The review goes on {}, and GitHub marks the comment \
                 outdated if those commits changed these lines.",
                short(&pr_head),
                short(rev),
                short(rev)
            ),
            false => format!(
                " Note: the worktree's HEAD ({}), where this draft is, is not part of the PR on \
                 GitHub (its head is {}), so GitHub would not take it there: the review cannot \
                 go with it until it is written again on a commit of the PR.",
                short(rev),
                short(&pr_head)
            ),
        });
    }
    notes
}

/// `note` for lines of the version before the change: GitHub takes them as LEFT comments in the
/// hunks of the PR's diff, numbered as at its base.
fn old_note(state: &AppState, id: i64, at: &DraftAnchor) -> String {
    let Ok((_, _, head)) = crate::workitem::review_range(state, id) else {
        return String::new();
    };
    let ranges =
        crate::workitem::comment_ranges(state, id, std::slice::from_ref(&at.path), &head, true);
    let on_diff = ranges.is_ok_and(|r| {
        r.iter()
            .flat_map(|(_, ranges)| ranges)
            .any(|&(first, last)| first <= at.from_line && at.to_line <= last)
    });
    if on_diff {
        String::new()
    } else {
        " Note: these lines are not all in one hunk of the PR's diff on the old side (deleted \
         lines and the 3 around them), so GitHub would not take it as a line comment: the \
         review cannot go with it until you move it."
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{TestApp, commit, write};

    #[test]
    fn the_agent_drafts_comments_at_lines_of_its_head() {
        let app = TestApp::new();
        let (id, wt) = app.pr_with_worktree(5, "feature");
        write(&wt.join("c.txt"), "one\ntwo\nthree\n");
        commit(&wt, "Add c", "me");
        crate::testkit::git(&wt, &["push", "-q", "origin", "feature"]);
        let head = crate::git::head(&wt).unwrap();
        app.poll().unwrap();
        // Not an agent Ariekei started.
        assert!(
            call(
                &app.state,
                Some("nobody"),
                "list_review_comments",
                &json!({})
            )
            .is_err()
        );
        app.start_agent(id);
        let token = app.state.terminals.token(&id.to_string()).unwrap();
        let call = |name, args| call(&app.state, Some(&token), name, &args);
        app.events.take();

        let answer = call(
            "add_review_comment",
            json!({"path": "c.txt", "start_line": 2, "line": 3, "body": "Why three?"}),
        )
        .unwrap();
        assert!(
            answer.starts_with("Drafted #") && answer.ends_with("c.txt:2–3."),
            "{answer}"
        );
        let drafts = app.state.store.drafts(id).unwrap();
        let d = &drafts[0];
        assert_eq!(
            (
                d.anchor.code.as_str(),
                d.anchor.rev.as_deref(),
                d.author.as_str()
            ),
            ("two\nthree", Some(head.as_str()), "agent")
        );
        assert!(
            app.events
                .take()
                .contains(&crate::events::Sent::DraftsChanged(id))
        );

        // Lines that are not there, or a file that is not, are refused.
        assert!(
            call(
                "add_review_comment",
                json!({"path": "c.txt", "line": 4, "body": "x"})
            )
            .is_err()
        );
        assert!(
            call(
                "add_review_comment",
                json!({"path": "nope.txt", "line": 1, "body": "x"})
            )
            .is_err()
        );

        // Text changes and moves; a move to lines GitHub would not take is said.
        let draft = d.id;
        call(
            "update_review_comment",
            json!({"id": draft, "body": "Why the third?"}),
        )
        .unwrap();
        let moved = call(
            "update_review_comment",
            json!({"id": draft, "path": "b.txt", "line": 1}),
        )
        .unwrap();
        assert!(
            moved.starts_with(&format!("Moved #{draft} to b.txt:1.")),
            "{moved}"
        );
        let d = &app.state.store.drafts(id).unwrap()[0];
        assert_eq!(
            (d.anchor.path.as_str(), d.text.as_str(), d.edited),
            ("b.txt", "Why the third?", false)
        );
        let listed = call("list_review_comments", json!({})).unwrap();
        assert_eq!(
            listed,
            format!("#{draft} by you on b.txt:1:\nWhy the third?")
        );

        call("delete_review_comment", json!({"id": draft})).unwrap();
        assert!(app.state.store.drafts(id).unwrap().is_empty());
        assert!(call("delete_review_comment", json!({"id": draft})).is_err());
    }

    #[test]
    fn the_agent_replies_in_threads_and_they_go_with_the_review() {
        let app = TestApp::new();
        let (id, _) = app.pr_with_worktree(5, "feature");
        let mut data = app.data();
        data["prs"][0]["threads"] = json!([
            {"id": "PRRT_1", "path": "b.txt", "line": 1, "comment_id": 101, "author": "bob",
             "body": "Why mine?", "html": "<p>Why mine?</p>",
             "replies": [{"comment_id": 102, "author": "carol", "html": "<p>Same</p>"}]},
        ]);
        app.set_data(&data);
        app.start_agent(id);
        let token = app.state.terminals.token(&id.to_string()).unwrap();
        let call = |name, args| call(&app.state, Some(&token), name, &args);

        let listed = call("list_review_threads", json!({})).unwrap();
        assert!(
            listed.starts_with("Thread PRRT_1 on b.txt:1\nbob: Why mine?"),
            "{listed}"
        );
        assert!(
            call(
                "reply_to_review_thread",
                json!({"thread": "PRRT_9", "body": "x"})
            )
            .unwrap_err()
            .contains("no review thread PRRT_9")
        );
        let answer = call(
            "reply_to_review_thread",
            json!({"thread": "PRRT_1", "body": "It is the default."}),
        )
        .unwrap();
        assert!(
            answer.ends_with("a reply in bob's thread on b.txt:1."),
            "{answer}"
        );
        let d = &app.state.store.drafts(id).unwrap()[0];
        let head = crate::workitem::summary(&app.item(5)).unwrap().head_sha;
        assert_eq!(
            (
                d.anchor.to_line,
                d.anchor.code.as_str(),
                d.anchor.rev.as_deref()
            ),
            (1, "mine", Some(head.as_str()))
        );
        assert_eq!(
            d.reply_to,
            Some(ThreadRef {
                thread: "PRRT_1".into(),
                author: "bob".into(),
                text: "Why mine?".into()
            })
        );
        // It stays in its thread; its text changes.
        assert!(
            call(
                "update_review_comment",
                json!({"id": d.id, "line": 1, "body": "x"})
            )
            .is_err()
        );
        call(
            "update_review_comment",
            json!({"id": d.id, "body": "It is the default here."}),
        )
        .unwrap();
        assert!(
            call("list_review_comments", json!({}))
                .unwrap()
                .contains("a reply in bob's thread PRRT_1 on b.txt:1:\nIt is the default here.")
        );

        // Submitted: a pending review, the reply in it, then the review's event.
        let reply = |thread: &str| crate::github::ThreadReply {
            thread: thread.into(),
            body: "It is the default here.".into(),
        };
        let submit = |replies: &[crate::github::ThreadReply]| {
            crate::workitem::submit_review(&app.state, id, "APPROVE", "", &[], replies, &head)
        };
        let before = app.writes().len();
        let url = submit(&[reply("PRRT_1")]).unwrap();
        assert!(url.ends_with("/reviews/7/events"), "{url}");
        let writes = app.writes().split_off(before);
        assert_eq!(writes[0]["post"], "repos/owner/proj/pulls/5/reviews");
        assert_eq!(
            (
                writes[0]["body"].get("event"),
                &writes[0]["body"]["commit_id"]
            ),
            (None, &json!(head))
        );
        assert_eq!(writes[1]["graphql"], "addPullRequestReviewThreadReply");
        assert_eq!(
            (&writes[1]["vars"]["review"], &writes[1]["vars"]["thread"]),
            (&json!("PRR_7"), &json!("PRRT_1"))
        );
        assert_eq!(
            (&writes[2]["post"], &writes[2]["body"]),
            (
                &json!("repos/owner/proj/pulls/5/reviews/7/events"),
                &json!({"event": "APPROVE"})
            )
        );

        // A thread GitHub no longer has: the pending review goes again, nothing is posted.
        let before = app.writes().len();
        assert!(submit(&[reply("PRRT_9")]).is_err());
        let writes = app.writes().split_off(before);
        assert_eq!(
            writes.last().unwrap()["delete"],
            "repos/owner/proj/pulls/5/reviews/7"
        );
        assert!(
            writes
                .iter()
                .all(|w| !w["post"].as_str().is_some_and(|p| p.ends_with("/events")))
        );
    }

    fn draft(id: i64, from: u32, to: u32, rev: Option<&str>, author: &str) -> ReviewDraft {
        ReviewDraft {
            id,
            anchor: DraftAnchor {
                path: "A.java".into(),
                from_line: from,
                to_line: to,
                code: "x".into(),
                rev: rev.map(str::to_owned),
                side: "new".into(),
            },
            text: " fix ".into(),
            author: author.into(),
            edited: false,
            reply_to: None,
        }
    }

    #[test]
    fn drafts_go_where_github_takes_them() {
        let ranges = HashMap::from([("A.java".to_owned(), vec![(8, 12)])]);
        let mut reply = draft(9, 40, 40, Some("older"), "agent");
        reply.reply_to = Some(ThreadRef {
            thread: "PRRT_1".into(),
            author: "bob".into(),
            text: "Why?".into(),
        });
        let mut elsewhere = draft(6, 3, 3, Some("head"), "user");
        elsewhere.anchor.path = "B.java".into();
        // On the old side: of the version before the change, in its hunks there.
        let old = |id, from, to, rev| {
            let mut d = draft(id, from, to, Some(rev), "user");
            d.anchor.side = "old".into();
            d
        };
        let ranges = Ranges {
            new: ranges,
            old: HashMap::from([("A.java".to_owned(), vec![(20, 22)])]),
        };
        let plan = classify(
            vec![
                draft(1, 10, 10, Some("head"), "user"),
                draft(2, 9, 11, Some("head"), "agent"),
                draft(3, 10, 10, None, "user"),
                draft(4, 10, 10, Some("older"), "user"),
                draft(5, 11, 14, Some("head"), "user"),
                elsewhere,
                reply,
                old(7, 20, 21, "base"),
                old(8, 10, 10, "base"),
                old(10, 21, 21, "head"),
            ],
            "head",
            "base",
            &ranges,
        );
        let line = |l: u32, s: Option<u32>, side: &str| LineComment {
            path: "A.java".into(),
            line: l,
            start_line: s,
            side: side.into(),
            body: "fix".into(),
        };
        assert_eq!(
            plan.line,
            [
                line(10, None, "RIGHT"),
                line(11, Some(9), "RIGHT"),
                line(21, Some(20), "LEFT")
            ]
        );
        let problems: Vec<&str> = plan.problems.iter().map(String::as_str).collect();
        assert_eq!(problems.len(), 6, "{problems:#?}");
        let about = |id: &str, says: &str| {
            assert!(
                problems
                    .iter()
                    .any(|p| p.starts_with(id) && p.contains(says)),
                "{id}: {says}\n{problems:#?}"
            )
        };
        about("#3 on A.java:10", "is on uncommitted changes, not on head");
        about("#4 on A.java:10", "is on older, not on head");
        about(
            "#5 on A.java:11–14",
            "is not on a changed line or within 3 lines of one",
        );
        about("#6 on B.java:3", "in a file this PR does not change");
        about(
            "#8 on A.java:10 (before the change)",
            "is not on a deleted line or within 3 lines of one",
        );
        about(
            "#10 on A.java:21 (before the change)",
            "as it was at head, but the PR's diff at head starts at base",
        );
        assert_eq!(
            plan.replies,
            [ThreadReply {
                thread: "PRRT_1".into(),
                body: "fix".into()
            }]
        );
        assert_eq!(plan.drafts.len(), 10);
    }

    #[test]
    fn a_review_goes_on_the_commit_its_drafts_were_written_on() {
        let on = |id, rev: Option<&str>| draft(id, 10, 10, rev, "user");
        let old = |id| {
            let mut d = draft(id, 10, 10, Some("base"), "user");
            d.anchor.side = "old".into();
            d
        };
        let mut reply = on(9, Some("elsewhere"));
        reply.reply_to = Some(ThreadRef {
            thread: "PRRT_1".into(),
            author: "bob".into(),
            text: "Why?".into(),
        });
        let commit = |drafts: &[ReviewDraft]| review_commit(drafts, "shown", "github");

        // The one its drafts are on, though the author pushed since (replies go anywhere).
        assert_eq!(
            commit(&[
                on(1, Some("older")),
                on(2, Some("older")),
                old(3),
                reply.clone()
            ]),
            Ok("older".to_owned())
        );
        // Only the version before the change: the head the Review tab shows.
        assert_eq!(commit(&[old(3)]), Ok("shown".to_owned()));
        // No line drafts: the PR's head.
        assert_eq!(commit(&[reply]), Ok("github".to_owned()));
        assert_eq!(commit(&[]), Ok("github".to_owned()));

        // On several commits: those not on the shown one are to be written again there.
        let problems = commit(&[
            on(1, Some("older")),
            on(2, Some("shown")),
            on(3, Some("older")),
        ])
        .unwrap_err();
        assert_eq!(
            problems,
            [
                "The drafts are on different versions of the PR (#1 and #3 on older; #2 on shown), \
              and a review goes on one. Remove #1 and #3 and write them again on shown, the \
              version the Review tab shows (or ask the agent to move them)."
            ]
        );
        // On uncommitted changes.
        let problems = commit(&[on(4, None), on(5, Some("shown"))]).unwrap_err();
        assert!(
            problems.len() == 1
                && problems[0].starts_with("#4 on A.java:10 is on uncommitted changes"),
            "{problems:#?}"
        );
    }

    #[test]
    fn the_agent_learns_that_the_user_submitted_its_drafts_and_submits_when_asked() {
        let app = TestApp::new();
        let (id, wt) = app.pr_with_worktree(5, "feature");
        write(&wt.join("c.txt"), "one\ntwo\n");
        commit(&wt, "Add c", "me");
        crate::testkit::git(&wt, &["push", "-q", "origin", "feature"]);
        app.poll().unwrap();
        app.start_agent(id);
        let token = app.state.terminals.token(&id.to_string()).unwrap();
        let tool = |name, args| {
            call(&app.state, Some(&token), name, &args)
                .map(|a| with_notes(&app.state, Some(&token), a))
        };
        tool(
            "add_review_comment",
            json!({"path": "c.txt", "line": 2, "body": "Why two?"}),
        )
        .unwrap();
        let mine = add(
            &app.state,
            id,
            &app.state.store.drafts(id).unwrap()[0].anchor,
            "Agreed",
        )
        .unwrap();

        // The user submits both: on GitHub, gone here, and noted for the agent.
        let plan = preview(&app.state, id).unwrap();
        assert_eq!(
            (plan.line, plan.problems.len(), plan.drafts.len()),
            (2, 0, 2)
        );
        let done = submit(
            &app.state,
            id,
            "COMMENT",
            "",
            Some(&plan.drafts),
            Some(&plan.commit),
            false,
        )
        .unwrap();
        assert_eq!(done.line, 2);
        assert!(app.state.store.drafts(id).unwrap().is_empty());
        let review = app
            .writes()
            .into_iter()
            .rfind(|w| w["post"] == "repos/owner/proj/pulls/5/reviews")
            .unwrap();
        assert_eq!(review["body"]["comments"].as_array().unwrap().len(), 2);
        // With the agent's next prompt (the hook's answer), once.
        let prompt = crate::hooks::HookEvent {
            hook_event_name: "UserPromptSubmit".into(),
            session_id: "s".into(),
            terminal: Some(token.clone()),
            ..Default::default()
        };
        let told = crate::hooks::decide_for(&app.state, &prompt).unwrap();
        let context = told["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            context.starts_with("Note from Ariekei: The user submitted their review")
                && context.contains("commenting")
                && context.contains("your draft #")
                && context.contains("on c.txt:2")
                && !context.contains(&format!("#{mine}")),
            "{context}"
        );
        assert_eq!(
            crate::hooks::decide_for(&app.state, &prompt),
            None,
            "told once"
        );

        // Or with its next tool call, if that comes first.
        tool(
            "add_review_comment",
            json!({"path": "c.txt", "line": 1, "body": "One?"}),
        )
        .unwrap();
        let ids: Vec<i64> = app
            .state
            .store
            .drafts(id)
            .unwrap()
            .iter()
            .map(|d| d.id)
            .collect();
        submit(&app.state, id, "COMMENT", "", Some(&ids), None, false).unwrap();
        let answer = tool("list_review_comments", json!({})).unwrap();
        assert!(
            answer.starts_with("The review has no drafts.")
                && answer.contains("Note from Ariekei: The user submitted"),
            "{answer}"
        );

        // Asked to, the agent submits them itself; it needs no note then.
        tool(
            "add_review_comment",
            json!({"path": "c.txt", "line": 2, "body": "Two?"}),
        )
        .unwrap();
        let before = app.writes().len();
        let answer = tool(
            "submit_review",
            json!({"event": "COMMENT", "body": "Two questions."}),
        )
        .unwrap();
        assert!(
            answer.starts_with(
                "Submitted the review to GitHub, commenting: 1 line comment, 0 replies in threads"
            ) && !answer.contains("Note from Ariekei"),
            "{answer}"
        );
        let posted = &app.writes()[before];
        assert_eq!(posted["body"]["body"], "Two questions.");
        assert!(app.state.store.drafts(id).unwrap().is_empty());
        assert!(app.state.store.take_agent_notes(id).unwrap().is_empty());
        assert!(tool("submit_review", json!({"event": "MERGE"})).is_err());
    }

    #[test]
    fn the_agent_comments_on_lines_the_pr_deletes() {
        let app = TestApp::new();
        let lines: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        app.push_to("main", &[("long.txt", &lines)], "me");
        let (id, wt) = app.pr_with_worktree(5, "feature");
        write(&wt.join("long.txt"), &lines.replace("line 10\n", ""));
        commit(&wt, "Drop line 10", "me");
        crate::testkit::git(&wt, &["push", "-q", "origin", "feature"]);
        let mut data = app.data();
        data["prs"][0]["threads"] = json!([
            {"id": "PRRT_9", "path": "long.txt", "line": 10, "side": "LEFT", "comment_id": 9,
             "author": "bob", "body": "Why drop it?", "html": "<p>Why drop it?</p>"},
        ]);
        app.set_data(&data);
        app.poll().unwrap();
        app.start_agent(id);
        let token = app.state.terminals.token(&id.to_string()).unwrap();
        let call = |name, args| call(&app.state, Some(&token), name, &args);
        let base = crate::workitem::review_range(&app.state, id).unwrap().1;

        let answer = call(
            "add_review_comment",
            json!({"path": "long.txt", "line": 10, "side": "old", "body": "It was needed."}),
        )
        .unwrap();
        assert!(
            answer.ends_with("long.txt:10 (before the change)."),
            "{answer}"
        );
        let d = &app.state.store.drafts(id).unwrap()[0];
        assert_eq!(
            (
                d.anchor.side.as_str(),
                d.anchor.code.as_str(),
                d.anchor.rev.as_deref()
            ),
            ("old", "line 10", Some(base.as_str()))
        );
        // Far from what the PR deletes: said.
        assert!(
            call(
                "add_review_comment",
                json!({"path": "long.txt", "line": 1, "side": "old", "body": "x"})
            )
            .unwrap()
            .contains("not all in one hunk of the PR's diff on the old side")
        );
        assert!(
            call(
                "add_review_comment",
                json!({"path": "long.txt", "line": 21, "side": "old", "body": "x"})
            )
            .unwrap_err()
            .contains("has 20 lines before the change")
        );
        // A reply in a thread on the old side is at its line there.
        call(
            "reply_to_review_thread",
            json!({"thread": "PRRT_9", "body": "It was."}),
        )
        .unwrap();
        let reply = app.state.store.drafts(id).unwrap().pop().unwrap();
        assert_eq!(
            (
                reply.anchor.side.as_str(),
                reply.anchor.to_line,
                reply.anchor.code.as_str()
            ),
            ("old", 10, "line 10")
        );

        let plan = plan(&app.state, id, None, None).unwrap();
        assert_eq!(
            plan.line
                .iter()
                .map(|c| (c.line, c.side.as_str(), c.body.as_str()))
                .collect::<Vec<_>>(),
            [(10, "LEFT", "It was needed.")]
        );
        // The one far from what the PR deletes stops the review, with what to do.
        assert_eq!(plan.replies.len(), 1);
        assert!(
            plan.problems.len() == 1
                && plan.problems[0]
                    .contains("on long.txt:1 (before the change) is not on a deleted line"),
            "{:#?}",
            plan.problems
        );
    }

    #[test]
    fn drafts_stay_on_their_lines_when_the_author_pushes_and_stop_the_review_after_a_rewrite() {
        let app = TestApp::new();
        let (id, wt) = app.pr_with_worktree(5, "feature");
        let up = &app.upstream;
        let git = crate::testkit::git;
        git(up, &["update-ref", "refs/pull/5/head", "feature"]);
        let written_on = git(&wt, &["rev-parse", "HEAD"]);
        let at = DraftAnchor {
            path: "b.txt".into(),
            from_line: 1,
            to_line: 1,
            code: "mine".into(),
            rev: Some(written_on.clone()),
            side: "new".into(),
        };
        let first = add(&app.state, id, &at, "Why mine?").unwrap();

        // The author pushes before the user submits; the worktree stays where it was.
        app.push_to("feature", &[("c.txt", "bob's\n")], "bob");
        git(up, &["update-ref", "refs/pull/5/head", "feature"]);
        app.poll().unwrap();
        let pushed = crate::workitem::summary(&app.item(5)).unwrap().head_sha;
        assert_ne!(pushed, written_on);
        let preview = preview(&app.state, id).unwrap();
        assert_eq!(
            (
                preview.line,
                preview.problems.len(),
                preview.commit.as_str(),
                preview.pr_head.as_str()
            ),
            (1, 0, written_on.as_str(), pushed.as_str()),
            "on the commit the draft was written on, not folded"
        );
        submit(
            &app.state,
            id,
            "REQUEST_CHANGES",
            "",
            Some(&preview.drafts),
            Some(&preview.commit),
            false,
        )
        .unwrap();
        let review = app
            .writes()
            .into_iter()
            .rfind(|w| w["post"] == "repos/owner/proj/pulls/5/reviews")
            .unwrap();
        assert_eq!(review["body"]["commit_id"], written_on.as_str());
        assert_eq!(review["body"]["body"], "");
        assert_eq!(review["body"]["comments"][0]["path"], "b.txt");
        assert!(
            app.state
                .store
                .drafts(id)
                .unwrap()
                .iter()
                .all(|d| d.id != first)
        );

        // The author rewrites the PR's history: the draft's commit is no longer part of it.
        add(&app.state, id, &at, "Still mine?").unwrap();
        git(up, &["branch", "-f", "feature", "main"]);
        app.push_to("feature", &[("b.txt", "rewritten\n")], "bob");
        git(up, &["update-ref", "refs/pull/5/head", "feature"]);
        app.poll().unwrap();
        let before = app.writes().len();
        let stopped = submit(&app.state, id, "COMMENT", "", None, None, false).unwrap_err();
        assert!(
            stopped.starts_with("Not submitted to GitHub:\n- ")
                && stopped.contains("is no longer part of the PR on GitHub")
                && stopped.contains("write them again"),
            "{stopped}"
        );
        assert_eq!(app.writes().len(), before, "nothing went to GitHub");
        assert_eq!(
            app.state.store.drafts(id).unwrap().len(),
            1,
            "the draft stays"
        );
    }

    #[test]
    fn drafts_on_commits_not_pushed_yet_stop_the_review() {
        let app = TestApp::new();
        let (id, wt) = app.pr_with_worktree(5, "feature");
        crate::testkit::git(
            &app.upstream,
            &["update-ref", "refs/pull/5/head", "feature"],
        );
        write(&wt.join("b.txt"), "mine, again\n");
        commit(&wt, "Not pushed", "me");
        let at = DraftAnchor {
            path: "b.txt".into(),
            from_line: 1,
            to_line: 1,
            code: "mine, again".into(),
            rev: Some(crate::testkit::git(&wt, &["rev-parse", "HEAD"])),
            side: "new".into(),
        };
        add(&app.state, id, &at, "Again?").unwrap();
        let plan = plan(&app.state, id, None, None).unwrap();
        assert!(
            plan.line.is_empty()
                && plan.problems.len() == 1
                && plan.problems[0].contains("has commits GitHub does not have yet")
                && plan.problems[0].contains("Push those commits first"),
            "{:#?}",
            plan.problems
        );
    }

    #[test]
    fn a_draft_github_would_not_take_as_a_line_comment_is_said() {
        let app = TestApp::new();
        let lines: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        app.push_to("main", &[("long.txt", &lines)], "me");
        let (id, wt) = app.pr_with_worktree(5, "feature");
        write(
            &wt.join("long.txt"),
            &lines.replace("line 20\n", "line twenty\n"),
        );
        commit(&wt, "Change its end", "me");
        crate::testkit::git(&wt, &["push", "-q", "origin", "feature"]);
        app.poll().unwrap();
        app.start_agent(id);
        let token = app.state.terminals.token(&id.to_string()).unwrap();
        let add = |line: u32| {
            call(
                &app.state,
                Some(&token),
                "add_review_comment",
                &json!({"path": "long.txt", "line": line, "body": "x"}),
            )
            .unwrap()
        };
        // GitHub's hunk: the changed line and the 3 before it.
        assert!(!add(17).contains("Note"));
        assert!(add(2).contains("not all in one hunk of the PR's diff"));

        // On a commit GitHub does not have.
        write(&wt.join("long.txt"), "local\n");
        commit(&wt, "Local only", "me");
        let said = add(1);
        assert!(
            said.contains("is not part of the PR on GitHub")
                && said.contains("are on another version of the PR"),
            "{said}"
        );
    }
}
