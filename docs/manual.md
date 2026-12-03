# Ariekei user manual

Ariekei is a review workbench for coding agents. You pick a GitHub pull request, issue or task;
Ariekei gives it its own git worktree and its own Claude Code session; the agent writes the
code and you review it in Ariekei. The Inbox tells you which item needs you next.

Contents:

1. [Before you start](#1-before-you-start)
2. [Connecting a repository](#2-connecting-a-repository)
3. [The window at a glance](#3-the-window-at-a-glance)
4. [The Inbox](#4-the-inbox)
5. [Work items](#5-work-items)
6. [Working with the agent](#6-working-with-the-agent)
7. [Reviewing changes](#7-reviewing-changes)
8. [Comments and GitHub reviews](#8-comments-and-github-reviews)
9. [Issues: from issue to PR](#9-issues-from-issue-to-pr)
10. [Tasks: work without a PR or issue](#10-tasks-work-without-a-pr-or-issue)
11. [Finishing and cleanup](#11-finishing-and-cleanup)
12. [Notifications](#12-notifications)
13. [Several repositories and windows](#13-several-repositories-and-windows)
14. [Keyboard shortcuts](#14-keyboard-shortcuts)
15. [Colours and symbols](#15-colours-and-symbols)
16. [Where your data lives](#16-where-your-data-lives)
17. [Troubleshooting and limits](#17-troubleshooting-and-limits)

---

## 1. Before you start

You need:

- `git`, on your `PATH`
- the GitHub CLI `gh`, logged in (`gh auth login`). Ariekei uses your `gh` login for all
  GitHub access; it has no login of its own.
- Claude Code (`claude`), on your `PATH` or where its installer or Homebrew puts it
  (`~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`); set
  `ARIEKEI_CLAUDE=/path/to/claude` to use another one. Ariekei runs your installed `claude`,
  unmodified, with your own settings and plan.

You also need a local clone of the repository you want to work on, with a GitHub remote.

## 2. Connecting a repository

On first start, Ariekei shows **Connect a repository**:

- **Choose folder…** opens a folder picker, or type a path into the field and press
  **Connect**. Any folder inside the clone works, including one of its worktrees; Ariekei finds
  the main checkout.
- Ariekei finds the GitHub repository from the clone's remotes: `origin`, else `upstream`,
  else any GitHub remote.
- **Connected before** lists repositories you connected earlier. Click one to show it in this
  window. If it is already open in another window, **Switch to window** brings that window to
  the front instead.

Each window shows one repository, and a repository is shown in at most one window at a time.

## 3. The window at a glance

- **Left: the Inbox.** Your work items, by section and by what needs you. Collapse and expand
  it with **Ctrl+B** (Cmd+B on macOS) or the sidebar button in its header. Collapsed, it shows
  a column of coloured pips, one per item that needs attention, most urgent first.
- **Right: the selected work item**, with a header (title, state, actions) and the tabs
  **Overview**, **Comments**, **Review** and **Terminal**.
- **Notices** appear in the bottom right corner for events on other items while Ariekei is in
  front (see [Notifications](#12-notifications)).

Light and dark mode follow your system setting. Below a 1200 px wide window, the Inbox steps
aside by itself once the review's file panel opens, and stays aside until you bring it back
with **Ctrl+B** or its button.

With no item selected, the work area says how many items want your attention and lists the
first five (most urgent first); click one to open it.

## 4. The Inbox

### Sections

Each item is listed once, in the first section that fits:

| Section | What is in it |
|---|---|
| **Starred** | Items you starred, whatever else they are |
| **Tasks** | Your tasks (T1, T2, …) |
| **Assigned** | Pull requests and issues assigned to you |
| **Approved** | Your open pull requests that are approved |
| **Review requested** | Pull requests that request your review |
| **My PRs** | Your other open pull requests |
| **Reviewed** | Pull requests you reviewed |
| **Open** | Pull requests and issues you added yourself (with **Browse**) |

Empty sections are left out. Click a section's title to fold or unfold it.
While you scroll, the title of the section you are in stays at the top.

An issue you started working on stays in the Inbox even if it is unassigned later. A pull
request you opened stays, too, e.g. after the review request is gone because you reviewed it.

### What a row shows

- A **status dot** for the item's agent, if it has one (see [Colours and symbols](#15-colours-and-symbols)).
- The number and title. A violet diamond after the title means new reviews or comments since
  you last opened the item.
- A second line: `issue` for an issue, the author (not in My PRs, Approved and Tasks), `from #N`
  for a PR that came from an issue, CI state (✓ passing, ✗ failing, a hollow diamond while it
  runs), `draft`, `closed`, the review decision (in Approved: `ready to merge`, unless it is a
  draft or CI is failing or still running), a bold violet reply arrow with the number of
  things [waiting for your reply](#waiting-for-your-reply), the number of
  unresolved review threads, and the **attention reason** on the right. A task says
  `task · <branch>`.
- On hover or focus: the **star**, and **Remove** (a tray icon) on items you added yourself
  that have no worktree. Starred items are listed under Starred, so rows don't repeat the
  star.

### Starring

Click the star on a row (it shows on hover), or the one after the title in the item's header,
to keep an item at the top of the Inbox under **Starred**. Click it again to unstar it.

### Order

Within a section, items are ordered by their most urgent reason, then by last update:

1. **Agent needs you**: the agent is waiting for your permission.
2. **Cleanup blocked** (a finished item that cannot be cleaned up without losing work),
   **Needs reply** (someone waits for your reply) and **CI failing**. When someone waits for
   your reply on a PR whose CI fails too, the row says **Needs reply**; the red ✗ still shows
   the CI.
3. **New activity** (new reviews or comments).
4. **Ready for review**: the agent finished a turn and you haven't opened the item's Review tab
   since.
5. **Agent working**.
6. Everything else.
7. Finished (merged or closed) items, last.

### Refreshing

The Inbox polls GitHub every 60 seconds. The **↻** button in the Inbox header refreshes now;
its arrow turns until GitHub has answered. Polling is designed to be cheap on GitHub's API
budget; if the budget is used up anyway, the Inbox says so and waits for GitHub's reset. If
refreshing fails, a "Could not refresh from GitHub" line shows the error: when the ↻ you
pressed failed, or the next poll failed too (a single failed poll, such as a connection that
timed out, says nothing; the next one usually gets through). Its **×** hides it until GitHub
answers again. Each search reads up to
1000 pull requests (and 500 issues); an item past that stays in the Inbox as it was. After
`gh auth switch`, the Inbox follows the new login from the next ↻ (or within ten minutes).

### Browse: adding PRs and issues

**Browse** lists the repository's **open** pull requests and issues, so you can start working
on any of them, or add it to the Inbox. Open it with **Ctrl+K** (Cmd+K on macOS) or the **Browse PRs and issues…**
field at the top of the Inbox.

- Switch between **Pull requests** and **Issues** at the top.
- Search with GitHub's search syntax: words, `#123`, `author:name`, `label:bug`, and so on.
  Without a search, the 50 most recently updated are listed.
- **Start working** adds an item to the Inbox's **Open** section, opens it and does what its
  own **Start working** does: Browse closes, and you are at its agent in its worktree.
- **Add** only adds it to **Open**, e.g. a PR to review without a worktree. Browse stays open,
  so you can add several.
- An item already in the Inbox is marked `In Inbox`. On the row under the pointer or the
  keyboard cursor, **Open** shows it and, for one you added, **Remove** takes it out again.
- **↑** / **↓** move through the list, **Enter** starts working on the item (or opens it, when
  it is already in the Inbox), **Esc** closes Browse.

## 5. Work items

A work item is a pull request, an issue or a task. Selecting it shows its header and tabs.

### The header

- Kind, number and title, and the star.
- A meta line: kind, `from issue #N`, author, CI
  state, review decision, unresolved threads, for a task its branch, the worktree's folder name
  (once there is one; the full path is its tooltip, and a click copies it) and, at the right
  end, the agent's status.
- Actions:
  - **Start working** creates (or reuses) a worktree and starts the agent in it. Shown when
    the item has no worktree yet.
  - **Done** cleans the item up (see [Finishing and cleanup](#11-finishing-and-cleanup)).
  - **Discard** (on a task, and on any item whose cleanup was refused) cleans it up even if
    work would be lost, after showing what.
- Notes like "Created the worktree …" go away by themselves after a few seconds.
- **Send PR feedback to agent** (on the tab bar, for PRs with an agent) sends the PR's current
  review threads, review summaries and failing checks to the agent as a message.

### Tabs

| Tab | Content |
|---|---|
| **Overview** | State, branches (`author wants to merge head into base`), labels, description, reviewers, checks (click a check to open it), the discussion and a link to GitHub. For a task: what to look into. |
| **Comments** | Review threads, unresolved first and the latest commented first, with their diff snippet; the conversation; reply, resolve and comment. Not shown for tasks. |
| **Impact** | The agent's map of how the change affects the rest of the code, with the code of every place it names (see [The impact map](#the-impact-map)). Shown where Review is. |
| **Review** | The diff review (see [Reviewing changes](#7-reviewing-changes)). For PRs, and for issues and tasks once they have a worktree. |
| **Terminal** | The agent, running in the item's worktree. Only with a worktree. |

An item opens on the tab you left it on. The first time you open it, it opens on the tab that
deals with why it needs you: agent needs you → Terminal, new activity → Comments, ready for
review → Review, CI failing or cleanup blocked → Overview. A new task opens on its Terminal.

Each item remembers its tab, review scope, selected file, draft comments (yours and the
agent's) and the place picked in its impact map, so you can switch between items freely.

An item shows at once what Ariekei loaded before: Overview and Comments show the PR or issue as
GitHub last gave it, and replace that by themselves once GitHub answers (and after every poll).
If GitHub does not answer, a bar says so above what was loaded before.
The Review shows what your clone has, and asks GitHub in the background (see
[the review bar](#7-reviewing-changes)).

### Starting work on a pull request

**Start working** on a PR creates `../<clone>_pr<N>` next to your clone, on the PR's branch and
tracking the PR head, so a plain `git push` in the worktree updates the PR. For PRs from forks,
the fork's remote is added the way `gh pr checkout` does it. If the fork was deleted, the
worktree gets the PR's commits (GitHub's copy of the PR head) on a local branch `pr-<N>`;
nothing can be pushed to such a PR, and Ariekei says so.

If a worktree with the PR's branch (or `pr-<N>`, or a branch tracking the PR head) already
exists, Ariekei reuses it, even your clone's own checkout (unless it is on the PR's base
branch): git checks a branch out in one place only, so the agent works where the branch is.
A reused branch is fast-forwarded to the PR head; if it has commits of its own it is left as it
is and Ariekei tells you. See [Your own checkout](#your-own-checkout) for what changes then.

When the PR on GitHub has commits the worktree's branch lacks (someone pushed to it), a bar
says so, with **Update `<branch>`**: it fetches the PR head and fast-forwards the branch. If
the author rewrote the PR's history (rebased or force-pushed it), the bar says so, and Update
replaces the branch with GitHub's version, but only when that drops no commit GitHub does not
have; otherwise it lists them and leaves the branch as it is. (When only Update's fetch finds
the history rewritten, it changes nothing yet: the bar says so, and you press Update again.) Uncommitted changes stay, or git refuses. Commits
of your own that are not pushed yet bring no bar, and neither does a branch rewritten here
(e.g. rebased by the agent) while GitHub has nothing it did not have before: its reflog says
it had GitHub's head, so the rewrite is for pushing.

On a PR you reviewed (the **Reviewed** section), Ariekei does not wait for you: after each
poll it pulls what was pushed to the PR into the worktree's branch, most likely the fixes for
your review, a rebased version too. Not while its agent is in the middle of a turn, and not
when that would drop commits GitHub does not have; then the bar stays.

You do not need a worktree to review someone else's PR: its Review tab fetches the PR head
read-only (the first time, and whenever the PR has new commits), and works on that.

## 6. Working with the agent

### The Terminal tab

The Terminal tab is your installed `claude`, running in the item's worktree. Everything you
know from Claude Code works there, including slash commands. Keys typed in the terminal belong
to Claude Code, not to Ariekei.

After `/clear` the status follows the new conversation, and it is the one Ariekei resumes from
then on (Done deletes both). A conversation you pick with `/resume` is followed while the
terminal runs, but the item keeps its own one to resume.

The first time Claude Code sees a repository, it asks whether to trust it, with "No, exit"
preselected. Choose to trust it to continue.

### Context the agent gets

A new conversation starts with the item as context:

- **PR:** the description, unresolved review threads with file and line, review summaries, and
  failing checks with the failing part of the Actions job log.
- **Issue:** the issue's text and comments.
- **Task:** its title and notes, and the branch it works on.
- **A PR or issue a task's agent opened:** also the task's title, notes and conversation up to
  then (see [PRs and issues from a task](#prs-and-issues-from-a-task)).
- **Someone else's PR:** also that you are reviewing it, that it drafts review comments into
  Ariekei (see [Drafts from the agent](#drafts-from-the-agent)), and that its map of the change
  is in the Impact tab.

The agent runs with Ariekei's own tools (an MCP server named `ariekei`, allowed without asking)
and none of your MCP servers. The agent then waits for your instructions, except on a PR
someone else wrote: there a new conversation starts by mapping the change (see
[The impact map](#the-impact-map)). The context is fixed at the conversation's first
request; use **Send PR feedback to agent** to give it the PR's current state later.

You can also send the agent review comments and questions about code from the Review tab (see
[Asking the agent about code](#asking-the-agent-about-code)).

### Agent status

The status dot and label come from Claude Code's hooks:

| Status | Meaning |
|---|---|
| Starting | Claude Code is starting |
| Ready | Waiting for your instructions |
| Working | In the middle of a turn |
| Waiting for permission | Asks to run something, asks you a question or to approve its plan; answer in the Terminal |
| Finished | Finished its turn |
| Error | Stopped with an error |
| Stopped | Not running (it resumes when you open the item) |

While the agent waits for permission, a strip under the header shows what it asks to run, with
**Answer in Terminal** if you are on another tab. In a narrow window a long command wraps onto
a second line.

Claude Code tells Ariekei nothing when you end a turn yourself (Esc, or No at a permission
prompt), so Ariekei watches the terminal too: once you answer a permission prompt the agent is
working again (until the command is done), and a working agent whose terminal has shown nothing
new for 30 seconds is ready again (while Claude Code works it keeps redrawing its spinner).

When the agent exits by itself (it crashed, could not start, or you typed `/exit`), its terminal
says so above its last output and takes no keys; **Start again** resumes the conversation. A
crash also brings a notice when you are not looking at the item.

### Worktrees the agent makes

Agents sometimes make worktrees of their own, to try something aside or run a test against
another version: a `git worktree add` of their own, Claude Code's worktrees (`EnterWorktree`,
a subagent with `isolation: worktree`, both under `.claude/worktrees/` in the agent's
worktree). Ariekei notices one after the tool call that made it, and lists it on the item under
the header, **The agent made a worktree**: its folder (a click copies the full path), its branch,
and what removing it would lose (uncommitted changes, commits not on GitHub) or "nothing
unsaved".

Whose a new worktree is: one inside an agent's own worktree is that agent's, and one elsewhere
is the agent's whose shell command was about worktrees and named it (its folder or branch). The
worktrees a repository had before (when Ariekei started, or first saw an agent of it at work),
and those no agent's command named (e.g. ones you make yourself), are nobody's: Ariekei leaves
them alone.

- **Remove** removes the worktree, and its branch if the agent made that too (a branch that was
  there before stays), after you confirm. If that would lose work, the confirmation says so in
  red, and removing it then loses it. Refused while the agent is in the middle of a turn: it
  may work there.
- **Make it a task** makes it a task of its own, on its branch, and opens it; the task works
  in that worktree and cleans it up like one Ariekei made. Not with a detached HEAD: check out
  a branch there first.

Cleaning up the item cleans up its agent's worktrees with it, under the same rules (see
[Finishing and cleanup](#11-finishing-and-cleanup)); discarding a task discards them too. A
worktree the agent removed itself (Claude Code removes its own when they hold nothing) leaves
the list. Claude Code locks the worktrees it makes and leaves the lock behind when it exits:
once that Claude Code is gone, Ariekei lifts such a lock to remove the worktree. Any other lock
is yours, and refuses.

### Switching items and restarting

Terminals keep running while you look at other items. A terminal nobody looks at whose agent
has been waiting for 45 minutes is closed, unless the agent still runs processes of its own
(e.g. shells it started in the background, which would end with it); opening the item again
resumes the conversation. Restarting Ariekei does the same: conversations continue where they
were.

Quitting Ariekei (closing its last window, or Quit from the app menu) ends every agent, and
with it what the agents run in the background, such as dev servers or watchers; resuming does
not start those again. So when an agent is in the middle of a turn or runs background
processes, Ariekei asks first: **Quit Ariekei?** names each such agent, its worktree (the
folder, then where it is) and each background command with its PID. **Cancel** (or Esc)
keeps everything running; **Quit anyway** quits.

## 7. Reviewing changes

The Review tab shows what changed, and collects comments for GitHub or the agent.

### The review bar

One row above the diff:

- The **scope** menu: **All changes vs `<base>`** (from the merge base to the head, like
  GitHub's Files tab), or **a single commit**, to review a change in small steps. Each commit
  shows how many files it changes. **↑** / **↓**, **Enter** and **Esc** work in the menu.
  The review opens on what your clone has, then checks GitHub in the background: for the PR
  head when a poll saw new commits, and for the base branch at most every 10 minutes. When that
  brings something new, a bar says **The PR has new commits on GitHub** or **`<base>` moved on
  GitHub**, and the diff stays as it is until you press its **Reload** (or **↻ Reload**, which
  always fetches both). So a PR rebased onto a newer base, or retargeted to another branch, shows
  only its own changes, and nothing changes under you while you read.
  If the head has no commit in common with the base, the review says so.
- The head commit and the number of commits, and a warning for uncommitted changes. Hover for
  where the diff comes from: the **Worktree** (includes uncommitted changes) or the **PR head**
  (read-only).
- With the file panel hidden: the current file, its position and buttons for the previous and
  next file.
- **Save file** while you edit the worktree's code.
- **Whitespace** (**w**) and **Unified** (**u**), then **↻ Reload**, the file panel and the
  keyboard shortcuts.

### Files

The file panel lists the scope's files in two orders:

- **Review order** (default): Source (grouped by directory) → Tests → Config & build →
  Generated, lock & vendored (folded). Files marked `linguist-generated` or `linguist-vendored`
  in `.gitattributes` count as generated.
- **Tree**: alphabetical.

Each file has a status letter (added, modified, deleted, …), a `whitespace` label if only
whitespace changed, and a small blue square if you have draft comments on it (a copper circle
when they are all the agent's).

### The diff

- Side-by-side or unified (**u**). Unified is the default when the diff column is narrower than
  880 px. An added or deleted file always shows as one pane.
- Hide or show whitespace changes (**w**).
- Syntax highlighting for any language; unchanged code is collapsed. Code is shown as written
  (no font ligatures, so `->` or `<=` never turn into arrows).
- Long lines are not wrapped: a horizontal scrollbar stays at the bottom of the visible diff
  (one per side, side by side) while the line numbers stay put.
- **n** / **p** jump to the next or previous change. Past a file's last change, **n** goes on
  to the next file's first one, and **p** back to the previous file's last one (files in
  folded groups are skipped). At either end of the scope a note by the change says there is no
  change further on.
- **]** / **[** go to the next or previous file.
- When you review the worktree, the right side is editable: change the code and press
  **Save file**. The diff does not follow the disk by itself: if the file changed there since
  the review loaded it (the agent edited it, say), Save is refused rather than overwriting
  that, and **Reload** shows the file as it is now (your edits are dropped). Saving keeps the
  file's line endings (CRLF too). A file that is not UTF-8 text cannot be edited here.

### Asking the agent about code

Right-click a line, or a selection of lines on either side of the diff, for the code menu
(the ContextMenu key opens it too):

- **Ask agent…** opens a prompt box below the lines (above them, or over the bottom of the
  diff, when there is no room; it never covers them). Type a question or ask for a change and
  press **Send to agent** (Enter; Shift+Enter starts a new line). The agent gets the file, the
  lines, which version they are from (old or new side, the commit, or the working tree with
  unsaved edits), the code itself (up to 80 lines) and your prompt as written. **a** asks
  about the current selection.
- **Comment on lines** (**c**) starts a draft comment, on either side.
- **Copy** copies the code.

After sending, the agent's Terminal opens, where the answer appears; the Review tab keeps your
place. While the agent waits for permission nothing can be sent, since the text would
answer its prompt: the box says so, with **Answer in Terminal**, and you can write the question
meanwhile. While the agent works, it reads the question when its turn ends. If the agent does not
take the question (a dialog open in its Terminal, say), the box stays open with it.

### Commenting

Everything of your review is in the dock under the diff.

1. Select code on the right (new) side of the diff. The dock shows a comment field for those
   lines (**c**, or **Comment on lines** in the code menu, takes you there). To comment on lines
   the PR deletes, select them on the left (old) side, or in a unified diff right-click a
   deleted line: the field says **before the change**, and on GitHub the comment is on the
   diff's left side, as when you comment there.
2. Type your comment and press **Add comment** (Enter). **Esc** drops the selection, also while
   you type. The comment shows in the diff as a card right below its last line, where GitHub
   will show it, and its lines keep a small blue square in the gutter. One on deleted lines is
   in the left pane, or in a unified diff right below the deleted lines, marked **before the
   change** (in the list of drafts: **before**).
3. Each card has **Edit** (Ctrl+Enter saves, Esc cancels), **Ask agent** (when the item has an
   agent) and a trash button.
   Drafts also collect in **Draft comments** in the dock, per item; click one to go to its card.
4. Send them:
   - **Send to agent** (your own PR, an issue or a task, with an agent) delivers all drafts to
     the agent as one message, as feedback on its work. While the agent waits for permission it
     is held back, since the text would answer its prompt. The drafts go once Claude Code has
     taken the message; if it does not (a dialog open in its Terminal, say), they stay and
     Ariekei says so.
   - **Submit to GitHub…** opens a panel above it with an optional **Summary** and the event
     **Comment**, **Approve** or **Request changes** (only **Comment** on your own PR). The
     form counts the line comments and replies. **Submit to GitHub** sends it. The review goes
     on the commit your drafts were written on: if the author pushed meanwhile, the line
     comments still land on the lines you commented on, and GitHub marks those on lines the
     author changed since as outdated (the form says so).
   - Every draft goes onto its lines, never into the review text. When GitHub would not take
     one there, the form lists it under **Not ready for GitHub**, says what to do, and
     **Submit to GitHub** waits until it is fixed:
     - **not on a changed line or within 3 lines of one** (or in a file the PR does not
       change): remove it and comment on the changed lines it is about, or say it in the
       **Summary**;
     - **on uncommitted changes** in the worktree: commit them, or write it again on the PR's
       last commit (pick it in the scope);
     - **on different versions of the PR** (some drafts from before an update, some after):
       write the older ones again on the version the Review tab shows, or ask the agent to move
       them;
     - **no longer part of the PR** (the author force-pushed): bring the review up to the new
       version (**Update** in the bar about GitHub's commits, or **Reload**), then write the
       drafts again where they belong now.

With no drafts, **Review on GitHub…** submits a review with just a summary and event, e.g. an
approval.

### Drafts from the agent

When you review someone else's PR, ask its agent in the Terminal to review it (for example
`/code-review`, or in your own words). It puts each review comment it drafts into Ariekei rather
than only into its answer, and its cards appear in the diff as it goes, beside yours: a copper
**Agent** card, its lines marked with a copper circle in the gutter. Ariekei's reply to each
draft tells the agent when GitHub would not take it as a line comment (outside the diff's hunks,
on another version than its other drafts, or on a commit the PR on GitHub does not have), so it
can move it. If the agent submits the review itself and a draft is in the way, nothing is posted
and it is told which draft and why.

The agent can also answer in a thread another reviewer started (it knows the unresolved threads
from its context, and can list them all). Such a reply shows at the thread's line, its card
saying whose thread it is and how that started (**reply in bob's thread**). It stays in that
thread: it can be edited, asked about or deleted, not moved. It also shows in that thread in
**Comments**, with the same buttons. A reply in a thread whose code changed or went since
(**outdated**, e.g. a line the PR no longer has) shows only there: in the list of drafts under
the diff it says **outdated thread**, and clicking it opens its thread in Comments.

- **Edit** a draft to change it in your words; it is then marked **edited by you**.
- **Ask agent** on a card sends the agent that draft and your prompt (Ctrl+Enter), e.g. "make it
  shorter" or "is this really a bug?". The agent answers in the Terminal and changes the draft
  in place.
- Delete the ones you do not want. **Submit to GitHub…** sends all the drafts left, the agent's
  and yours alike, as your review, the replies in their threads; the form counts them. The
  agent is told which of its drafts went, with its next prompt (or its next use of Ariekei's
  tools, if that comes first), so it no longer counts on them.
- Or ask the agent to submit the review ("submit the review", "approve it with …"). It submits
  every draft the same way, with the summary and verdict you asked for. Posting on GitHub is the
  one thing of Ariekei's it may not do unasked: Claude Code asks you to allow it each time, in
  its Terminal (the bar under the header says so).

A draft on an older version of the file (the author pushed since) says which commit it was
made on. It still goes onto its lines, on that commit; see **Submit to GitHub…** above for what
stops a review instead.

The agent comments on lines the PR deletes too (`side: "old"`, numbered as in the file before
the change), and its replies in threads on deleted lines are on that side; they show as yours
do.

### The impact map

The diff shows what changed; the **Impact** tab shows what that change means for the rest of
the code. The item's agent makes the map in its worktree, where it has the whole repository,
and records it with Ariekei's tools:

- **What changes:** the change for the project as a whole: behaviour before and after, who
  notices it (APIs, protocols, command-line options, configuration, stored data), the modules
  involved, and the real risks.
- **Affected:** code outside the diff that the change reaches: callers and users of what it
  changed, implementations and overrides, code that registers, configures or serializes it, and
  the entry points that lead there.
- **Similar:** code elsewhere that does the same thing (parallel implementations, duplicated
  logic, a helper the change could have used), and whether it needs the same change.
- **Paths:** the way from an entry point to the changed code, a place per step.

An amber warning sign marks an entry worth checking: behaviour may break there, or the change
may have missed the place. Each entry lists its places (file and lines, with the agent's note);
pick one and its code shows on the right: the whole file as committed, the lines marked, also
for files the diff does not touch. Ariekei checks every place the agent names against its
worktree's commit and refuses the ones that are not there, so each one opens where it says.
Right-click code there to ask the agent about it or copy it, as in the diff. A place the change
touches says **in the diff**, with **Show in Review**, which opens the Review tab on that line
(in all changes, unfolding unchanged lines around it if they were folded).

The diff links back: a changed line that entries follow from ends in an **Impact** chip with
their count; clicking it opens them in the Impact tab.

On a PR someone else wrote, the agent maps the change as soon as it starts (Start working), and
the map fills in while it works. On your own work, **Ask agent to map the change** asks for one.
When the head moves on (new commits, or a rebase), a copper bar says the map is of an older
commit, with **Update the map**; **Map again** starts over at any time. Without a worktree
there is no agent, and the tab says so.

## 8. Comments and GitHub reviews

The **Comments** tab shows:

- **Review threads**, unresolved first, and among those the latest commented first (a reply to an
  old thread brings it to the top), each with the file and line, an `outdated` label where it
  applies, the last lines of the diff it refers to, and its comments.
  - **Reply** → **Reply on GitHub**.
  - **Resolve** / **Unresolve** (resolved threads are folded; click to open).
  - **Show in Review** opens the file in the Review tab.
- The **Conversation**: comments and reviews in order.
  - **New comment** → **Comment on GitHub**.

Comments and reviews by others since you last opened the item are labeled `new`, and the heading
counts the threads that have some. With the item open, new ones arrive with each poll; the item
does not show the violet diamond in the Inbox for what is in front of you.

### Waiting for your reply

What someone on GitHub waits for you to answer is labeled `your reply`. Those threads come
first, and the heading counts them. The Inbox row counts them too and says **Needs reply**.
Unlike `new`, opening the item does not clear the label; it stays until you reply or resolve
the thread:

- An unresolved review thread where someone else had the last word, if it is your PR or you
  took part in the thread.
- On your own PR, conversation comments, and reviews with text other than approvals, that
  someone wrote after your last word anywhere on the PR (a comment, a review, a thread
  reply). Those count once in the Inbox.

Bots (CI and coverage reports, review bots) never wait for your reply.

Markdown is rendered by GitHub and sanitized; links open in your system browser.

## 9. Issues: from issue to PR

1. Issues assigned to you appear under **Assigned**; add any other open issue with
   [Browse](#browse-adding-prs-and-issues), or press **Start working** right there. Overview and
   Comments show the issue.
2. **Start working** creates the branch `issue-<N>-<words of the title>` from the default
   branch (as GitHub has it now, also when it was renamed), in `../<clone>_issue<N>`. A plain `git push` creates the branch on your fork (a
   remote pointing at `<you>/<repo>`), or on the base remote when you have no fork. An issue
   of a [private mirror](#a-private-mirror) pushes only to the mirror.
3. The agent gets the issue as context and waits for you. The Review tab works on the worktree
   before anything is pushed.
4. Ariekei opens no PR itself. Open one for the pushed branch, or ask the agent to
   (`gh pr create`). On the next poll the item becomes that PR ("from issue #N") and keeps its
   worktree, agent conversation and view state (also when the PR was merged already, e.g. by
   the agent right after opening it: then it is cleaned up as usual). The issue is not listed again while the PR is
   open; if the PR is closed without merging, the issue comes back.

## 10. Tasks: work without a PR or issue

A task is work that starts with nothing on GitHub, e.g. investigating a bug. It may end as one
or more PRs and issues, or be thrown away. With a [private mirror](#a-private-mirror), a task
belongs to the repository or to the mirror (chosen in the form, or moved later).

### Creating a task

Press **Ctrl+N** (Cmd+N on macOS) or **+** in the Inbox header. The form has:

- a **title**;
- optionally an **existing branch** (see below);
- optionally **what to look into**; the agent gets it as context with the title.

**Start task** (or **Ctrl+Enter** in any field; **Esc** closes the form) creates a branch named
after the title (`Peers drop after restart` → `peers-drop-after-restart`: its ASCII letters and
digits, lowercase, whole words up to 40 characters; `task-<n>` if it has none) from the default
branch, in the folder `../<clone>_<branch>` (set up for `git push` like an issue's), and starts
the agent. If the clone has that branch already (local or on a remote), or the folder exists,
`-2`, `-3`, … is added. Tasks are numbered per repository: T1, T2, …; a number whose
`<clone>_task<n>` folder or `task-<n>` branches (from older versions) are still there is
skipped.

A worktree an agent made itself can also become a task: **Make it a task** on it (see
[Worktrees the agent makes](#worktrees-the-agent-makes)).

### A task on an existing branch

To work on a branch that already exists, e.g. on a fork, with no PR yet, give the task that
branch:

- `owner:branch` (a fork with the repository's name),
- `owner/repo:branch`,
- a GitHub branch URL (`https://github.com/owner/repo/tree/<branch>`), or
- the name of a branch of the repository itself.

Ariekei uses the clone's remote for that repository, or adds one named after the owner (as
`gh pr checkout` does), fetches the branch and checks it out in the task's worktree, tracking
it, so a plain `git push` updates it. The worktree's folder is named after the branch
(`../<clone>_<branch>`, a `/` becomes `-`). Without a title, the task is named after the
branch. If a local branch of that name tracks something else, it is left alone and the worktree
gets a branch named after the title instead. The review compares the branch with the default branch.

A branch that is not on GitHub yet but is in your clone works too (by its name alone, or as
`owner:branch` for where it will go): the task uses your local branch as it is, with no fetch,
and a plain `git push` creates it on that repository later (the agent is told it is local and
pushes only when you ask). Once pushed, a PR opened for it is added to the Inbox. If the
branch is neither on GitHub nor in your clone, no task is created.

If the branch is already checked out, in another worktree or in your clone itself, the task
works there instead of in a new worktree. That includes the default branch: a task on `main`
works in your clone while it is on `main`.

### Your own checkout

When a task or PR works in a checkout that was there before (your clone, or a worktree you
made), it is still yours:

- **Done** and **Discard** only detach it: the checkout, its branch and your uncommitted
  changes stay, and they do not block cleanup.
- If you switch it to another branch, the item says so ("proj is on main now, not on
  feature-y"), and Ariekei sends the agent nothing (Send to agent, PR feedback): its work
  would land on the other branch. Its terminal still takes what you type, so you can tell
  the agent what to do. Switch back (or press **Switch back to `<branch>`** in that banner)
  and it carries on. Or keep the new branch: **Continue on `<new branch>`** makes it the
  item's branch, e.g. one you asked a task's agent to start for the next part of the work (a
  PR opened for it is added to the Inbox), or a rewrite of a PR that you push to it later.
  The PR on GitHub stays as it is until you push there; the Update bar does not offer
  GitHub's older version meanwhile. Ariekei notices when its window gets the
  focus again, or on the next poll. With a detached HEAD, **Switch back** takes commits made
  on it along when they build on the branch, and refuses when they would be left behind;
  **Move `<branch>` here** puts the branch on the checked out commit instead (e.g. a newer
  version of the PR you checked out), unless the branch has commits GitHub does not have.
  The same goes for a worktree Ariekei made. Once the PR is merged or
  closed (or the issue closed), the switch no longer matters: an agent that merges its PR and
  goes back to `main` is simply finished. A rebase or bisect of the item's own branch (by you
  or the agent, e.g. stopped on a conflict) detaches HEAD but does not count as a switch: the
  agent keeps working.

### PRs and issues from a task

Ask the agent to open them when the work is ready. When it runs `gh pr create` or
`gh issue create` (or a GitHub tool that creates a pull request or issue), Ariekei adds the
result to the Inbox. A PR opened for the task's pushed branch some other way (in the browser,
or by the fork's owner) is added on the next poll.

- They are items like any other, in their own sections, and no longer tied to the task: Done,
  cleanup and starring work on them as on any PR or issue.
- Such a PR has no agent until you press **Start working** on it. That gives it an agent of
  its own, in a new worktree, or in the task's when the PR's branch is checked out there
  (both agents then work in the same checkout). The new agent is told how the PR or issue came
  about: the task's title and notes, and what you asked the task's agent and what it answered
  up to when it opened it (its tool calls left out; the oldest messages of a long conversation
  are cut).

### Ending a task

- **Done** cleans the task up like any item (refused if work would be lost) and deletes it.
- **Discard** first lists what would be lost (uncommitted changes, commits not on GitHub),
  in its worktree and in the worktrees its agent made, then, after you confirm, removes them,
  their branches, the agent session and the task. Refused only while the agent is in the middle
  of a turn.

Tasks are never cleaned up automatically: mark one done when you are finished with it.

## 11. Finishing and cleanup

Items are cleaned up:

- **automatically** when GitHub reports the PR merged or closed, or the issue closed (never
  just because a PR dropped out of a search result), or when an item you opened is gone from
  GitHub (deleted, or moved to another repository; a notice says so), and
- **on Done**, at any time, after you confirm (**Clean up**).

Not while you have the item open: then a bar says it was merged or closed and asks. **Clean
up** cleans it up now, **Keep until Done** keeps it (worktree, agent and all) until you press
Done; reopened on GitHub, it is no longer kept. If you just open another item, the next poll
cleans it up.

Cleanup is **refused while anything would be lost**. The reasons are shown on the item, and a
finished item says "Cleanup blocked" in the Inbox:

- uncommitted changes, including untracked files;
- commits, in the worktree or on the branch that goes with it, that are neither on a remote
  branch nor in GitHub's copy of the PR head (for a task: of the PRs for its branch), and that Ariekei never
  fetched from GitHub either. So a squash-merged PR whose branch was deleted is safe, and so is
  the old version of a PR you only reviewed whose author rebased it since, even after
  `git fetch --prune`. So are commits whose changes GitHub has by content: the branch's
  upstream or the PR head already has what they change (e.g. your commits, rebased and pushed
  from another checkout, then merged). A commit of yours that a force-push dropped is not;
- git refusing to remove the worktree (e.g. one you locked with `git worktree lock`);
- the same in a worktree the item's agent made itself (see
  [Worktrees the agent makes](#worktrees-the-agent-makes)), named in the reason.

Commit and push, or discard the changes, then press **Done** again. Or press **Discard…** in
the bar that lists the reasons: after a red confirmation it cleans the item up anyway, deleting
the worktree and branch with that work. A PR or issue is then hidden as after Done (it comes
back if it is reopened or asked for again); a task is deleted.

Cleanup also waits for an agent in the middle of a turn, e.g. one that merged its own PR and
is still wrapping up: the item is cleaned up on the first poll after the turn ends, and
**Done** is refused until then.

Cleanup removes the agent process and its Claude Code session transcripts (also those of
conversations before a `/clear`), the worktrees the agent made itself (and their branches, if it
made those too), the worktree and its branch **if Ariekei created them** (worktrees Ariekei adopted are only detached, and so is one
another item works in too; a local branch Ariekei only reused, such as your `main`, is kept),
Ariekei's ref for the PR head, its context file, and the Inbox entry. Adding the PR or issue
again with Browse brings it back while it is open. It also comes back by itself when it is
reopened, or when there is a new reason for it: your review is requested again, or it is
assigned to you.

Ignored files in the worktree (build output, but also a `.env` or `CLAUDE.local.md`) are
deleted with it. A worktree folder you deleted yourself is fine: Ariekei forgets it, and
**Start working** makes it again.

## 12. Notifications

Ariekei notifies you when:

- an agent waits for permission, finishes a turn or stops with an error;
- a PR's CI starts failing;
- there are new reviews or comments;
- something happens in an item's lifecycle: an issue now follows its PR, a PR for a task's
  branch is added, what was pushed to a PR you reviewed was pulled into its branch, an item is
  gone from GitHub, or an item was cleaned up or kept so no work is lost.

Nothing is shown for the item you are looking at in a focused window, nor CI or activity news
for items that are not in the Inbox (cleaned up or marked done). While an Ariekei window
is in front, notices appear inside the window, in the bottom right corner (above the review's
dock); otherwise they are OS notifications. Each notice names the item and says why in the
Inbox's words (**Agent needs you**, **Ready for review**, **CI failing**, **New activity**,
**Agent error**) with the detail. The newest three are shown; older ones fold into **+N more**.

Click a notice to open its item: on its Terminal when the notice is from the agent (finished,
waiting for permission, stopped with an error), otherwise on the tab that deals with it. **×**
dismisses it. A permission request stays until the agent moves on; the others go after ten
seconds.

## 13. Several repositories and windows

Click the repository name at the top of the Inbox to open the repository menu:

- **Connected repositories**: pick one to show it in this window. One open in another window
  shows "open in another window"; picking it switches to that window. The window button next
  to an entry opens it in a new window.
- **Remove** (on hover or with →, next to an entry): removes the repository from Ariekei after
  you confirm: its Inbox, stars and review drafts go, its idle agents are ended. Nothing on
  disk is touched: the clone, the worktrees Ariekei made (the confirm lists them, to delete
  yourself if you want) and the agents' Claude Code sessions stay. Not offered for a
  repository open in another window, and refused while one of its agents is in a turn. If
  this window showed it, the window goes back to the Connect screen; connecting the clone
  again starts with a fresh Inbox.
- **Connect another repository…**
- **New window** (**Ctrl+Shift+N** / Cmd+Shift+N).

Every open repository is kept up to date, and the windows come back after a restart.

### A private mirror

Some work must not be public yet, e.g. a security fix that is worked on in a private copy of
the repository (a plain copy, not a GitHub fork). Add that copy as a **private mirror** of the
repository, and its issues and PRs are listed in the same Inbox, while their work goes only to
the copy:

- **Add a private mirror of `<repo>`…** in the repository menu takes `owner/name` or the
  repository's GitHub URL. It must be private (a public one is refused). Ariekei uses your
  clone's remote for it, or adds one named after it (`sec-besu`), and installs the pre-push
  guard (below). The menu lists the mirror under its repository; **Remove** there takes its
  items out of the Inbox (the remote, the guard and the worktrees stay).
- Its items are in the Inbox's sections with the others, tagged with a lock and the mirror's
  name; the work item says **private mirror `<name>`**. Their worktrees and branches carry the
  name too (`../<clone>_sec-besu-issue274`, `sec-besu-issue-274-…`), so numbers the two
  repositories share never meet.
- **Browse** and **New task** get a choice between the repository and its mirrors. A task of
  the mirror starts from the mirror's default branch.
- **Pushing.** A mirror's branches push to the mirror (`branch.<name>.pushRemote`, which wins
  over `remote.pushDefault`, e.g. one that names your public fork), so a plain `git push` goes
  there. The **pre-push guard**, a `pre-push` hook Ariekei installs in the clone, refuses to
  push a mirror's branch, or anything from a mirror's worktree, anywhere else, whoever pushes:
  you, your IDE or the agent. After the disclosure, `git push --no-verify` gets past it. If
  the clone has a pre-push hook of its own, it is left alone: Ariekei saves its guard next to
  it as `ariekei-mirror-guard` and says so, for your hook to call.
- **The agent.** A mirror item's agent runs with `GH_REPO` set to the mirror, so its `gh pr
  create` and `gh issue create` go there, and it is told, at every start, to keep the work
  there. Its shell commands that would write elsewhere with `gh` (`-R` or a URL of another
  repository, `gh repo create`, a gist), or get around the guard (`--no-verify`, another
  hooks path), are refused, and it is told why. Reading the public repository stays allowed.
  This check is best effort; the guard and `GH_REPO` do not depend on it.
- **Moving a task.** Work that turns out to be a security matter can move: **Move to
  `<mirror>`** on a task of the repository makes it the mirror's. Its branch and worktree (and
  the worktrees its agent made) are set up as above, and its agent starts again (resuming its
  conversation) with the mirror's setup. If the branch is already on another remote, Ariekei
  says so: moving does not take it back from there.

## 14. Keyboard shortcuts

Press **?** to see them in the app. On macOS, use Cmd instead of Ctrl.

**Anywhere**

| Key | Action |
|---|---|
| Ctrl+N | New task |
| Ctrl+B | Show / hide the Inbox |
| Ctrl+K | Browse open PRs and issues |
| Ctrl+Shift+N | New window |
| ? | Keyboard shortcuts |
| Esc | Close the dialog or overlay |

**In the review**

| Key | Action |
|---|---|
| n / p | Next / previous change, on into the next / previous file |
| ] / [ | Next / previous file |
| u | Unified / side-by-side |
| w | Hide / show whitespace |
| a | Ask the agent about the selection |
| c | Comment on the selection |
| ContextMenu | The code menu (or right-click code) |
| Esc | Drop the selection (comment) |

**In Browse:** ↑ / ↓ move, Enter starts working on the item or opens it, Esc closes.

**In the New task form:** Ctrl+Enter starts the task, Esc closes the form.

**In the Ask agent box:** Enter sends, Shift+Enter starts a new line, Esc closes. **In a draft
card:** Ctrl+Enter saves or sends, Esc cancels.

The single-key shortcuts (`?` and the review's) do nothing while you type in a field, in the
editable diff or in the terminal. The Ctrl shortcuts work everywhere except in the terminal,
where they go to the agent. Every control is reachable with Tab.

## 15. Colours and symbols

Ariekei keeps three sources of state apart by shape and colour:

| Who | Shape | Colour | Examples |
|---|---|---|---|
| The agent | circle | copper | status dot, Terminal tab, waiting strip, **Ask agent…**, **Send to agent** |
| You | square | blue | draft comments and their marks, the star, the selected item and file, focus, **Ready for review** |
| GitHub | diamond, outlined pill | violet | new activity, waiting for your reply (a diamond with a halo), CI and review facts, **Submit to GitHub** |
| News | bar | grey | lifecycle notices |

Red means broken (CI failing, errors, work that would be lost), amber caution or pending (a
running CI check is a hollow amber diamond), green done or passing. Everything else is grey.

**Agent status dot:** nothing is no agent; a dashed ring is starting; a plain ring
is ready; a turning ring with a dot inside is working; a filled ring with a halo is waiting for
permission; a filled ring with a hole is finished; a red disc is an error; a grey ring with a
small square is stopped.

**Notices** are grey cards with the pip of their kind: a copper circle when the agent needs you
(that card is tinted copper too, since it holds the agent up), a blue square when it is ready
for your review, red for CI failing or an agent error, a violet diamond for new GitHub
activity, a grey bar for lifecycle news.

## 16. Where your data lives

- Ariekei's state (work items, stars, view state, drafts, impact maps, the worktrees agents
  made, and each item's conversation as GitHub last gave it) is in an SQLite database `ariekei.db` in the app
  data directory: `~/.local/share/me.lehrner.ariekei` on Linux, `~/Library/Application
  Support/me.lehrner.ariekei` on macOS, `%APPDATA%\me.lehrner.ariekei` on Windows. One Ariekei
  runs on it at a time (`ariekei.lock`, `instance`): starting Ariekei again brings the running
  one's window to the front.
- Also there: the agents' context files (`context/<owner>-<repo>-<item>.md`); the hooks settings
  and MCP config passed to every `claude` Ariekei starts (`claude-hooks.json`,
  `claude-mcp.json`, written at each start); and `running`, the mark of a run that has not
  exited yet (see Troubleshooting).
- Worktrees are created next to your clone (`../<clone>_pr<N>`, `_issue<N>`, and for a task
  `_<its branch>`; a private mirror's `_<mirror>-pr<N>`, `_<mirror>-issue<N>`).
- Branches and Ariekei's refs live in your clone: `refs/ariekei/pull/<N>/head` holds the PR
  head fetched for read-only review (`refs/ariekei/<mirror>/pull/<N>/head` for a mirror's).
- With a [private mirror](#a-private-mirror): the pre-push guard is the clone's
  `.git/hooks/pre-push` (or under `core.hooksPath`); a mirror's branches have
  `branch.<name>.ariekeiMirror` set, and its worktrees an `ariekei-mirror` file in their git
  dir, each naming the repository their pushes may go to.
- Agent conversations are Claude Code's own sessions.

## 17. Troubleshooting and limits

- **"Could not connect"**: the folder is not a git clone, or the clone has no GitHub remote,
  or `gh` is not logged in.
- **"Could not refresh from GitHub"**: check `gh auth status` and your network (an error such
  as `dial tcp …: i/o timeout` means GitHub could not be reached). It goes by itself once a
  poll gets through, and **×** hides it until then. If GitHub's API
  budget is used up, the Inbox says so and waits for the reset. A repository renamed or moved
  to another owner on GitHub is followed by itself, and your clone's remote is pointed at the
  new name (GitHub redirects the old one only until another repository takes it); one that is
  gone (deleted, or you lost access) is named in the error.
- **The agent exits immediately on a new repository**: Claude Code's trust prompt preselects
  "No, exit". Press **Start again** in its terminal and choose to trust the folder.
- **The agent's status never changes from Ready**: Claude Code runs no hooks for it, e.g. with
  `disableAllHooks` in your settings or a policy that allows only managed hooks. The terminal
  works, and a saved conversation is still resumed, but Ariekei cannot tell what the agent does.
- **Done is refused**: read the listed reasons; commit and push or discard the work, then press
  Done again, or **Discard…** to clean up anyway and lose it.
- **Send to agent is greyed out** (in the Ask agent box or under the drafts): the agent is
  waiting for your permission. Answer it in the Terminal first (**Answer in Terminal**). Or
  its checkout is on another branch (see [Your own checkout](#your-own-checkout)): switch it
  back, e.g. with **Switch back to `<branch>`** in the red banner, or keep the new branch
  with **Continue on `<new branch>`**.
- **Ariekei disappeared**: its log says why. Started from the desktop on Linux, the log is in
  the journal (`journalctl --user -t ariekei.desktop`, or the lines of `ariekei.desktop`);
  started from a terminal, it is in that terminal. It names a crash signal ("fatal signal
  SIGSEGV"), a signal that asked it to end ("ended by SIGTERM"), a panic with its backtrace, an
  `exit()` it did not ask for (e.g. the desktop session's display went away), or "quitting"
  with the reason. A signal another process sent names that process ("sent by pid 1234
  (kill)"). On Linux, Ariekei runs under a small watcher process (`ariekei-watch`), whose last
  line says how it ended, even when nothing else could: "Ariekei watcher: Ariekei (pid …) was
  ended by signal 9 (SIGKILL…)" (the kernel out of memory or over a real-time limit,
  systemd-oomd, a Force Quit, a `kill -9`), another signal, or "exited with status …". A run
  that ended without exiting cleanly is also reported when Ariekei starts again. Your agents'
  conversations resume when you open their items again.

  The real-time limit: WebKitGTK before 2.54 runs some of its threads in real time, and Linux
  kills a process whose real-time thread runs too long (200 ms) without pausing. WebKit is
  warned at 80 % of the limit, but takes its threads out of real time only once its main
  thread gets to it, which can be too late. So Ariekei takes them out of real time itself,
  within a second of WebKit making them real time, in Ariekei and its WebKit processes ("took
  ReceiveQueue (…) of Ariekei out of real time" in the log); WebKitGTK 2.54 no longer uses
  real time at all. For that second the warning stays: started from the desktop, Ariekei
  inherits a limit without it, so it sets the limit as WebKit would and logs when a thread
  was warned ("a real-time thread of … ran 160 ms without blocking").
- **A window turned grey**: its page (WebKit runs it in a process of its own) ended, e.g. over
  WebKit's memory limit. Ariekei logs why ("the page of window … ended") and, on Linux 6.15 or
  later, how its process ended ("the page process (pid …) was ended by signal 9 (SIGKILL…)",
  another signal, or "exited with status …"), and loads the page again by itself; the agents
  keep running and their terminals reattach. If it ends again
  within a minute, it is left grey: restart Ariekei (on Linux).

- **The agent lists review comments in its answer instead of drafting them into the Review
  tab**, or the Impact tab stays empty after the agent mapped the change: Claude Code did not
  load Ariekei's MCP server (`claude-mcp.json`), e.g. because of a managed MCP allowlist. `/mcp`
  in its terminal shows whether `ariekei` is connected.

Not supported yet:

- Pending (multi-session) GitHub reviews, suggestions, editing or
  deleting your comments, a markdown preview.
- Choosing the base branch or push remote for an issue's branch.
- Accepting or rejecting single hunks, build/test results next to the diff, and opening a file
  in your editor from the review (planned).
