// Copyright contributors to Ariekei.
// SPDX-License-Identifier: Apache-2.0

// Typed wrappers around the backend commands (src-tauri/src/lib.rs).

import { Channel, invoke } from "@tauri-apps/api/core";
import type { AgentStatus } from "./agent.svelte";
import type { Hunk } from "./gitDiff";
import type { ImpactShown } from "./impact";
import type { ReviewDraft } from "./reviewComments";

/** How the drafts go to GitHub: line comments, or replies in their threads; `drafts` are the
 *  ones that go. Nothing goes into the review's text instead: a draft GitHub would not take on
 *  its lines is a `problem` (saying what to do), and the review does not go while there are any. */
export interface ReviewPlan {
  line: number;
  replies: number;
  /** The commit the review goes on: the one its line drafts were written on. */
  commit: string;
  /** The PR's head on GitHub: newer than `commit` when the author pushed since the drafts. */
  prHead: string;
  drafts: number[];
  problems: string[];
}

export interface Submitted {
  url: string;
  line: number;
  replies: number;
}
import type { ReviewFile } from "./review";

export interface Repo {
  id: number;
  path: string;
  owner: string;
  name: string;
  baseRemote: string;
  viewer: string;
  /** A private mirror: the repo (same clone) whose Inbox lists it. */
  mirrorOf: number | null;
}

/** A connected repo with its private mirrors, whose items its Inbox lists too. */
export interface RepoView extends Repo {
  mirrors: Repo[];
}

/** A connected repo, and whether this window or another one shows it. */
export interface RepoEntry extends RepoView {
  here: boolean;
  elsewhere: boolean;
}

/** A private mirror just added, and what the user should know about it, if anything. */
export interface AddedMirror {
  repo: Repo;
  note: string | null;
}

/** `here` false: another window already shows the repo and got the focus instead. */
export interface Shown {
  repo: Repo;
  here: boolean;
}

export interface Row {
  id: number;
  /** A task's number is negative: task T1 is -1 (see `shortName`). */
  number: number;
  kind: "pr" | "issue" | "task";
  issueNumber: number | null;
  cleanupBlockers: string[] | null;
  /** The PR or issue is merged or closed on GitHub, not cleaned up yet: it is open in a
   *  window (it asks), the user kept it, its agent is mid-turn, or work would be lost. */
  finished: "merged" | "closed" | null;
  /** Finished, and the user keeps it until Done. */
  kept: boolean;
  title: string;
  author: string;
  /** Why it is in the Inbox, the strongest reason (see `poller::role_of`). */
  role: "assignee" | "author" | "requested" | "reviewed" | "other";
  url: string;
  isDraft: boolean;
  open: boolean;
  updatedAt: string;
  ci: string | null;
  failingChecks: string[];
  reviewDecision: string | null;
  unresolvedThreads: number;
  /** Review threads and conversations where someone waits for the user's reply: it stays
   *  until they reply or resolve, unlike `newActivity`. */
  awaitingReply: number;
  /** The private mirror the item is of (its name, e.g. "sec-besu"); null for the repo's own. */
  mirror: string | null;
  newActivity: boolean;
  agent: AgentStatus | null;
  /** The agent finished since the user last opened the item's review. */
  readyForReview: boolean;
  worktree: string | null;
  /** The item's local branch, once it has a worktree. */
  branch: string | null;
  /** The branch its worktree is on instead ("": a detached HEAD), when someone switched it;
   *  Ariekei sends the agent nothing until it is back. */
  movedTo: string | null;
  /** Its worktree is on another branch that it can take as its own. */
  canFollow: boolean;
  /** GitHub's PR head is one its worktree's branch lacks: not fetched yet, ahead of it, or
   *  rewritten (the author rebased the PR). */
  update: "new" | "fast-forward" | "rewritten" | null;
  /** Its worktree was there before (e.g. the user's own checkout): cleanup keeps it. */
  adopted: boolean;
  attention: string | null;
  /** A task's notes (what to look into). */
  notes: string | null;
  /** The user starred it: it heads the Inbox. */
  starred: boolean;
  /** The user added it and can take it out again. */
  removable: boolean;
}

