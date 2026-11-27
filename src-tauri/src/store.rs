// Copyright contributors to Ariekei.
// SPDX-License-Identifier: Apache-2.0

//! Persistent app state in SQLite: connected repos and their work items.
//!
//! Migrations are ordered SQL scripts; `PRAGMA user_version` records how many ran.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE repos (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    owner TEXT NOT NULL,
    name TEXT NOT NULL,
    -- The git remote that points at owner/name (PR bases live there).
    base_remote TEXT NOT NULL,
    viewer TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE work_items (
    id INTEGER PRIMARY KEY,
    repo_id INTEGER NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
    number INTEGER NOT NULL,
    -- Latest GitHub state as JSON (github::PrSummary); refreshed by the poller.
    snapshot TEXT NOT NULL,
    open INTEGER NOT NULL DEFAULT 1,
    worktree_path TEXT,
    branch TEXT,
    session_id TEXT,
    session_started INTEGER NOT NULL DEFAULT 0,
    transcript_path TEXT,
    reviewed_sha TEXT,
    -- Newest GitHub activity (RFC 3339) the user has seen in Ariekei.
    last_seen TEXT,
    -- View state as JSON, owned by the UI.
    ui_state TEXT,
    UNIQUE (repo_id, number)
);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#,
    r#"
-- Why the item is in the Inbox: 'assignee' (assigned to the viewer), 'author' (the viewer's
-- PR), 'requested' (review requested from the viewer), 'reviewed' (the viewer reviewed it) or
-- 'other'. Recomputed on every poll.
ALTER TABLE work_items ADD COLUMN role TEXT NOT NULL DEFAULT 'author';
-- The user opened it, so it stays listed (and polled) even when no query finds it.
ALTER TABLE work_items ADD COLUMN tracked INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- 'pr' or 'issue'. An issue item becomes a PR item (new number) when its branch is pushed.
ALTER TABLE work_items ADD COLUMN kind TEXT NOT NULL DEFAULT 'pr';
-- For a PR item that started as an issue: the issue's number.
ALTER TABLE work_items ADD COLUMN issue_number INTEGER;
-- Ariekei created the worktree (cleanup may delete it); adopted ones are only detached.
ALTER TABLE work_items ADD COLUMN worktree_created INTEGER NOT NULL DEFAULT 0;
-- Cleaned up or marked done: not shown in the Inbox until the user opens it again.
ALTER TABLE work_items ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
-- Why automatic cleanup could not run (JSON array of messages), if it could not.
ALTER TABLE work_items ADD COLUMN cleanup_blockers TEXT;
"#,
    r#"
