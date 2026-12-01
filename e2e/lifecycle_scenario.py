# Copyright contributors to Ariekei.
# SPDX-License-Identifier: Apache-2.0

"""E2E: a work item's life, from an issue to cleanup, against a fake GitHub.

GitHub is e2e/fake_gh.py (ARIEKEI_GH); the "GitHub" repo is a local git repo reached
through insteadOf. Covers: an assigned issue in the Inbox, Start working (branch
issue-<N>-<slug> from main, push set up), Done refused while a commit is unpushed and while
a file is uncommitted, git push → no PR opened, a PR opened for the branch → the item becomes the PR,
the PR merged → automatic cleanup (worktree, branch, agent, item); and an adopted worktree
whose branch follows GitHub's PR head with Update (a push, a rebase; refused when it would drop
a commit of the user's), and that is kept when its PR is merged while it is open: the item asks, Keep until Done keeps it
after the user left it, and Done cleans it up. Also: the rate limit used up (the Inbox says so; a
refresh recovers), a tracked issue deleted on GitHub (polling goes on), CI going from
running to failing without the PR changing, automatic cleanup kept back while a merged PR's
worktree has uncommitted work, and an issue whose branch already has a PR when it is pushed.
An issue not in the Inbox is started from Browse. Commits are made with git directly (no
agent turn).

Run it with `python3 e2e/run.py <test-app> lifecycle` (see run.py), which sets the environment.
"""

import json
import os
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from check import check, contains, equal, eventually  # noqa: E402
from ui import open_inbox, select_row  # noqa: E402
from wd import Session  # noqa: E402

app, work = sys.argv[1:3]
gh_dir = os.path.join(work, "gh")
os.makedirs(gh_dir, exist_ok=True)
GITHUB = "git@github.com:owner/proj.git"


def git(cwd, *args):
    return subprocess.run(["git", "-C", cwd, *args], check=True, capture_output=True, text=True).stdout.strip()


def commit(cwd, msg, who="t"):
    """A commit by `who`, whose name the fake GitHub takes as their login."""
    git(cwd, "add", "-A")
    git(cwd, "-c", f"user.name={who}", "-c", f"user.email={who}@t", "-c", "commit.gpgsign=false", "commit", "-qm", msg)


upstream, clone = os.path.join(work, "github-proj"), os.path.join(work, "proj")
subprocess.run(["git", "init", "-q", "-b", "main", upstream], check=True)
open(os.path.join(upstream, "a.txt"), "w").write("one\n")
commit(upstream, "init")
git(upstream, "checkout", "-q", "-b", "feature/x")
open(os.path.join(upstream, "x.txt"), "w").write("x\n")
commit(upstream, "feature x")
git(upstream, "checkout", "-q", "main")
# Let pushes to the checked-out "GitHub" repo's main not be refused (we push other branches).
git(upstream, "config", "receive.denyCurrentBranch", "ignore")
subprocess.run(["git", "clone", "-q", "-c", "core.autocrlf=false", upstream, clone], check=True)
git(clone, "config", f"url.{upstream}.insteadOf", GITHUB)
git(clone, "remote", "set-url", "origin", GITHUB)
# The user's own worktree for PR #42 (to be adopted, and kept at cleanup).
mine = os.path.join(work, "my-pr42")
git(clone, "worktree", "add", "-q", "-b", "pr-42", mine, "origin/feature/x")

data_file = os.path.join(gh_dir, "data.json")
json.dump({
    "viewer": "me", "upstream": upstream,
    "prs": [{"number": 42, "title": "Feature x", "author": "me", "head_ref": "feature/x", "base_ref": "main", "state": "OPEN"}],
    "issues": [{"number": 5, "title": "Crash on start", "author": "carol", "body": "It crashes when the config is empty.", "assigned": True},
               {"number": 6, "title": "Old idea", "author": "carol", "assigned": True},
               {"number": 7, "title": "Typo in docs", "author": "carol"}],
}, open(data_file, "w"))


def set_state(number, state):
    set_pr(number, state=state)


def set_pr(number, **fields):
    data = json.load(open(data_file))
    for p in data["prs"]:
        if p["number"] == number:
            p.update(fields)
    json.dump(data, open(data_file, "w"))


def attention(s, number):
    open_inbox(s)
    return s.js("return document.querySelector(`.inbox .row[data-number='${arguments[0]}'] .attention`)?.textContent ?? ''", number)


def refresh(s):
    s.js("document.querySelector(\".inbox header button[aria-label='Refresh from GitHub']\").click()")