/** `T1` for a task, `#12` for a PR or issue. */
export function shortName(row: Pick<Row, "kind" | "number">): string {
  return row.kind === "task" ? `T${-row.number}` : `#${row.number}`;
}

export interface Prepared {
  path: string;
  branch: string;
  adopted: boolean;
  note: string | null;
}

/** A worktree an item's agent made itself; `agent-worktrees-changed` says when they change. */
export interface AgentWorktree {
  id: number;
  path: string;
  /** null: a detached HEAD. */
  branch: string | null;
  /** The agent made the branch too: it goes with the worktree. */
  branchCreated: boolean;
  /** What removing it would lose (uncommitted changes, commits not on GitHub). */
  losses: string[];
}

export interface Commit {
  sha: string;
  subject: string;
  author: string;
  date: string;
  /** How many files it changes. */
  files: number;
}

export interface ReviewState {
  mode: "worktree" | "ref";
  dir: string;
  base: string;
  baseRef: string;
  head: string;
  prHead: string;
  commits: Commit[];
  dirty: boolean;
  own: boolean;
}

export type Cleanup = { outcome: "cleaned"; removed: string[] } | { outcome: "blocked"; blockers: string[] };

export interface SearchHit {
  kind: "pr" | "issue";
  number: number;
  title: string;
  author: string;
  isDraft: boolean;
  labels: string[];
  updatedAt: string;
  /** The work item, if it is in the Inbox. */
  itemId: number | null;
  /** The user added it and can take it out again. */
  removable: boolean;
}

export interface GhComment {
  id: number;
  author: string;
  bodyHtml: string;
  createdAt: string;
  url: string;
  /** A conversation comment that waits for the user's reply (a thread's comments leave that
   *  to the thread). Missing in a conversation cached before Ariekei knew. */
  awaitsReply?: boolean;
}

export interface Thread {
  id: string;
  path: string;
  line: number | null;
  /** On the diff's old side: `line` is of the file before the change. */
  left: boolean;
  resolved: boolean;
  outdated: boolean;
  diffHunk: string;
  comments: GhComment[];
  /** Someone else had the last word and it is the user's turn: their PR, or they took part. */
  awaitsReply?: boolean;
}

export interface Conversation {
  number: number;
  title: string;
  url: string;
  author: string;
  state: string;
  isDraft: boolean;
  createdAt: string;
  headRef: string;
  headSha: string;
  baseRef: string;
  reviewDecision: string | null;
  bodyHtml: string;
  labels: string[];
  requestedReviewers: string[];
  comments: GhComment[];
  reviews: { author: string; state: string; bodyHtml: string; submittedAt: string; awaitsReply?: boolean }[];
  threads: Thread[];
  checks: { name: string; outcome: string; url: string }[];
}

export interface ChangedFile {
  path: string;
  status: string;
}

export interface FileDiff {
  old: string;
  new: string;
  binary: boolean;
  /** The new version is not valid UTF-8 (`new` has U+FFFD for what is not): not editable. */
  lossy: boolean;
  hunks: Hunk[];
}

/** An agent whose work quitting would stop (quit.rs). */
export interface Running {
  item: number;
  /** As the Inbox names it: "T1 …", "#42 …". */
  name: string;
  repo: string;
  worktree: string | null;
  /** In the middle of a turn. */
  busy: boolean;
  /** What it started that still runs, e.g. its background shells. */
  processes: { pid: number; command: string }[];
}