-- Per-file review marks: the content (git object id, or 'deleted') the user marked reviewed.
-- A file whose content changed since then is no longer reviewed.
CREATE TABLE reviewed_files (
    item_id INTEGER NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    blob TEXT NOT NULL,
    PRIMARY KEY (item_id, path)
);
-- The latest agent review guide of an item, for the base/head it was made for.
CREATE TABLE review_guides (
    item_id INTEGER PRIMARY KEY REFERENCES work_items(id) ON DELETE CASCADE,
    base TEXT NOT NULL,
    head TEXT NOT NULL,
    guide TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
"#,
    r#"
-- The PR's commits GitHub attributes to the viewer (author or committer), for the PR head
-- they were fetched at: the user's own commits need no review from them.
CREATE TABLE own_commits (
    item_id INTEGER PRIMARY KEY REFERENCES work_items(id) ON DELETE CASCADE,
    head TEXT NOT NULL,
    commits TEXT NOT NULL
);
"#,
    r#"
-- Tasks: work started in Ariekei with no PR or issue yet (kind 'task'). A task's number is
-- negative (-1, -2, ... per repo) so it never collides with a GitHub number; its snapshot is
-- {title, notes, createdAt}. The PRs and issues its agent opens link to it here.
ALTER TABLE work_items ADD COLUMN task_id INTEGER REFERENCES work_items(id) ON DELETE SET NULL;
"#,
    r#"
-- The user starred it: it heads the Inbox (and stays tracked).
ALTER TABLE work_items ADD COLUMN starred INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- The agent review guide is gone.
DROP TABLE review_guides;
"#,
    r#"
-- So are the reviewed marks: per file, per item (the reviewed commit), and the viewer's own
-- commits that told "changes to review" apart.
DROP TABLE reviewed_files;
DROP TABLE own_commits;
ALTER TABLE work_items DROP COLUMN reviewed_sha;
"#,
    r#"
-- Ariekei created the item's branch too, not only its worktree: cleanup may delete it. A
-- local branch it only reused (e.g. the user's main) is kept. Older rows keep the old rule.
ALTER TABLE work_items ADD COLUMN branch_created INTEGER NOT NULL DEFAULT 1;
"#,
    r#"
-- Transcripts of the item's earlier conversations (JSON array of paths), e.g. before a
-- `/clear` in its terminal; cleanup deletes them with the current one.
ALTER TABLE work_items ADD COLUMN past_transcripts TEXT;
"#,
    r#"
-- The item's conversation as GitHub last gave it (JSON): shown at once when the item opens,
-- while the current one loads.
ALTER TABLE work_items ADD COLUMN conversation TEXT;
"#,
    r#"
-- The user kept the finished item (it finished while they had it open): no automatic cleanup,
-- Done cleans it up.
ALTER TABLE work_items ADD COLUMN kept INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- A task's PRs and issues are items like any other now: no longer linked to it (`task_id` is
-- unused, cleared at startup by `workitem::unlink_from_tasks`). Instead the one its agent
-- opened keeps how it came about (markdown: the task and its conversation up to then), for
-- the agent that later works on it.
ALTER TABLE work_items ADD COLUMN origin TEXT;
"#,
    r#"
-- GitHub's head of the PR when the user made another branch the item's (it is pushed to the
-- PR later, e.g. a rewrite): the Update bar waits until GitHub has a different one.
ALTER TABLE work_items ADD COLUMN followed_head TEXT;
"#,
    r#"
-- Draft line comments of a review, the user's and those the item's agent made (see `mcp`),
-- until the review is submitted to GitHub.
CREATE TABLE review_drafts (
    id INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    from_line INTEGER NOT NULL,
    to_line INTEGER NOT NULL,
    -- The lines commented on, as they were then.
    code TEXT NOT NULL,
    text TEXT NOT NULL,
    -- The commit whose version of the file the lines are of; NULL for uncommitted changes.
    rev TEXT,
    -- "user" or "agent".
    author TEXT NOT NULL,
    -- The user changed the agent's draft.
    edited INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX review_drafts_item ON review_drafts(item_id);
"#,
    r#"
-- Worktrees an item's agent made itself (`agent_worktrees`): cleaned up with the item.
CREATE TABLE agent_worktrees (
    id INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    path TEXT NOT NULL UNIQUE,
    -- NULL for a detached HEAD.
    branch TEXT,
    -- The agent made the branch too: it goes with the worktree.
    branch_created INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX agent_worktrees_item ON agent_worktrees(item_id);
"#,
    r#"
-- A draft that answers in an existing review thread: the thread's GraphQL id, and who started
-- it with what (shown with the draft; the thread is GitHub's).
ALTER TABLE review_drafts ADD COLUMN reply_to TEXT;
ALTER TABLE review_drafts ADD COLUMN reply_to_author TEXT;
ALTER TABLE review_drafts ADD COLUMN reply_to_text TEXT;
"#,
    r#"
-- A private mirror: another GitHub repository in the same clone (e.g. a private copy used for
-- security fixes), shown in its primary's Inbox; its work never goes to the primary. A clone
-- has one primary row and any number of mirrors, so `path` is unique among primaries only.
-- (Rebuilt: SQLite cannot drop the old UNIQUE. Migrations run with foreign keys off.)
CREATE TABLE repos_new (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    owner TEXT NOT NULL,
    name TEXT NOT NULL,
    -- The git remote that points at owner/name (PR bases live there).
    base_remote TEXT NOT NULL,
    viewer TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    mirror_of INTEGER REFERENCES repos(id) ON DELETE CASCADE
);
INSERT INTO repos_new (id, path, owner, name, base_remote, viewer, created_at)
    SELECT id, path, owner, name, base_remote, viewer, created_at FROM repos;
DROP TABLE repos;
ALTER TABLE repos_new RENAME TO repos;
CREATE UNIQUE INDEX repos_path ON repos(path) WHERE mirror_of IS NULL;
CREATE UNIQUE INDEX repos_mirror ON repos(mirror_of, owner, name) WHERE mirror_of IS NOT NULL;
"#,
    r#"
-- The agent's map of how the item's change affects the rest of the code (`impact`): what it
-- changes for the project as a whole, and the code it reaches or that resembles it.
CREATE TABLE impact_maps (
    item_id INTEGER PRIMARY KEY REFERENCES work_items(id) ON DELETE CASCADE,
    -- The commit mapped (the worktree's HEAD at the map's last change), and the base the
    -- change was taken from.
    rev TEXT NOT NULL,
    base TEXT NOT NULL,
    -- Markdown.
    overview TEXT NOT NULL DEFAULT ''
);
CREATE TABLE impact_entries (
    id INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL REFERENCES work_items(id) ON DELETE CASCADE,
    -- 'affected', 'similar' or 'path'.
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    -- Markdown.
    body TEXT NOT NULL DEFAULT '',
    -- Worth the user's attention: behaviour may break, or the change may miss a place.
    attention INTEGER NOT NULL DEFAULT 0,
    -- JSON: the changed lines it follows from (`ImpactLocation`), or NULL.
    changed TEXT,
    -- JSON: its places (`ImpactLocation`s), in order.
    locations TEXT NOT NULL,
    -- The commit whose lines the places are.
    rev TEXT NOT NULL
);
CREATE INDEX impact_entries_item ON impact_entries(item_id);
"#,
    r#"
-- What the item's agent is to be told with its next prompt or tool call (JSON array of
-- texts), e.g. that the user submitted its drafts to GitHub.
ALTER TABLE work_items ADD COLUMN agent_notes TEXT;
"#,
    r#"
-- The side of the diff a draft's lines are on: 'new' (the PR's version) or 'old' (the file
-- before the change, at the PR's base: lines it deletes, or the ones around them).
ALTER TABLE review_drafts ADD COLUMN side TEXT NOT NULL DEFAULT 'new';
"#,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: i64,
    pub path: PathBuf,
    pub owner: String,
    pub name: String,
    pub base_remote: String,
    pub viewer: String,
    /// A private mirror: the repo (same clone) whose Inbox shows it. Its work stays on it.
    pub mirror_of: Option<i64>,
}

impl Repo {
    /// `owner/name`.
    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// What a mirror's items put in front of their branch and folder names, so they never
    /// meet the primary's (the numbers of both start at 1): its name. None for a primary.
    pub fn namespace(&self) -> Option<&str> {
        self.mirror_of.map(|_| self.name.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItem {
    pub id: i64,
    pub repo_id: i64,
    pub number: i64,
    pub snapshot: serde_json::Value,
    pub open: bool,
    pub worktree_path: Option<PathBuf>,
    pub branch: Option<String>,
    pub session_id: Option<String>,
    pub session_started: bool,
    pub transcript_path: Option<PathBuf>,
    pub last_seen: Option<String>,
    pub ui_state: Option<serde_json::Value>,
    pub role: String,
    pub tracked: bool,
    pub kind: String,
    pub issue_number: Option<i64>,
    pub worktree_created: bool,
    /// Ariekei created its branch too (cleanup may delete it).
    pub branch_created: bool,
    pub hidden: bool,
    pub cleanup_blockers: Option<Vec<String>>,
    /// For a PR or issue a task's agent opened: how it came about (`context::render_origin`).
    pub origin: Option<String>,
    pub starred: bool,
    /// Transcripts of the item's earlier conversations (see `switch_session`).
    pub past_transcripts: Vec<PathBuf>,
    /// Finished, and the user chose to keep it until Done: no automatic cleanup.
    pub kept: bool,
    /// GitHub's head of the PR when its worktree's branch became the item's
    /// (`workitem::follow_branch`).
    pub followed_head: Option<String>,
}

impl WorkItem {
    pub fn is_task(&self) -> bool {
        self.kind == "task"
    }

    pub fn title(&self) -> &str {
        self.snapshot["title"].as_str().unwrap_or_default()
    }

    /// How the item is named to the user: `T1 title` for a task, `#12 title` otherwise.
    pub fn label(&self) -> String {
        format!("{} {}", self.short_name(), self.title())
    }

    /// `T1` for a task, `#12` otherwise.
    pub fn short_name(&self) -> String {
        if self.is_task() {
            format!("T{}", -self.number)
        } else {
            format!("#{}", self.number)
        }
    }

    /// The item in file and ref names: `task1`, `issue5`, `pr12`.
    pub fn slug(&self) -> String {
        if self.is_task() {
            format!("task{}", -self.number)
        } else {
            format!("{}{}", self.kind, self.number)
        }
    }
}

/// Where a review draft is: lines of a file in one version of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAnchor {
    pub path: String,
    pub from_line: u32,
    pub to_line: u32,
    /// The lines, as they are in that version.
    pub code: String,
    /// The commit of that version; `None` for uncommitted changes.
    pub rev: Option<String>,
    /// "new": the version after the change; "old": the one before it (`rev` is then the base
    /// the change was taken from), where the lines it deletes are.
    #[serde(default = "new_side")]
    pub side: String,
}

fn new_side() -> String {
    "new".into()
}

impl DraftAnchor {
    /// On the version before the change.
    pub fn old(&self) -> bool {
        self.side == "old"
    }
}

/// A draft line comment of a review, the user's or the agent's ("user", "agent").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDraft {
    pub id: i64,
    #[serde(flatten)]
    pub anchor: DraftAnchor,
    pub text: String,
    pub author: String,
    /// The user changed the agent's draft.
    pub edited: bool,
    /// The thread it answers in; its anchor is the thread's lines.
    pub reply_to: Option<ThreadRef>,
}

/// An existing review thread on GitHub: its GraphQL id, and who started it with what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRef {
    pub thread: String,
    pub author: String,
    pub text: String,
}

/// Lines of a file at an impact map's commit (`impact`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactLocation {
    pub path: String,
    pub from_line: u32,
    pub to_line: u32,
    /// The lines (the first ones of a long range).
    pub code: String,
    /// What they are, in the agent's words.
    #[serde(default)]
    pub note: String,
    /// The change touches these lines.
    #[serde(default)]
    pub in_diff: bool,
}

/// One entry of an impact map: code the change reaches ("affected"), code elsewhere that does
/// the same ("similar"), or the way from an entry point to the changed code ("path").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactEntry {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub attention: bool,
    /// The changed lines it follows from.
    pub changed: Option<ImpactLocation>,
    pub locations: Vec<ImpactLocation>,
    pub rev: String,
}

/// The agent's map of how an item's change affects the rest of the code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactMap {
    /// The commit mapped, and the base the change was taken from.
    pub rev: String,
    pub base: String,
    pub overview: String,
    pub entries: Vec<ImpactEntry>,
}

/// A worktree an item's agent made itself (`agent_worktrees`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentWorktree {
    pub id: i64,
    pub item_id: i64,
    pub path: PathBuf,
    /// `None` for a detached HEAD.
    pub branch: Option<String>,
    /// The agent made the branch too: it goes with the worktree.
    pub branch_created: bool,
}

/// One PR as found by a poll.
#[derive(Debug, Clone)]
pub struct PolledPr {
    pub number: i64,
    /// "pr" or "issue" (tasks are never polled).
    pub kind: &'static str,
    pub role: &'static str,
    pub open: bool,
    pub snapshot: serde_json::Value,
}

/// What the previous poll knew about an item: whether it found it (open), why it is in the
/// Inbox, and its state on GitHub.
#[derive(Debug, Clone)]
struct Seen {
    open: bool,
    role: String,
    state: String,
}

/// Whether what a poll found brings a hidden item (cleaned up, or marked done) back into the
/// Inbox: it was reopened, or it has a reason for the user to look at it again that it did
/// not have when the previous poll found it (their review is requested, it is assigned to
/// them). A reason it already had does not, or Done on an open PR would undo itself on the
/// next poll.
fn brings_back(seen: &Seen, found: &PolledPr) -> bool {
    let reopened = seen.state != "OPEN";
    let new_reason =
        matches!(found.role, "requested" | "assignee") && !(seen.open && seen.role == found.role);
    found.open && (reopened || new_reason)
}

pub struct Store {
    conn: Mutex<Connection>,
}