def poll_error(s):
    return s.js("return document.querySelector('.poll-error')?.textContent ?? ''")


def writes():
    path = os.path.join(gh_dir, "writes.jsonl")
    return [json.loads(line) for line in open(path)] if os.path.exists(path) else []


def rows(s):
    open_inbox(s)
    return s.js("return [...document.querySelectorAll('.inbox .row')].map(r => r.dataset.number)")


def header_button(s, text):
    s.click(s.wait(".item header .actions button", text=text))


def press_done(s):
    header_button(s, "Done")
    header_button(s, "Clean up")


def wait_gone(s, number, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if str(number) not in (rows(s) or []):
            return
        time.sleep(0.5)
    raise TimeoutError(f"#{number} is still in the Inbox")


s = Session(app)
try:
    s.type(s.wait(".connect form input"), clone)
    s.click(s.wait(".connect form button"))
    s.wait(".inbox .row[data-number='5']", timeout=60)
    print("[inbox]", s.js("return [...document.querySelectorAll('.inbox .section-head')].map(h => h.textContent.trim().replace(/\\s+/g, ' '))"))
    equal("Inbox sections", s.js("return [...document.querySelectorAll('.inbox .section-head')].map(h => h.textContent.trim().replace(/\\s+/g, ' '))"), ["Assigned 2", "My PRs 1"])

    # --- GitHub's rate limit used up: the Inbox says so; a refresh after the reset recovers ---
    limit_flag = os.path.join(gh_dir, "rate-limited")
    open(limit_flag, "w").close()
    refresh(s)
    message = eventually("the rate limit message", lambda: poll_error(s), lambda v: "rate limit" in v)
    print("[rate limit]", " ".join(message.split()))
    contains("the rate limit message says when polling resumes", message, "polls again in 2 min")
    os.remove(limit_flag)
    refresh(s)
    eventually("the message goes once GitHub answers again", lambda: poll_error(s), lambda v: v == "")

    # --- GitHub out of reach: one failed poll is a blip and says nothing; a lasting failure
    # is said, and closing it hides it until GitHub answers again ---
    s.js("""window.__sawPollError = false;
      new MutationObserver(() => { if (document.querySelector('.poll-error')) window.__sawPollError = true; })
        .observe(document.body, { subtree: true, childList: true });""")
    blips = os.path.join(gh_dir, "blips")
    open(blips, "w").write("1")
    eventually("a poll fails once", lambda: open(blips).read(), lambda v: v == "0", timeout=20)
    time.sleep(7)  # two more polls (ARIEKEI_POLL_SECS=3), which get through
    check("one failed poll says nothing", not s.js("return window.__sawPollError"))
    offline = os.path.join(gh_dir, "offline")
    open(offline, "w").close()
    message = eventually("a lasting failure is said", lambda: poll_error(s), lambda v: "i/o timeout" in v)
    print("[offline]", " ".join(message.split()))
    s.js("document.querySelector('[data-hide-poll-error]').click()")
    eventually("closing it hides it", lambda: poll_error(s), lambda v: v == "", timeout=5)
    time.sleep(7)
    check("it stays hidden while GitHub is still out of reach", poll_error(s) == "", poll_error(s))
    os.remove(offline)
    time.sleep(7)
    open(offline, "w").close()
    eventually("after GitHub answered, the next lasting failure is said again", lambda: poll_error(s), lambda v: "i/o timeout" in v)
    os.remove(offline)
    eventually("and goes once GitHub answers", lambda: poll_error(s), lambda v: v == "")

    # --- a tracked issue disappears from GitHub (deleted, transferred): polling goes on ---
    select_row(s, 6)
    s.wait(".item header .title", timeout=30, text="Old idea")
    data = json.load(open(data_file))
    data["issues"] = [i for i in data["issues"] if i["number"] != 6]
    json.dump(data, open(data_file, "w"))
    set_pr(42, title="Feature x, renamed")
    eventually("other items stay current", lambda: s.js("return document.querySelector(\".inbox .row[data-number='42']\")?.title ?? ''"),
               lambda v: v == "Feature x, renamed", timeout=30)
    print("[deleted issue] poll error:", repr(poll_error(s)), "| rows:", rows(s))
    check("a deleted issue does not break polling", poll_error(s) == "" and "6" not in rows(s), poll_error(s))

    # --- CI: a push starts it (running), then it fails; the PR itself does not change ---
    git(upstream, "checkout", "-q", "feature/x")
    open(os.path.join(upstream, "x.txt"), "a").write("more\n")
    commit(upstream, "more x")
    git(upstream, "checkout", "-q", "main")
    set_pr(42, ci="PENDING")
    eventually("CI shows as running", lambda: s.js("return !!document.querySelector(\".inbox .row[data-number='42'] [data-ci='pending']\")"), lambda v: v, timeout=30)
    set_pr(42, ci="FAILURE", failing="unit-tests")
    eventually("CI failing shows without the PR changing", lambda: attention(s, 42), lambda v: v == "CI failing", timeout=30)
    print("[ci] #42:", attention(s, 42))
    set_pr(42, ci="SUCCESS", failing=None)

    # --- the issue ---
    select_row(s, 5)
    s.wait(".item header .title", timeout=30, text="Crash on start")
    s.wait(".overview .meta", timeout=30)
    print("[issue] overview:", s.js("return document.querySelector('.overview .meta').innerText.replace(/\\n+/g, ' ')"),
          "| tabs:", s.js("return [...document.querySelectorAll('.item [role=tab]')].map(b => b.textContent.trim())"))
    header_button(s, "Start working")
    s.wait(".terminal", timeout=120)
    wt = os.path.join(work, "proj_issue5")
    branch = git(wt, "rev-parse", "--abbrev-ref", "HEAD")
    print("[start] worktree:", os.path.isdir(wt), "| branch:", branch, "| from main:", git(wt, "rev-parse", "HEAD") == git(clone, "rev-parse", "origin/main"),
          "| push to:", git(clone, "config", f"branch.{branch}.remote"))
    check("Start working makes a worktree on a branch from main", os.path.isdir(wt) and branch == "issue-5-crash-on-start" and git(wt, "rev-parse", "HEAD") == git(clone, "rev-parse", "origin/main"), branch)

    # The folder name in the header copies the worktree's path to the system clipboard (through
    # the clipboard plugin: WebKitGTK's own API refused a click that first focused the window,
    # which this click, run as script, cannot reproduce).
    s.click(s.wait(".item header [data-worktree]"))
    s.wait(".item header [data-worktree]", timeout=10, text="Copied")
    copied = s.clipboard()
    print("[copy] clipboard:", copied, "| error:", s.js("return document.querySelector('.item [data-error]')?.textContent.trim() ?? null"))
    check("clicking the folder name copies the worktree's path", os.path.realpath(copied) == os.path.realpath(wt), copied)

    # The fix (made directly with git, as the user "me"), not pushed yet: Done must refuse.
    open(os.path.join(wt, "a.txt"), "a").write("fixed\n")
    commit(wt, "Fix the crash on start", who="me")
    open(os.path.join(wt, "notes.txt"), "w").write("todo\n")
    press_done(s)
    s.wait("[data-blocked]", timeout=30)
    print("[done] refused:", s.js("return [...document.querySelectorAll('[data-blocked] li')].map(l => l.textContent)"),
          "| worktree still there:", os.path.isdir(wt))
    blocked = s.js("return [...document.querySelectorAll('[data-blocked] li')].map(l => l.textContent)")
    check("Done refuses while work would be lost", len(blocked) == 2 and os.path.isdir(wt), blocked)
    # Discard is offered there, for any item: it lists what it would lose and asks first.
    # (Cancelled: the issue goes on below.)
    s.click(s.wait("[data-discard-blocked]"))
    s.wait("[data-losses] li", timeout=30)
    losses = s.js("return [...document.querySelectorAll('[data-losses] li')].map(l => l.textContent)")
    confirm = s.text(s.wait("[data-confirm-discard]"))
    print("[discard] would lose:", losses, "| asks:", " ".join(confirm.split()))
    check("Discard says what it would lose, and asks", len(losses) == 2 and "Discard" in confirm, losses)
    s.click(s.wait("[data-confirm-discard] [data-cancel]"))
    s.wait("[data-blocked]", timeout=10)
    check("cancelled, nothing is gone", os.path.isdir(wt) and os.path.exists(os.path.join(wt, "notes.txt")))
    os.remove(os.path.join(wt, "notes.txt"))

    s.js("document.querySelector('[data-tab=review]').click()")
    s.wait(".review .marker", timeout=30)
    print("[review]", " ".join(s.js("return document.querySelector('.review .marker').textContent").split()),
          "| submit to GitHub offered:", s.js("return !!document.querySelector('.review [data-open-submit]')"))

    # Push: Ariekei opens no PR. Once one is opened for the branch, the item becomes it.
    git(wt, "push", "-q")
    time.sleep(8)  # a few polls (ARIEKEI_POLL_SECS=3)
    created = [w for w in writes() if w.get("post", "").endswith("/pulls")]
    print("[push] PR requests:", len(created), "| inbox:", rows(s))
    check("a push opens no PR", not created and "5" in (rows(s) or []), created)
    data = json.load(open(data_file))
    data["prs"].append({"number": 100, "title": "Fix the crash on start", "author": "me", "head_ref": branch, "base_ref": "main", "state": "OPEN", "draft": True})
    json.dump(data, open(data_file, "w"))
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline and "100" not in (rows(s) or []):
        time.sleep(0.5)
    print("[push] inbox now:", rows(s), "| sections:", s.js("return [...document.querySelectorAll('.inbox .section-head')].map(h => h.textContent.trim().replace(/\\s+/g, ' '))"))
    s.wait(".item header .meta", timeout=20, text="from issue #5")
    print("[push] header:", s.js("return document.querySelector('.item header').innerText.replace(/\\n+/g, ' | ')"))
    contains("the item became the PR", s.js("return document.querySelector('.item header .title').textContent"), "#100")
    time.sleep(7)  # later polls still find issue #5 open and assigned
    check("the issue is not listed again while its PR is open", "5" not in (rows(s) or []), rows(s))

    # Another item is shown while the PR is merged.
    select_row(s, 42)
    s.wait(".item header .title", timeout=30, text="#42")

    # Merged on GitHub while the worktree has uncommitted work: kept, and the Inbox says why.
    open(os.path.join(wt, "scratch.txt"), "w").write("not committed\n")
    set_state(100, "MERGED")
    eventually("a merged PR with uncommitted work is kept", lambda: attention(s, 100), lambda v: v == "Cleanup blocked", timeout=30)
    print("[merged, blocked]", attention(s, 100), "| worktree kept:", os.path.isdir(wt))
    check("cleanup never loses uncommitted work", os.path.isdir(wt) and os.path.exists(os.path.join(wt, "scratch.txt")))
    # Once the work is gone, the next poll cleans up on its own.
    os.remove(os.path.join(wt, "scratch.txt"))
    wait_gone(s, 100)
    time.sleep(1)
    branch_left = subprocess.run(["git", "-C", clone, "show-ref", "--verify", "--quiet", f"refs/heads/{branch}"]).returncode == 0
    print("[merged] worktree removed:", not os.path.exists(wt), "| branch deleted:", not branch_left,
          "| agent processes left:", subprocess.run(["pgrep", "-f", "proj_issue5"], capture_output=True, text=True).stdout.split() if shutil.which("pgrep") else "n/a")
    check("merging cleans up the worktree and the branch", not os.path.exists(wt) and not branch_left)

    # --- an issue whose branch already has a PR when it is pushed ---
    # Not in the Inbox: Start working in Browse adds it, opens it and starts its agent.
    check("an unassigned issue is not in the Inbox", "7" not in (rows(s) or []), rows(s))
    s.js("document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }))")
    s.wait("[data-browse]", timeout=10)
    s.js("document.querySelector(\"[data-browse-kind] [data-value='issue']\").click()")
    s.click(s.wait("[data-browse-hit='7'] [data-browse-start]", timeout=20))
    s.wait(".item header .title", timeout=30, text="Typo in docs")
    s.wait(".terminal", timeout=120)
    wt7 = os.path.join(work, "proj_issue7")
    check("Start working in Browse closes it and starts the agent in a worktree",
          not s.find("[data-browse]") and os.path.isdir(wt7) and "7" in (rows(s) or []))
    branch7 = git(wt7, "rev-parse", "--abbrev-ref", "HEAD")
    data = json.load(open(data_file))
    data["prs"].append({"number": 130, "title": "Fix the typo", "author": "me", "head_ref": branch7, "base_ref": "main", "state": "OPEN"})
    json.dump(data, open(data_file, "w"))
    open(os.path.join(wt7, "a.txt"), "a").write("typo fixed\n")
    commit(wt7, "Fix the typo", who="me")
    posts_before = len([w for w in writes() if w.get("post", "").endswith("/pulls")])
    git(wt7, "push", "-q")
    s.wait(".item header .meta", timeout=30, text="from issue #7")
    listed = rows(s)
    posts = len([w for w in writes() if w.get("post", "").endswith("/pulls")])
    print("[existing PR] header:", s.js("return document.querySelector('.item header .title').textContent"), "| rows:", listed, "| new PR requests:", posts - posts_before)
    contains("the issue became the existing PR", s.js("return document.querySelector('.item header .title').textContent"), "#130")
    check("no PR is opened when the branch has one", posts == posts_before)
    equal("the PR is listed once", listed.count("130"), 1)

    # --- an adopted worktree: kept when its PR is merged ---
    select_row(s, 42)
    s.wait(".item header .title", timeout=30, text="Feature x")
    header_button(s, "Start working")
    s.wait(".item [data-notice]", timeout=60)
    print("[adopt]", s.js("return document.querySelector('.item [data-notice]').textContent"))
    contains("an existing worktree is adopted", s.js("return document.querySelector('.item [data-notice]').textContent"), "existing worktree")

    # GitHub's PR head moved on since the user's checkout (the "more x" push): Update
    # fast-forwards pr-42.
    github_head = lambda: git(upstream, "rev-parse", "feature/x")
    here = lambda: git(mine, "rev-parse", "HEAD")
    git(upstream, "update-ref", "refs/pull/42/head", "feature/x")
    print("[update] bar:", s.text(s.wait(".item [data-update]", timeout=30)).strip())
    s.click(s.wait(".item [data-update-branch]"))
    eventually("Update brings the branch to GitHub's head", here, lambda v: v == github_head(), timeout=30)
    s.wait_js("return !document.querySelector('.item [data-update]')", timeout=30)

    def rebase_pr(what):
        """The author rebases the PR onto a main that got `what`, and force-pushes."""
        open(os.path.join(upstream, f"{what}.txt"), "w").write(f"{what}\n")
        commit(upstream, what, who="carol")
        git(upstream, "checkout", "-q", "feature/x")
        git(upstream, "-c", "user.name=me", "-c", "user.email=me@t", "rebase", "-q", "main")
        git(upstream, "checkout", "-q", "main")
        git(upstream, "update-ref", "refs/pull/42/head", "feature/x")
    def update_finds_rewritten():
        """The PR head is new to the clone: the first Update only fetches it, then the bar says
        the history was rewritten."""
        s.wait(".item [data-update='new']", timeout=30)
        before = here()
        s.click(s.wait(".item [data-update-branch]"))
        text = s.text(s.wait(".item [data-update='rewritten']", timeout=30))
        equal("the first Update leaves the branch", here(), before)
        return text
    # Rebased by the author: the bar says the history was rewritten, and Update takes it.
    rebase_pr("docs")
    rewritten = update_finds_rewritten()
    contains("the bar says the history was rewritten", rewritten, "history was rewritten")
    s.click(s.wait(".item [data-update-branch]"))
    eventually("Update takes the rebased PR", here, lambda v: v == github_head(), timeout=30)
    # With a commit of the user's own that GitHub lacks, Update refuses and names it.
    open(os.path.join(mine, "mine.txt"), "w").write("mine\n")
    commit(mine, "mine, not pushed")
    rebase_pr("more-docs")
    update_finds_rewritten()
    before = here()
    s.click(s.wait(".item [data-update-branch]"))
    refused = s.text(s.wait(".item [data-error]", timeout=30))
    print("[update] refused:", refused.strip())
    contains("Update names the commit it would drop", refused, "mine, not pushed")
    equal("and leaves the branch", here(), before)
    s.click(s.wait(".item [data-error] [aria-label=Dismiss]"))
    git(mine, "reset", "-q", "--hard", "HEAD~1")

    # Merged while the user has it open: not cleaned up behind their back, the item asks.
    set_state(42, "MERGED")
    s.wait(".item [data-finished='merged']", timeout=30)
    time.sleep(4)  # another poll
    check("a merged PR open in the window waits for the user", "42" in (rows(s) or []) and os.path.isdir(mine), rows(s))
    # Kept: it stays after the user left it, until Done.
    s.click(s.wait(".item [data-keep]"))
    eventually("kept, the bar goes", lambda: bool(s.find(".item [data-finished]")), lambda v: not v, timeout=20)
    select_row(s, 130)
    s.wait(".item header .title", timeout=30, text="#130")
    time.sleep(7)  # two polls
    check("a kept item is not cleaned up", "42" in (rows(s) or []), rows(s))
    select_row(s, 42)
    s.wait(".item header .title", timeout=30, text="Feature x")
    press_done(s)
    wait_gone(s, 42)
    print("[merged] adopted worktree kept:", os.path.isdir(mine), "| its branch kept:",
          subprocess.run(["git", "-C", clone, "show-ref", "--verify", "--quiet", "refs/heads/pr-42"]).returncode == 0)
    check("an adopted worktree is kept", os.path.isdir(mine))
finally:
    s.quit()