export const api = {
  repo: () => invoke<RepoView | null>("repo"),
  repos: () => invoke<RepoEntry[]>("repos"),
  connectRepo: (path: string) => invoke<Shown>("connect_repo", { path }),
  switchRepo: (id: number) => invoke<Shown>("switch_repo", { id }),
  /** The worktrees Ariekei made for repo `id` that removing it leaves on disk. */
  repoLeftovers: (id: number) => invoke<string[]>("repo_leftovers", { id }),
  /** Forgets repo `id` (its items, stars, drafts); nothing on disk is touched. */
  removeRepo: (id: number) => invoke<void>("remove_repo", { id }),
  /** Adds a private mirror (`owner/name` or its URL) to this window's repo. */
  addMirror: (name: string) => invoke<AddedMirror>("add_mirror", { name }),
  /** Removes private mirror `id`: its items go; nothing on disk is touched. */
  removeMirror: (id: number) => invoke<void>("remove_mirror", { id }),
  /** Moves task `id` to private mirror `to` of its repo; returns a warning, if any. */
  moveTask: (id: number, to: number) => invoke<string | null>("move_task", { id, to }),
  /** Quits although agents' work stops (the user confirmed `confirm-quit`). */
  quitApp: () => invoke<void>("quit_app"),
  /** A new window for repo `id`, or an empty one (Connect screen) for null. */
  openWindow: (id: number | null) => invoke<void>("open_window", { id }),
  openItem: (id: number) => invoke<void>("open_item", { id }),
  inbox: () => invoke<Row[]>("inbox"),
  refresh: () => invoke<void>("refresh"),
  /** How far the user had seen the item's activity (its latest by others) before this, and now:
   *  GitHub's time, or "0" for "seen with none yet"; `before` is null if never seen. */
  markSeen: (id: number) => invoke<{ before: string | null; after: string }>("mark_seen", { id }),
  reviewSeen: (id: number) => invoke<void>("review_seen", { id }),
  setActiveItem: (id: number | null) => invoke<void>("set_active_item", { id }),
  selectedItem: () => invoke<number | null>("selected_item"),
  uiSetting: (key: string) => invoke<string | null>("ui_setting", { key }),
  setUiSetting: (key: string, value: string) => invoke<void>("set_ui_setting", { key, value }),
  uiState: <T>(id: number) => invoke<T | null>("ui_state", { id }),
  setUiState: (id: number, value: unknown) => invoke<void>("set_ui_state", { id, value }),
  prepareItem: (id: number) => invoke<Prepared>("prepare_item", { id }),
  termOpen: (id: number, cols: number, rows: number, output: Channel<ArrayBuffer>) =>
    invoke<{ sessionId: string; resumed: boolean; reattached: boolean }>("term_open", { id, cols, rows, output }),
  termDetach: (id: number, view: number) => invoke<void>("term_detach", { id, view }),
  termWrite: (id: number, data: string) => invoke<void>("term_write", { id, data }),
  termResize: (id: number, cols: number, rows: number) => invoke<void>("term_resize", { id, cols, rows }),
  agentSend: (id: number, text: string) => invoke<void>("agent_send", { id, text }),
  sendPrFeedback: (id: number) => invoke<void>("send_pr_feedback", { id }),
  /** As the clone has it; `refresh`: fetched from GitHub first (Reload, or nothing to show). */
  reviewState: (id: number, refresh = false) => invoke<ReviewState>("review_state", { id, refresh }),
  /** Fetches what the review compares if GitHub may have newer; true if that moved it. */
  reviewFetch: (id: number, force = false) => invoke<boolean>("review_fetch", { id, force }),
  /** Puts the agent's worktree back on its branch after someone switched it. */
  switchBack: (id: number) => invoke<void>("switch_back", { id }),
  /** Makes the branch an item's worktree was switched to the item's branch. */
  followBranch: (id: number) => invoke<void>("follow_branch", { id }),
  /** Moves the item's branch to its worktree's detached HEAD. */
  moveBranchHere: (id: number) => invoke<void>("move_branch_here", { id }),
  /** Brings the PR's branch up to GitHub's head of it. */
  /** Replaces the branch with a rewritten PR head only with `rewrite` (the bar said so); false if
   *  the fetch only now found the history rewritten. */
  updateBranch: (id: number, rewrite: boolean) => invoke<boolean>("update_branch", { id, rewrite }),
  reviewFiles: (id: number, from: string, to: string | null, ignoreWs: boolean) =>
    invoke<ReviewFile[]>("review_files", { id, from, to, ignoreWs }),
  reviewFile: (id: number, from: string, to: string | null, path: string, ignoreWs: boolean) =>
    invoke<FileDiff>("review_file", { id, from, to, path, ignoreWs }),
  /** `repo`: this window's repo (null) or one of its private mirrors. */
  searchItems: (kind: "pr" | "issue", text: string, repo: number | null = null) =>
    invoke<SearchHit[]>("search_items", { kind, text, repo }),
  trackItem: (kind: "pr" | "issue", number: number, repo: number | null = null) =>
    invoke<number>("track_item", { kind, number, repo }),
  untrack: (id: number) => invoke<void>("untrack", { id }),
  setStarred: (id: number, starred: boolean) => invoke<void>("set_starred", { id, starred }),
  createTask: (title: string, notes: string, branch: string, repo: number | null = null) =>
    invoke<number>("create_task", { title, notes, branch, repo }),
  conversation: (id: number) => invoke<Conversation>("pr_conversation", { id }),
  /** The conversation as it was last loaded: shown while `conversation` loads. */
  cachedConversation: (id: number) => invoke<Conversation | null>("cached_conversation", { id }),
  /** The review's drafts, the user's and the agent's; `drafts-changed` says when they change. */
  reviewDrafts: (id: number) => invoke<ReviewDraft[]>("review_drafts", { id }),
  addDraft: (id: number, at: Omit<ReviewDraft, "id" | "text" | "author" | "edited" | "replyTo">, text: string) =>
    invoke<number>("add_draft", { id, at, text }),
  editDraft: (id: number, draft: number, text: string) => invoke<void>("edit_draft", { id, draft, text }),
  deleteDrafts: (id: number, drafts: number[]) => invoke<void>("delete_drafts", { id, drafts }),
  /** How the drafts would go to GitHub now, for the Submit form. */
  reviewPlan: (id: number) => invoke<ReviewPlan>("review_plan", { id }),
  /** Submits `drafts` (as the form showed them, at the PR head `commit`) as a review, and
   *  deletes them; the agent is told about its drafts among them. */
  submitDrafts: (id: number, event: string, summary: string, drafts: number[], commit: string) =>
    invoke<Submitted>("submit_drafts", { id, event, summary, drafts, commit }),
  replyComment: (id: number, commentId: number, body: string) => invoke<void>("reply_comment", { id, commentId, body }),
  postComment: (id: number, body: string) => invoke<void>("post_comment", { id, body }),
  resolveThread: (threadId: string, resolved: boolean) => invoke<void>("resolve_thread", { threadId, resolved }),
  /** The agent's map of how the item's change affects the rest of the code; `impact-changed`
   *  says when it changes. */
  impactMap: (id: number) => invoke<ImpactShown>("impact_map", { id }),
  /** Asks the item's agent to map its change; `update`: again, after new commits. */
  mapImpact: (id: number, update: boolean) => invoke<void>("map_impact", { id, update }),
  /** The file as committed at `rev`. */
  fileAt: (id: number, rev: string, path: string) => invoke<string>("file_at", { id, rev, path }),
  agentWorktrees: (id: number) => invoke<AgentWorktree[]>("agent_worktrees", { id }),
  /** `force`: although that loses its `losses` (the user saw them). */
  removeAgentWorktree: (id: number, worktree: number, force: boolean) =>
    invoke<void>("remove_agent_worktree", { id, worktree, force }),
  /** Makes it a task of its own on its branch; returns the task. */
  agentWorktreeTask: (id: number, worktree: number) => invoke<number>("agent_worktree_task", { id, worktree }),
  markDone: (id: number) => invoke<Cleanup>("mark_done", { id }),
  keepItem: (id: number) => invoke<void>("keep_item", { id }),
  discardLosses: (id: number) => invoke<string[]>("discard_losses", { id }),
  /** Cleans up the item although that loses what `discardLosses` listed (a task is deleted). */
  discardItem: (id: number) => invoke<Cleanup>("discard_item", { id }),
  // `loaded`: the file as the editor got it; the save is refused if it changed on disk since.
  saveFile: (id: number, path: string, content: string, loaded: string) => invoke<void>("save_file", { id, path, content, loaded }),
  selfRssKib: () => invoke<number | null>("self_rss_kib"),
};