/// An item's `last_seen` when the user (or a poll) saw it with no activity yet: it sorts before
/// every time, so all activity after counts as new. `""` is never seen (e.g. added from Browse).
pub const NOTHING_SEEN: &str = "0";

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn to_json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

const ITEM_COLUMNS: &str = "id, repo_id, number, snapshot, open, worktree_path, branch, session_id, \
     session_started, transcript_path, last_seen, ui_state, role, tracked, kind, \
     issue_number, worktree_created, hidden, cleanup_blockers, origin, starred, branch_created, \
     past_transcripts, kept, followed_head";

fn item_from_row(r: &rusqlite::Row) -> rusqlite::Result<WorkItem> {
    let json = |s: Option<String>| s.and_then(|s| serde_json::from_str(&s).ok());
    Ok(WorkItem {
        id: r.get(0)?,
        repo_id: r.get(1)?,
        number: r.get(2)?,
        snapshot: json(r.get(3)?).unwrap_or_default(),
        open: r.get(4)?,
        worktree_path: r.get::<_, Option<String>>(5)?.map(PathBuf::from),
        branch: r.get(6)?,
        session_id: r.get(7)?,
        session_started: r.get(8)?,
        transcript_path: r.get::<_, Option<String>>(9)?.map(PathBuf::from),
        last_seen: r.get(10)?,
        ui_state: json(r.get(11)?),
        role: r.get(12)?,
        tracked: r.get(13)?,
        kind: r.get(14)?,
        issue_number: r.get(15)?,
        worktree_created: r.get(16)?,
        hidden: r.get(17)?,
        cleanup_blockers: r
            .get::<_, Option<String>>(18)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        origin: r.get(19)?,
        starred: r.get(20)?,
        branch_created: r.get(21)?,
        past_transcripts: r
            .get::<_, Option<String>>(22)?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
        kept: r.get(23)?,
        followed_head: r.get(24)?,
    })
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::init(Connection::open(path).map_err(err)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(mut conn: Connection) -> Result<Self, String> {
        // Foreign keys go on after the migrations: a table rebuilt by one (create, copy, drop,
        // rename) would otherwise take the rows that reference it along when it is dropped.
        // The check after them finds any reference a migration broke.
        conn.pragma_update(None, "foreign_keys", false)
            .map_err(err)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(err)?;
        let done: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(err)?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(done as usize) {
            let tx = conn.transaction().map_err(err)?;
            tx.execute_batch(sql).map_err(err)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)
                .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        let broken: Option<String> = conn
            .query_row("PRAGMA foreign_key_check", [], |r| r.get(0))
            .optional()
            .map_err(err)?;
        if let Some(table) = broken {
            return Err(format!("the database has broken references in {table}"));
        }
        conn.pragma_update(None, "foreign_keys", true)
            .map_err(err)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    // --- repos and settings ---

    pub fn add_repo(
        &self,
        path: &Path,
        owner: &str,
        name: &str,
        base_remote: &str,
        viewer: &str,
    ) -> Result<Repo, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO repos (path, owner, name, base_remote, viewer) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (path) WHERE mirror_of IS NULL
             DO UPDATE SET owner = ?2, name = ?3, base_remote = ?4, viewer = ?5",
            params![path_str(path), owner, name, base_remote, viewer],
        )
        .map_err(err)?;
        let id = conn
            .query_row(
                "SELECT id FROM repos WHERE path = ?1 AND mirror_of IS NULL",
                [path_str(path)],
                |r| r.get(0),
            )
            .map_err(err)?;
        Ok(Repo {
            id,
            path: path.to_owned(),
            owner: owner.into(),
            name: name.into(),
            base_remote: base_remote.into(),
            viewer: viewer.into(),
            mirror_of: None,
        })
    }

    /// Adds `owner/name` as a private mirror of `primary`, in its clone (again: updates the
    /// remote and viewer).
    pub fn add_mirror(
        &self,
        primary: &Repo,
        owner: &str,
        name: &str,
        base_remote: &str,
        viewer: &str,
    ) -> Result<Repo, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO repos (path, owner, name, base_remote, viewer, mirror_of)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (mirror_of, owner, name) WHERE mirror_of IS NOT NULL
             DO UPDATE SET base_remote = ?4, viewer = ?5",
            params![
                path_str(&primary.path),
                owner,
                name,
                base_remote,
                viewer,
                primary.id
            ],
        )
        .map_err(err)?;
        let id = conn
            .query_row(
                "SELECT id FROM repos WHERE mirror_of = ?1 AND owner = ?2 AND name = ?3",
                params![primary.id, owner, name],
                |r| r.get(0),
            )
            .map_err(err)?;
        Ok(Repo {
            id,
            path: primary.path.clone(),
            owner: owner.into(),
            name: name.into(),
            base_remote: base_remote.into(),
            viewer: viewer.into(),
            mirror_of: Some(primary.id),
        })
    }

    /// The private mirrors of repo `id`, by name.
    pub fn mirrors(&self, id: i64) -> Result<Vec<Repo>, String> {
        self.repo_ids(
            "SELECT id FROM repos WHERE mirror_of = ?1 ORDER BY owner, name",
            id,
        )
    }

    /// Every repo in the clone of repo `id` (its primary and the mirrors), primary first.
    pub fn clone_repos(&self, id: i64) -> Result<Vec<Repo>, String> {
        self.repo_ids(
            "SELECT r.id FROM repos r, repos me
             WHERE me.id = ?1 AND r.path = me.path
             ORDER BY r.mirror_of IS NOT NULL, r.owner, r.name",
            id,
        )
    }

    fn repo_ids(&self, sql: &str, id: i64) -> Result<Vec<Repo>, String> {
        let ids: Vec<i64> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn.prepare(sql).map_err(err)?;
            stmt.query_map([id], |r| r.get(0))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?
        };
        ids.into_iter()
            .filter_map(|id| self.repo(id).transpose())
            .collect()
    }

    pub fn repo(&self, id: i64) -> Result<Option<Repo>, String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, path, owner, name, base_remote, viewer, mirror_of FROM repos WHERE id = ?1",
            [id],
            |r| {
                Ok(Repo {
                    id: r.get(0)?,
                    path: PathBuf::from(r.get::<_, String>(1)?),
                    owner: r.get(2)?,
                    name: r.get(3)?,
                    base_remote: r.get(4)?,
                    viewer: r.get(5)?,
                    mirror_of: r.get(6)?,
                })
            },
        )
        .optional()
        .map_err(err)
    }

    /// The repo's owner and name on GitHub (they change when it is renamed or transferred).
    pub fn set_slug(&self, id: i64, owner: &str, name: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE repos SET owner = ?2, name = ?3 WHERE id = ?1",
            params![id, owner, name],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// The GitHub login the repo is polled for (who gh is logged in as).
    pub fn set_viewer(&self, id: i64, viewer: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE repos SET viewer = ?2 WHERE id = ?1",
            params![id, viewer],
        )
        .map(|_| ())
        .map_err(err)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(err)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
            [key, value],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// All connected repos, by name.
    pub fn repos(&self) -> Result<Vec<Repo>, String> {
        let ids: Vec<i64> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn
                .prepare("SELECT id FROM repos ORDER BY owner, name, path")
                .map_err(err)?;
            stmt.query_map([], |r| r.get(0))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?
        };
        ids.into_iter()
            .filter_map(|id| self.repo(id).transpose())
            .collect()
    }

    // --- work items ---

    /// Records what a poll found. Items it did not find are kept (with `open = false`)
    /// until cleanup, so no local state is lost. A hidden item comes back if what was found
    /// brings it back (`brings_back`).
    #[cfg(test)]
    pub fn sync_prs(&self, repo_id: i64, prs: &[PolledPr]) -> Result<(), String> {
        self.sync_found(repo_id, prs, &[])
    }

    /// `sync_prs`, where the searches for items of the kinds in `cut_short` ("pr", "issue")
    /// did not read all results: items of those kinds that were not found may be among the
    /// rest, so they keep what they had.
    pub fn sync_found(
        &self,
        repo_id: i64,
        prs: &[PolledPr],
        cut_short: &[&str],
    ) -> Result<(), String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(err)?;
        let hidden: Vec<(i64, Seen)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT number, open, role, json_extract(snapshot, '$.state') FROM work_items
                     WHERE repo_id = ?1 AND hidden = 1",
                )
                .map_err(err)?;
            stmt.query_map([repo_id], |r| {
                Ok((
                    r.get(0)?,
                    Seen {
                        open: r.get(1)?,
                        role: r.get(2)?,
                        state: r
                            .get::<_, Option<String>>(3)?
                            .unwrap_or_else(|| "OPEN".into()),
                    },
                ))
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?
        };
        for kind in ["pr", "issue"].iter().filter(|k| !cut_short.contains(k)) {
            tx.execute(
                "UPDATE work_items SET open = 0 WHERE repo_id = ?1 AND kind = ?2",
                params![repo_id, kind],
            )
            .map_err(err)?;
        }
        for pr in prs {
            tx.execute(
                "INSERT INTO work_items (repo_id, number, snapshot, open, role, kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (repo_id, number) DO UPDATE SET snapshot = ?3, open = ?4, role = ?5, kind = ?6",
                params![repo_id, pr.number, pr.snapshot.to_string(), pr.open, pr.role, pr.kind],
            )
            .map_err(err)?;
            if hidden
                .iter()
                .any(|(number, seen)| *number == pr.number && brings_back(seen, pr))
            {
                tx.execute(
                    "UPDATE work_items SET hidden = 0 WHERE repo_id = ?1 AND number = ?2",
                    params![repo_id, pr.number],
                )
                .map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    }

    /// Adds a PR or issue the user picked (e.g. from search) or a task's agent opened, or marks
    /// an existing one as tracked.
    pub fn track(&self, repo_id: i64, pr: &PolledPr) -> Result<i64, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO work_items (repo_id, number, snapshot, open, role, tracked, last_seen, kind)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, '', ?6)
             ON CONFLICT (repo_id, number) DO UPDATE SET snapshot = ?3, open = ?4, tracked = 1, hidden = 0",
            params![
                repo_id,
                pr.number,
                pr.snapshot.to_string(),
                pr.open,
                pr.role,
                pr.kind
            ],
        )
        .map_err(err)?;
        conn.query_row(
            "SELECT id FROM work_items WHERE repo_id = ?1 AND number = ?2",
            params![repo_id, pr.number],
            |r| r.get(0),
        )
        .map_err(err)
    }

    pub fn set_tracked(&self, id: i64) -> Result<(), String> {
        self.update(id, "tracked = ?2", true)
    }

    /// Stars or unstars an item. A starred item is tracked, so it stays listed when no query
    /// finds it any more.
    pub fn set_starred(&self, id: i64, starred: bool) -> Result<(), String> {
        if starred {
            self.update(id, "starred = 1, tracked = ?2", true)
        } else {
            self.update(id, "starred = ?2", false)
        }
    }

    /// Takes an item the user added out of the Inbox: it is no longer polled by number, and
    /// comes back only when a query finds it (e.g. a new review request).
    pub fn untrack(&self, id: i64) -> Result<(), String> {
        self.update(id, "tracked = ?2, starred = 0, open = 0", false)
    }

    /// Numbers of the tracked items of `kind` ("pr" or "issue") that are still listed:
    /// cleaned-up ones are finished, and polling them would cost more with every item.
    pub fn tracked_numbers(&self, repo_id: i64, kind: &str) -> Result<Vec<i64>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT number FROM work_items WHERE repo_id = ?1 AND tracked = 1 AND kind = ?2 AND hidden = 0",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![repo_id, kind], |r| r.get(0))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn items(&self, repo_id: i64) -> Result<Vec<WorkItem>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {ITEM_COLUMNS} FROM work_items WHERE repo_id = ?1 ORDER BY number DESC"
            ))
            .map_err(err)?;
        let rows = stmt.query_map([repo_id], item_from_row).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn item(&self, id: i64) -> Result<WorkItem, String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT {ITEM_COLUMNS} FROM work_items WHERE id = ?1"),
            [id],
            item_from_row,
        )
        .map_err(err)
    }

    fn update(&self, id: i64, set: &str, value: impl rusqlite::ToSql) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            &format!("UPDATE work_items SET {set} WHERE id = ?1"),
            params![id, value],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// `created`: Ariekei made the worktree (cleanup may delete it) rather than adopting it.
    /// Clears `followed_head`: it was for the branch before.
    pub fn set_worktree(
        &self,
        id: i64,
        path: Option<&Path>,
        branch: Option<&str>,
        created: bool,
        branch_created: bool,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET worktree_path = ?2, branch = ?3, worktree_created = ?4, branch_created = ?5,
             followed_head = NULL WHERE id = ?1",
            params![id, path.map(path_str), branch, created, branch_created],
        )
        .map(|_| ())
        .map_err(err)
    }

    pub fn set_followed_head(&self, id: i64, head: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET followed_head = ?2 WHERE id = ?1",
            params![id, head],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// The issue item `id` now is PR `number` (opened for its branch).
    pub fn convert_to_pr(
        &self,
        id: i64,
        number: i64,
        snapshot: &serde_json::Value,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET issue_number = number, number = ?2, kind = 'pr', role = 'author',
             snapshot = ?3, tracked = 1, open = 1 WHERE id = ?1",
            params![id, number, snapshot.to_string()],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// A new task (see the migration for how tasks are stored); returns its id. `head` is
    /// the existing branch it works on, if any (`worktree::BranchRef`). Its number is the next
    /// one not `taken` (by what an earlier task of that number left behind, see
    /// `worktree::task_number_taken`).
    pub fn create_task(
        &self,
        repo_id: i64,
        title: &str,
        notes: &str,
        head: Option<&serde_json::Value>,
        taken: impl Fn(i64) -> bool,
    ) -> Result<i64, String> {
        let conn = self.conn.lock().unwrap();
        // Numbered across the clone: a mirror's tasks are listed with its primary's.
        let mut number: i64 = conn
            .query_row(
                "SELECT COALESCE(MIN(w.number), 0) - 1 FROM work_items w JOIN repos r ON r.id = w.repo_id
                 WHERE r.path = (SELECT path FROM repos WHERE id = ?1) AND w.number < 0",
                [repo_id],
                |r| r.get(0),
            )
            .map_err(err)?;
        while taken(-number) {
            number -= 1;
        }
        conn.execute(
            "INSERT INTO work_items (repo_id, number, snapshot, open, role, kind, last_seen)
             VALUES (?1, ?2, json_patch(json_object('title', ?3, 'notes', ?4,
                                         'createdAt', strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
                                        json_object('head', json(?5))),
                     1, 'author', 'task', '')",
            params![repo_id, number, title, notes, head.map(|h| h.to_string())],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    }

    /// Task `id` belongs to repo `repo_id` (in the same clone) from now on. Its number stays:
    /// task numbers are shared across a clone.
    pub fn move_task(&self, id: i64, repo_id: i64) -> Result<(), String> {
        self.update(id, "repo_id = ?2", repo_id)
    }

    /// Keeps how PR or issue `id` came about, unless it knows already.
    pub fn set_origin(&self, id: i64, origin: &str) -> Result<(), String> {
        self.update(id, "origin = COALESCE(origin, ?2)", origin)
    }

    /// Items still linked to a task (the old way), with their task's id.
    pub fn linked_to_tasks(&self) -> Result<Vec<(i64, i64)>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT id, task_id FROM work_items WHERE task_id IS NOT NULL")
            .map_err(err)?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    pub fn unlink_from_task(&self, id: i64) -> Result<(), String> {
        self.update(id, "task_id = ?2", None::<i64>)
    }

    /// Links item `id` to a task the old way (`linked_to_tasks`).
    #[cfg(test)]
    pub fn link_to_task(&self, id: i64, task_id: i64) -> Result<(), String> {
        self.update(id, "task_id = ?2", task_id)
    }

    /// Forgets a connected repo with all its work items (and what hangs on them).
    pub fn delete_repo(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM repos WHERE id = ?1", [id])
            .map(|_| ())
            .map_err(err)
    }

    pub fn delete_item(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM work_items WHERE id = ?1", [id])
            .map(|_| ())
            .map_err(err)
    }

    pub fn set_cleanup_blockers(&self, id: i64, blockers: Option<&[String]>) -> Result<(), String> {
        let value = blockers.map(|b| serde_json::to_string(b).unwrap_or_default());
        self.update(id, "cleanup_blockers = ?2", value)
    }

    /// The user keeps finished item `id` until Done: no automatic cleanup (`false`: it is
    /// open again).
    pub fn set_kept(&self, id: i64, kept: bool) -> Result<(), String> {
        self.update(id, "kept = ?2", kept)
    }

    /// The branch of its own task `id` was given (named after its title, once): kept with the
    /// task, so a worktree made again (e.g. after its folder was deleted) is on it again.
    pub fn set_task_branch(&self, id: i64, branch: &str) -> Result<(), String> {
        self.update(id, "snapshot = json_set(snapshot, '$.branch', ?2)", branch)
    }

    /// Item `id` is gone from GitHub (deleted, or moved to another repository): it counts as
    /// closed.
    pub fn mark_gone(&self, id: i64) -> Result<(), String> {
        self.update(id, "snapshot = json_set(snapshot, '$.state', ?2)", "CLOSED")
    }

    /// After cleanup: forget the worktree and agent session, and hide the item.
    pub fn mark_cleaned(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET worktree_path = NULL, branch = NULL, worktree_created = 0, session_id = NULL,
             session_started = 0, transcript_path = NULL, past_transcripts = NULL, cleanup_blockers = NULL,
             kept = 0, hidden = 1 WHERE id = ?1",
            [id],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// Keeps `note` for item `id`'s agent, until `take_agent_notes`.
    pub fn add_agent_note(&self, id: i64, note: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET agent_notes = json_insert(COALESCE(agent_notes, '[]'), '$[#]', ?2)
             WHERE id = ?1",
            params![id, note],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// The notes kept for item `id`'s agent, oldest first; they are gone from the store.
    pub fn take_agent_notes(&self, id: i64) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().unwrap();
        let notes: Option<String> = conn
            .query_row(
                "SELECT agent_notes FROM work_items WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .flatten();
        if notes.is_some() {
            conn.execute(
                "UPDATE work_items SET agent_notes = NULL WHERE id = ?1",
                [id],
            )
            .map_err(err)?;
        }
        Ok(notes
            .and_then(|n| serde_json::from_str(&n).ok())
            .unwrap_or_default())
    }

    /// Sets a new session id; the conversation starts unprompted (and the notes for the one
    /// before are for nobody now).
    pub fn set_session(&self, id: i64, session_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET session_id = ?2, session_started = 0, transcript_path = NULL,
             agent_notes = NULL WHERE id = ?1",
            params![id, session_id],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// The item's agent went on in a new conversation, `session_id` (after `/clear`): it is
    /// the one to resume from now on, and the transcript of the one before is kept with the
    /// item's past ones, for cleanup.
    pub fn switch_session(&self, id: i64, session_id: &str) -> Result<(), String> {
        let item = self.item(id)?;
        let mut past = item.past_transcripts;
        if let Some(transcript) = item.transcript_path
            && !past.contains(&transcript)
        {
            past.push(transcript);
        }
        let past = serde_json::to_string(&past).unwrap_or_default();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET session_id = ?2, session_started = 0, transcript_path = NULL,
             past_transcripts = ?3 WHERE id = ?1",
            params![id, session_id, past],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// Records that the session has a conversation (and where its transcript is).
    pub fn mark_session_started(
        &self,
        id: i64,
        transcript_path: Option<&Path>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE work_items SET session_started = 1, transcript_path = COALESCE(?2, transcript_path) WHERE id = ?1",
            params![id, transcript_path.map(path_str)],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// `at`: GitHub's time of the latest activity the user has seen, or `NOTHING_SEEN`.
    pub fn set_last_seen(&self, id: i64, at: &str) -> Result<(), String> {
        self.update(id, "last_seen = ?2", at)
    }

    pub fn set_ui_state(&self, id: i64, state: &serde_json::Value) -> Result<(), String> {
        self.update(id, "ui_state = ?2", state.to_string())
    }

    /// The item's conversation as it was last loaded (see `set_conversation`).
    pub fn conversation(&self, id: i64) -> Result<Option<serde_json::Value>, String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT conversation FROM work_items WHERE id = ?1",
            [id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(err)
        .map(|s| s.flatten().and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_conversation(
        &self,
        id: i64,
        conversation: &serde_json::Value,
    ) -> Result<(), String> {
        self.update(id, "conversation = ?2", conversation.to_string())
    }

    /// The review drafts of item `id`, oldest first.
    pub fn drafts(&self, id: i64) -> Result<Vec<ReviewDraft>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT id, path, from_line, to_line, code, rev, text, author, edited,
                        reply_to, reply_to_author, reply_to_text, side
                 FROM review_drafts WHERE item_id = ?1 ORDER BY id",
            )
            .map_err(err)?;
        stmt.query_map([id], |r| {
            Ok(ReviewDraft {
                id: r.get(0)?,
                anchor: DraftAnchor {
                    path: r.get(1)?,
                    from_line: r.get(2)?,
                    to_line: r.get(3)?,
                    code: r.get(4)?,
                    rev: r.get(5)?,
                    side: r.get(12)?,
                },
                text: r.get(6)?,
                author: r.get(7)?,
                edited: r.get(8)?,
                reply_to: match r.get::<_, Option<String>>(9)? {
                    Some(thread) => Some(ThreadRef {
                        thread,
                        author: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                        text: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
                    }),
                    None => None,
                },
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    /// A new draft of item `id`; `reply_to`: it answers in that thread.
    pub fn add_draft(
        &self,
        id: i64,
        at: &DraftAnchor,
        text: &str,
        author: &str,
        reply_to: Option<&ThreadRef>,
    ) -> Result<i64, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO review_drafts (item_id, path, from_line, to_line, code, rev, text, author,
                                        reply_to, reply_to_author, reply_to_text, side)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                id,
                at.path,
                at.from_line,
                at.to_line,
                at.code,
                at.rev,
                text,
                author,
                reply_to.map(|r| &r.thread),
                reply_to.map(|r| &r.author),
                reply_to.map(|r| &r.text),
                if at.old() { "old" } else { "new" },
            ],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    }

    /// Changes the text of item `id`'s draft `draft`; the user's change of the agent's draft
    /// marks it edited. False: the item has no such draft.
    pub fn edit_draft(
        &self,
        id: i64,
        draft: i64,
        text: &str,
        by_user: bool,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE review_drafts SET text = ?3, edited = edited OR (?4 AND author = 'agent')
             WHERE item_id = ?1 AND id = ?2",
            params![id, draft, text, by_user],
        )
        .map(|n| n > 0)
        .map_err(err)
    }

    /// Moves item `id`'s draft `draft` to other lines. False: the item has no such draft.
    pub fn move_draft(&self, id: i64, draft: i64, at: &DraftAnchor) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE review_drafts SET path = ?3, from_line = ?4, to_line = ?5, code = ?6, rev = ?7,
                                      side = ?8
             WHERE item_id = ?1 AND id = ?2",
            params![
                id,
                draft,
                at.path,
                at.from_line,
                at.to_line,
                at.code,
                at.rev,
                if at.old() { "old" } else { "new" },
            ],
        )
        .map(|n| n > 0)
        .map_err(err)
    }

    /// Deletes those of `drafts` that are item `id`'s, and says how many there were.
    pub fn delete_drafts(&self, id: i64, drafts: &[i64]) -> Result<usize, String> {
        let conn = self.conn.lock().unwrap();
        let mut n = 0;
        for draft in drafts {
            n += conn
                .execute(
                    "DELETE FROM review_drafts WHERE item_id = ?1 AND id = ?2",
                    params![id, draft],
                )
                .map_err(err)?;
        }
        Ok(n)
    }

    /// Item `id`'s impact map, if its agent made one.
    pub fn impact(&self, id: i64) -> Result<Option<ImpactMap>, String> {
        let conn = self.conn.lock().unwrap();
        let map = conn
            .query_row(
                "SELECT rev, base, overview FROM impact_maps WHERE item_id = ?1",
                [id],
                |r| {
                    Ok(ImpactMap {
                        rev: r.get(0)?,
                        base: r.get(1)?,
                        overview: r.get(2)?,
                        entries: vec![],
                    })
                },
            )
            .optional()
            .map_err(err)?;
        let Some(mut map) = map else {
            return Ok(None);
        };
        let mut stmt = conn
            .prepare(
                "SELECT id, kind, title, body, attention, changed, locations, rev
                 FROM impact_entries WHERE item_id = ?1 ORDER BY id",
            )
            .map_err(err)?;
        map.entries = stmt
            .query_map([id], |r| {
                Ok(ImpactEntry {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    title: r.get(2)?,
                    body: r.get(3)?,
                    attention: r.get(4)?,
                    changed: r
                        .get::<_, Option<String>>(5)?
                        .and_then(|s| serde_json::from_str(&s).ok()),
                    locations: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
                    rev: r.get(7)?,
                })
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        Ok(Some(map))
    }

    /// Item `id`'s impact map is of commit `rev` now, its change taken from `base`; with
    /// `overview`, that is its overview.
    pub fn set_impact_rev(
        &self,
        id: i64,
        rev: &str,
        base: &str,
        overview: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO impact_maps (item_id, rev, base, overview) VALUES (?1, ?2, ?3, COALESCE(?4, ''))
             ON CONFLICT (item_id) DO UPDATE
             SET rev = ?2, base = ?3, overview = COALESCE(?4, overview)",
            params![id, rev, base, overview],
        )
        .map(|_| ())
        .map_err(err)
    }

    /// Adds `entry` (its `id` aside) to item `id`'s impact map, and returns its id.
    pub fn add_impact_entry(&self, id: i64, entry: &ImpactEntry) -> Result<i64, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO impact_entries (item_id, kind, title, body, attention, changed, locations, rev)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                entry.kind,
                entry.title,
                entry.body,
                entry.attention,
                entry.changed.as_ref().map(to_json),
                to_json(&entry.locations),
                entry.rev,
            ],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    }

    /// Replaces item `id`'s entry `entry.id`. False: the item has no such entry.
    pub fn update_impact_entry(&self, id: i64, entry: &ImpactEntry) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE impact_entries SET kind = ?3, title = ?4, body = ?5, attention = ?6,
                                       changed = ?7, locations = ?8, rev = ?9
             WHERE item_id = ?1 AND id = ?2",
            params![
                id,
                entry.id,
                entry.kind,
                entry.title,
                entry.body,
                entry.attention,
                entry.changed.as_ref().map(to_json),
                to_json(&entry.locations),
                entry.rev,
            ],
        )
        .map(|n| n > 0)
        .map_err(err)
    }

    /// Deletes item `id`'s entry `entry`. False: the item has no such entry.
    pub fn delete_impact_entry(&self, id: i64, entry: i64) -> Result<bool, String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM impact_entries WHERE item_id = ?1 AND id = ?2",
            params![id, entry],
        )
        .map(|n| n > 0)
        .map_err(err)
    }

    /// Deletes item `id`'s impact map.
    pub fn clear_impact(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM impact_entries WHERE item_id = ?1", [id])
            .map_err(err)?;
        conn.execute("DELETE FROM impact_maps WHERE item_id = ?1", [id])
            .map(|_| ())
            .map_err(err)
    }

    /// The worktrees the agents of repo `repo`'s items made (`None`: of item `item` only).
    pub fn agent_worktrees(
        &self,
        repo: i64,
        item: Option<i64>,
    ) -> Result<Vec<AgentWorktree>, String> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT a.id, a.item_id, a.path, a.branch, a.branch_created
                 FROM agent_worktrees a JOIN work_items w ON w.id = a.item_id
                 WHERE w.repo_id = ?1 AND (?2 IS NULL OR a.item_id = ?2) ORDER BY a.id",
            )
            .map_err(err)?;
        stmt.query_map(params![repo, item], |r| {
            Ok(AgentWorktree {
                id: r.get(0)?,
                item_id: r.get(1)?,
                path: PathBuf::from(r.get::<_, String>(2)?),
                branch: r.get(3)?,
                branch_created: r.get(4)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    /// Item `id`'s agent made the worktree at `path` (one that was at the same path before is
    /// forgotten).
    pub fn add_agent_worktree(
        &self,
        id: i64,
        path: &Path,
        branch: Option<&str>,
        branch_created: bool,
    ) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO agent_worktrees (item_id, path, branch, branch_created) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(path) DO UPDATE SET item_id = ?1, branch = ?3, branch_created = ?4",
            params![id, path_str(path), branch, branch_created],
        )
        .map(|_| ())
        .map_err(err)
    }

    pub fn delete_agent_worktree(&self, worktree: i64) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM agent_worktrees WHERE id = ?1", [worktree])
            .map(|_| ())
            .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn polled(number: i64, snapshot: serde_json::Value) -> PolledPr {
        PolledPr {
            number,
            kind: "pr",
            role: "author",
            open: true,
            snapshot,
        }
    }

    fn store_with_repo() -> (Store, Repo) {
        let store = Store::in_memory();
        let repo = store
            .add_repo(Path::new("/src/besu"), "besu-eth", "besu", "origin", "me")
            .unwrap();
        (store, repo)
    }

    #[test]
    fn migrations_run_once_and_are_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        Store::open(&path).unwrap();
        let again = Store::open(&path).unwrap();
        let version: i64 = again
            .conn
            .lock()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
    }

    #[test]
    fn repos_are_listed_and_reconnect_keeps_id() {
        let (store, repo) = store_with_repo();
        let other = store
            .add_repo(Path::new("/src/aaa"), "aaa", "x", "origin", "me")
            .unwrap();
        assert_eq!(store.repos().unwrap(), [other, repo.clone()]);
        let again = store
            .add_repo(Path::new("/src/besu"), "besu-eth", "besu", "upstream", "me")
            .unwrap();
        assert_eq!(
            (again.id, again.base_remote.as_str()),
            (repo.id, "upstream")
        );
    }

    #[test]
    fn a_mirror_shares_its_primarys_clone_and_task_numbers() {
        let (store, repo) = store_with_repo();
        let mirror = store
            .add_mirror(&repo, "besu-eth", "sec-besu", "sec-besu", "me")
            .unwrap();
        assert_eq!(
            (mirror.path.as_path(), mirror.mirror_of, mirror.namespace()),
            (repo.path.as_path(), Some(repo.id), Some("sec-besu"))
        );
        assert_eq!(repo.namespace(), None);
        // Adding it again updates it; reconnecting the clone keeps the primary.
        let again = store
            .add_mirror(&repo, "besu-eth", "sec-besu", "sec", "me")
            .unwrap();
        assert_eq!((again.id, again.base_remote.as_str()), (mirror.id, "sec"));
        let primary = store
            .add_repo(&repo.path, "besu-eth", "besu", "origin", "me")
            .unwrap();
        assert_eq!(primary.id, repo.id);
        assert_eq!(
            store.mirrors(repo.id).unwrap(),
            std::slice::from_ref(&again)
        );
        assert_eq!(
            store.clone_repos(again.id).unwrap(),
            [repo.clone(), again.clone()]
        );

        // T1 in the primary, T2 in the mirror, T3 again in the primary.
        let task = |repo: &Repo| {
            let id = store
                .create_task(repo.id, "t", "", None, |_| false)
                .unwrap();
            store.item(id).unwrap()
        };
        assert_eq!(
            [task(&repo).number, task(&again).number, task(&repo).number],
            [-1, -2, -3]
        );
        let t1 = store.items(repo.id).unwrap()[0].id;
        store.move_task(t1, again.id).unwrap();
        assert_eq!(
            (
                store.item(t1).unwrap().repo_id,
                store.item(t1).unwrap().number
            ),
            (again.id, -1)
        );

        // Foreign keys hold after the migrations: removing the primary takes its mirror and
        // their items along.
        store.delete_repo(repo.id).unwrap();
        assert_eq!(store.repo(again.id).unwrap(), None);
        assert_eq!(store.items(again.id).unwrap(), []);
    }

    #[test]
    fn sync_keeps_local_state_and_marks_vanished_prs_closed() {
        let (store, repo) = store_with_repo();
        store
            .sync_prs(
                repo.id,
                &[
                    polled(1, json!({"title": "a"})),
                    polled(2, json!({"title": "b"})),
                ],
            )
            .unwrap();
        let one = store
            .items(repo.id)
            .unwrap()
            .into_iter()
            .find(|i| i.number == 1)
            .unwrap();
        store
            .set_worktree(
                one.id,
                Some(Path::new("/src/besu_pr1")),
                Some("feat"),
                true,
                true,
            )
            .unwrap();
        store.set_session(one.id, "s-1").unwrap();

        store
            .sync_prs(repo.id, &[polled(1, json!({"title": "a2"}))])
            .unwrap();
        let items = store.items(repo.id).unwrap();
        let one = items.iter().find(|i| i.number == 1).unwrap();
        let two = items.iter().find(|i| i.number == 2).unwrap();
        assert!(one.open && !two.open);
        assert_eq!(one.snapshot["title"], "a2");
        assert_eq!(
            one.worktree_path.as_deref(),
            Some(Path::new("/src/besu_pr1"))
        );
        assert_eq!(one.session_id.as_deref(), Some("s-1"));
    }

    #[test]
    fn a_search_cut_short_closes_nothing_of_its_kind() {
        let (store, repo) = store_with_repo();
        let issue = PolledPr {
            kind: "issue",
            ..polled(2, json!({"title": "b"}))
        };
        store
            .sync_prs(repo.id, &[polled(1, json!({"title": "a"})), issue])
            .unwrap();
        // Neither is found: the PR searches did not read all their results, the issue's did.
        store.sync_found(repo.id, &[], &["pr"]).unwrap();
        let open = |number| {
            store
                .items(repo.id)
                .unwrap()
                .iter()
                .any(|i| i.number == number && i.open)
        };
        assert!(open(1) && !open(2));
    }

    #[test]
    fn tracking_keeps_a_pr_and_roles_follow_the_poll() {
        let (store, repo) = store_with_repo();
        let requested = PolledPr {
            role: "requested",
            ..polled(5, json!({"title": "theirs"}))
        };
        store.sync_prs(repo.id, &[requested]).unwrap();
        assert_eq!(store.items(repo.id).unwrap()[0].role, "requested");
        assert!(store.tracked_numbers(repo.id, "pr").unwrap().is_empty());

        // The user opens a PR found by search: it is added and tracked, unseen so far.
        let found = PolledPr {
            role: "other",
            ..polled(9, json!({"title": "found"}))
        };
        let id = store.track(repo.id, &found).unwrap();
        assert_eq!(store.item(id).unwrap().last_seen.as_deref(), Some(""));
        assert_eq!(store.tracked_numbers(repo.id, "pr").unwrap(), [9]);

        // Next poll: #9 is found by number (merged now), #5 is no longer requested.
        let merged = PolledPr {
            open: false,
            ..found
        };
        store.sync_prs(repo.id, &[merged]).unwrap();
        let items = store.items(repo.id).unwrap();
        let nine = items.iter().find(|i| i.number == 9).unwrap();
        let five = items.iter().find(|i| i.number == 5).unwrap();
        assert!(nine.tracked && !nine.open && nine.role == "other");
        assert!(
            !five.open,
            "an untracked PR no query finds drops out of the Inbox"
        );
    }

    #[test]
    fn sessions_track_start_and_transcript() {
        let (store, repo) = store_with_repo();
        store.sync_prs(repo.id, &[polled(7, json!({}))]).unwrap();
        let id = store.items(repo.id).unwrap()[0].id;
        store.set_session(id, "s-1").unwrap();
        assert!(!store.item(id).unwrap().session_started);
        store
            .mark_session_started(id, Some(Path::new("/t.jsonl")))
            .unwrap();
        store.mark_session_started(id, None).unwrap();
        let item = store.item(id).unwrap();
        assert_eq!(item.session_id.as_deref(), Some("s-1"));
        assert!(item.session_started);
        assert_eq!(item.transcript_path.as_deref(), Some(Path::new("/t.jsonl")));

        // `/clear`: a new conversation; the old transcript stays the item's, for cleanup.
        store.switch_session(id, "s-2").unwrap();
        let item = store.item(id).unwrap();
        assert_eq!(
            (
                item.session_id.as_deref(),
                item.session_started,
                item.transcript_path
            ),
            (Some("s-2"), false, None)
        );
        assert_eq!(item.past_transcripts, [PathBuf::from("/t.jsonl")]);
        store
            .mark_session_started(id, Some(Path::new("/t2.jsonl")))
            .unwrap();
        store.switch_session(id, "s-3").unwrap();
        assert_eq!(
            store.item(id).unwrap().past_transcripts,
            [PathBuf::from("/t.jsonl"), PathBuf::from("/t2.jsonl")]
        );
        store.mark_cleaned(id).unwrap();
        assert!(store.item(id).unwrap().past_transcripts.is_empty());
    }

    #[test]
    fn tasks_get_negative_numbers_stay_open_and_lose_their_links_when_deleted() {
        let (store, repo) = store_with_repo();
        let t1 = store
            .create_task(repo.id, "Flaky sync", "look at peers", None, |_| false)
            .unwrap();
        let t2 = store
            .create_task(repo.id, "Slow start", "", None, |_| false)
            .unwrap();
        let task = store.item(t1).unwrap();
        assert_eq!((task.kind.as_str(), task.number), ("task", -1));
        assert_eq!(task.snapshot["title"], "Flaky sync");
        assert_eq!(task.snapshot["notes"], "look at peers");
        assert!(task.snapshot["createdAt"].as_str().unwrap().ends_with('Z'));
        assert_eq!(store.item(t2).unwrap().number, -2);

        // A poll knows nothing about tasks and must not close them.
        store
            .sync_prs(repo.id, &[polled(7, json!({"title": "pr"}))])
            .unwrap();
        assert!(store.item(t1).unwrap().open);

        let pr = store
            .track(repo.id, &polled(7, json!({"title": "pr"})))
            .unwrap();
        store.set_origin(pr, "from T1").unwrap();
        store.set_origin(pr, "from T2").unwrap();
        assert_eq!(
            store.item(pr).unwrap().origin.as_deref(),
            Some("from T1"),
            "the first origin stays"
        );
        // The next task does not reuse a live number.
        assert_eq!(
            store
                .item(
                    store
                        .create_task(repo.id, "x", "", None, |_| false)
                        .unwrap()
                )
                .unwrap()
                .number,
            -3
        );
    }

    #[test]
    fn an_older_database_is_upgraded_with_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        // A database as the release before tasks left it: migrations 0-4 and a PR row.
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..5] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 5).unwrap();
            conn.execute(
                "INSERT INTO repos (path, owner, name, base_remote, viewer) VALUES ('/r', 'o', 'n', 'origin', 'me')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO work_items (repo_id, number, snapshot, kind, tracked, worktree_path)
                 VALUES (1, 7, '{\"title\": \"old\"}', 'pr', 1, '/w')",
                [],
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let items = store.items(1).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            (
                item.number,
                item.title(),
                item.origin.as_deref(),
                item.worktree_path.as_deref()
            ),
            (7, "old", None, Some(Path::new("/w")))
        );
        assert!(!item.starred);
        assert_eq!(store.linked_to_tasks().unwrap(), []);
    }

    #[test]
    fn cleaned_up_items_are_no_longer_polled_until_tracked_again() {
        let (store, repo) = store_with_repo();
        let id = store
            .track(repo.id, &polled(7, json!({"title": "a"})))
            .unwrap();
        store
            .track(repo.id, &polled(8, json!({"title": "b"})))
            .unwrap();
        assert_eq!(store.tracked_numbers(repo.id, "pr").unwrap(), [7, 8]);
        store.mark_cleaned(id).unwrap();
        let cleaned = store.item(id).unwrap();
        assert!(cleaned.hidden && cleaned.tracked);
        assert_eq!(store.tracked_numbers(repo.id, "pr").unwrap(), [8]);
        // Opening it again (e.g. from search) brings it back, polled.
        store
            .track(repo.id, &polled(7, json!({"title": "a"})))
            .unwrap();
        assert!(!store.item(id).unwrap().hidden);
        assert_eq!(store.tracked_numbers(repo.id, "pr").unwrap(), [7, 8]);
    }

    #[test]
    fn a_hidden_item_comes_back_when_reopened_or_asked_for_again() {
        let (store, repo) = store_with_repo();
        let found = |role: &'static str, state: &str| PolledPr {
            role,
            open: state == "OPEN",
            ..polled(5, json!({"title": "t", "state": state}))
        };
        let hidden = |id| store.item(id).unwrap().hidden;
        // Done on a PR the user reviewed: later polls find it as before, it stays hidden.
        store
            .sync_prs(repo.id, &[found("reviewed", "OPEN")])
            .unwrap();
        let id = store.items(repo.id).unwrap()[0].id;
        store.mark_cleaned(id).unwrap();
        store
            .sync_prs(repo.id, &[found("reviewed", "OPEN")])
            .unwrap();
        assert!(hidden(id));
        // The author asks for their review again.
        store
            .sync_prs(repo.id, &[found("requested", "OPEN")])
            .unwrap();
        assert!(!hidden(id));

        // Done while the request stands: hidden while it does; asked again later: back.
        store.mark_cleaned(id).unwrap();
        store
            .sync_prs(repo.id, &[found("requested", "OPEN")])
            .unwrap();
        assert!(hidden(id));
        store.sync_prs(repo.id, &[]).unwrap();
        assert!(hidden(id));
        store
            .sync_prs(repo.id, &[found("requested", "OPEN")])
            .unwrap();
        assert!(!hidden(id));

        // The user's own PR, closed and cleaned up, then reopened.
        store
            .sync_prs(repo.id, &[found("author", "CLOSED")])
            .unwrap();
        store.mark_cleaned(id).unwrap();
        store
            .sync_prs(repo.id, &[found("author", "CLOSED")])
            .unwrap();
        assert!(hidden(id));
        store.sync_prs(repo.id, &[found("author", "OPEN")]).unwrap();
        assert!(!hidden(id));
    }

    #[test]
    fn an_issue_becomes_its_pr_keeping_its_work() {
        let (store, repo) = store_with_repo();
        let issue = PolledPr {
            kind: "issue",
            role: "assignee",
            ..polled(5, json!({"title": "Crash"}))
        };
        store.sync_prs(repo.id, &[issue]).unwrap();
        let id = store.items(repo.id).unwrap()[0].id;
        store
            .set_worktree(id, Some(Path::new("/w")), Some("issue-5-crash"), true, true)
            .unwrap();
        store.set_session(id, "s-1").unwrap();
        store
            .convert_to_pr(id, 100, &json!({"title": "Crash fix"}))
            .unwrap();
        let pr = store.item(id).unwrap();
        assert_eq!(
            (
                pr.kind.as_str(),
                pr.number,
                pr.issue_number,
                pr.role.as_str()
            ),
            ("pr", 100, Some(5), "author")
        );
        assert!(pr.tracked && pr.open);
        assert_eq!(pr.title(), "Crash fix");
        assert_eq!(
            (
                pr.worktree_path.as_deref(),
                pr.branch.as_deref(),
                pr.session_id.as_deref()
            ),
            (Some(Path::new("/w")), Some("issue-5-crash"), Some("s-1"))
        );
        assert_eq!(store.tracked_numbers(repo.id, "pr").unwrap(), [100]);
    }

    #[test]
    fn drafts_are_the_items_own_and_go_with_it() {
        let (store, repo) = store_with_repo();
        let id = store.track(repo.id, &polled(7, json!({}))).unwrap();
        let other = store.track(repo.id, &polled(8, json!({}))).unwrap();
        let at = |line| DraftAnchor {
            path: "a.rs".into(),
            from_line: line,
            to_line: line + 1,
            code: "x\ny".into(),
            rev: Some("abc".into()),
            side: "new".into(),
        };
        let mine = store.add_draft(id, &at(3), "Why?", "user", None).unwrap();
        let agents = store
            .add_draft(id, &at(9), "Off by one", "agent", None)
            .unwrap();

        // Another item's drafts are out of reach.
        assert!(!store.edit_draft(other, agents, "x", true).unwrap());
        assert_eq!(store.delete_drafts(other, &[mine, agents]).unwrap(), 0);

        // The user's change marks the agent's draft, not their own; the agent's marks nothing.
        assert!(store.edit_draft(id, mine, "Why this?", true).unwrap());
        assert!(
            store
                .edit_draft(id, agents, "Off by one here", false)
                .unwrap()
        );
        assert!(!store.drafts(id).unwrap()[1].edited);
        assert!(
            store
                .edit_draft(id, agents, "Off by one, I think", true)
                .unwrap()
        );
        assert!(store.move_draft(id, agents, &at(12)).unwrap());
        let drafts = store.drafts(id).unwrap();
        assert_eq!(
            drafts
                .iter()
                .map(|d| (
                    d.id,
                    d.anchor.from_line,
                    d.text.as_str(),
                    d.author.as_str(),
                    d.edited
                ))
                .collect::<Vec<_>>(),
            [
                (mine, 3, "Why this?", "user", false),
                (agents, 12, "Off by one, I think", "agent", true)
            ]
        );

        assert!(drafts.iter().all(|d| d.reply_to.is_none()));

        // A reply keeps its thread.
        let thread = ThreadRef {
            thread: "PRRT_1".into(),
            author: "bob".into(),
            text: "Why?".into(),
        };
        let reply = store
            .add_draft(id, &at(3), "Because", "agent", Some(&thread))
            .unwrap();
        let drafts = store.drafts(id).unwrap();
        assert_eq!(
            (drafts[2].id, drafts[2].reply_to.as_ref()),
            (reply, Some(&thread))
        );

        assert_eq!(store.delete_drafts(id, &[mine]).unwrap(), 1);
        store.delete_item(id).unwrap();
        assert!(store.drafts(id).unwrap().is_empty());
    }

    #[test]
    fn impact_maps_are_the_items_own_and_go_with_them() {
        let (store, repo) = store_with_repo();
        let id = store.track(repo.id, &polled(7, json!({}))).unwrap();
        let other = store.track(repo.id, &polled(8, json!({}))).unwrap();
        assert!(store.impact(id).unwrap().is_none());
        let place = |line| ImpactLocation {
            path: "a.rs".into(),
            from_line: line,
            to_line: line,
            code: "x".into(),
            note: "calls it".into(),
            in_diff: false,
        };
        let mut entry = ImpactEntry {
            id: 0,
            kind: "affected".into(),
            title: "Callers".into(),
            body: String::new(),
            attention: true,
            changed: Some(place(3)),
            locations: vec![place(9), place(12)],
            rev: "abc".into(),
        };
        store
            .set_impact_rev(id, "abc", "base", Some("Overview"))
            .unwrap();
        entry.id = store.add_impact_entry(id, &entry).unwrap();
        // A later change keeps the overview, unless it is one.
        store.set_impact_rev(id, "def", "base", None).unwrap();
        let map = store.impact(id).unwrap().unwrap();
        assert_eq!(
            (map.rev.as_str(), map.overview.as_str(), &map.entries),
            ("def", "Overview", &vec![entry.clone()])
        );

        // Another item's entries are out of reach.
        assert!(!store.update_impact_entry(other, &entry).unwrap());
        assert!(!store.delete_impact_entry(other, entry.id).unwrap());
        store.clear_impact(other).unwrap();
        assert_eq!(store.impact(id).unwrap().unwrap().entries.len(), 1);

        entry.changed = None;
        entry.title = "Its callers".into();
        assert!(store.update_impact_entry(id, &entry).unwrap());
        assert_eq!(store.impact(id).unwrap().unwrap().entries, [entry.clone()]);
        assert!(store.delete_impact_entry(id, entry.id).unwrap());
        store.add_impact_entry(id, &entry).unwrap();
        store.clear_impact(id).unwrap();
        assert!(store.impact(id).unwrap().is_none());

        store.set_impact_rev(id, "abc", "base", None).unwrap();
        store.add_impact_entry(id, &entry).unwrap();
        store.delete_item(id).unwrap();
        assert!(store.impact(id).unwrap().is_none());
    }

    #[test]
    fn agent_worktrees_are_their_items_and_go_with_them() {
        let (store, repo) = store_with_repo();
        let id = store.track(repo.id, &polled(7, json!({}))).unwrap();
        let other = store.track(repo.id, &polled(8, json!({}))).unwrap();
        store
            .add_agent_worktree(id, Path::new("/w/a"), Some("try-a"), true)
            .unwrap();
        store
            .add_agent_worktree(other, Path::new("/w/b"), None, false)
            .unwrap();
        // Made again at the same path, by another agent.
        store
            .add_agent_worktree(other, Path::new("/w/a"), Some("try-a"), false)
            .unwrap();
        let mine = |item| {
            store
                .agent_worktrees(repo.id, item)
                .unwrap()
                .into_iter()
                .map(|w| (w.item_id, w.path.display().to_string(), w.branch_created))
                .collect::<Vec<_>>()
        };
        assert!(mine(Some(id)).is_empty());
        assert_eq!(
            mine(None),
            [
                (other, "/w/a".to_owned(), false),
                (other, "/w/b".to_owned(), false)
            ]
        );
        store.delete_item(other).unwrap();
        assert!(mine(None).is_empty());
    }
}
