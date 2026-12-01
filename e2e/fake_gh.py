#!/usr/bin/env -S python3 -I
# Copyright contributors to Ariekei.
# SPDX-License-Identifier: Apache-2.0

"""A stand-in for the `gh` CLI, for E2E tests (point ARIEKEI_GH at this file).

Serves the PRs described in $FAKE_GH_DIR/data.json and appends every write (REST POSTs and
GraphQL mutations) to $FAKE_GH_DIR/writes.jsonl, so a test can check what would have been
sent to GitHub (a DELETE too). Supports only the calls Ariekei makes.

data.json: {"viewer": "me", "upstream": <path of the "GitHub" git repo, optional>,
            "default_branch": <name, default main>, "now": <GitHub's clock, RFC 3339, optional>,
            "full_name": <where owner/proj is now on GitHub, e.g. after a rename; null: deleted>,
            "private": [<names of private repos of owner, e.g. a mirror "proj-sec">],
            "public": [<names of other public repos of owner>],
            "prs": [{number, title, author, head_ref, head_owner (a fork; default owner), head_sha,
                     base_ref, state, requested (bool),
                     assigned (bool), reviewed (bool, by the viewer), draft (bool), decision, ci,
                     failing, body_html, comments: [...], threads: [...]}],
            A thread is on its "path" and "line", on "side" RIGHT (default) or LEFT (lines the
            PR deletes), "outdated" (bool) when its code changed since.
            A comment, a thread's first one (its "author", "html") or a thread's reply
            ("replies": [{comment_id, author, html}]) with "at" (when it was made) is also
            activity the poll sees; without, only the conversation. (The poll sees who wrote
            each thread comment either way: it tells whose turn it is.)
            "issues": [{number, title, author, body, assigned (bool), state}]}
Creating a PR or an issue (POST .../pulls, .../issues) adds it to data.json, so later polls
see it; a test can set a PR's "state" to MERGED in data.json. A PR or issue with "repo": "<name>" belongs to
owner/<name>; without it, to owner/proj.
"""

import calendar
import email.utils
import json
import os
import re
import subprocess
import sys
import time
import zlib

DIR = os.environ["FAKE_GH_DIR"]
DATA = json.load(open(os.path.join(DIR, "data.json")))
ME = DATA["viewer"]


def record(entry):
    with open(os.path.join(DIR, "writes.jsonl"), "a") as f:
        f.write(json.dumps(entry) + "\n")


def nodes(items):
    return {"nodes": items}


def save():
    with open(os.path.join(DIR, "data.json"), "w") as f:
        json.dump(DATA, f)


def head_sha(pr):
    upstream = DATA.get("upstream")
    if pr.get("head_sha") or not upstream:
        return pr.get("head_sha", "")
    out = subprocess.run(["git", "-C", upstream, "rev-parse", pr["head_ref"]], capture_output=True, text=True)
    return out.stdout.strip()


def issue_summary(i):
    return {
        "number": i["number"], "title": i["title"], "url": f"https://github.com/owner/{i.get('repo', 'proj')}/issues/{i['number']}",
        "state": i.get("state", "OPEN"), "updatedAt": "2026-10-13T09:00:00Z", "author": {"login": i["author"]},
        "labels": nodes([{"name": "bug"}]), "comments": {"totalCount": 0, "nodes": []},
        "createdAt": "2026-10-12T09:00:00Z", "body": i.get("body", ""), "bodyHTML": f"<p>{i.get('body', '')}</p>",
    }


def checks(pr):
    """CI: "ci" is the rollup state (default SUCCESS); "failing" names the failed check."""
    state = pr.get("ci", "SUCCESS")
    runs = [{"__typename": "CheckRun", "name": "build", "conclusion": "SUCCESS", "status": "COMPLETED", "detailsUrl": "https://example.com/build"}]
    if state == "FAILURE":
        runs.append({"__typename": "CheckRun", "name": pr.get("failing", "unit-tests"), "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": ""})
    if state == "PENDING":
        runs.append({"__typename": "CheckRun", "name": "integration-tests", "conclusion": None, "status": "IN_PROGRESS", "detailsUrl": ""})
    return nodes([{"commit": {"statusCheckRollup": {"state": state, "contexts": nodes(runs)}}}])


def updated_at(pr):
    """Moves on whenever the PR changes (its data or its head), as GitHub's updatedAt does:
    the poller fetches a PR's details only when it changed. A change gets a later time than
    any before it ($FAKE_GH_DIR/updated.json keeps them)."""
    path = os.path.join(DIR, "updated.json")
    try:
        seen = json.load(open(path))
    except (OSError, ValueError):
        seen = {}
    # Like GitHub's, it does not move when only the checks change.
    changes = {k: v for k, v in pr.items() if k not in ("ci", "failing")}
    key, fingerprint = f"{pr.get('repo', 'proj')}#{pr['number']}", zlib.crc32((json.dumps(changes, sort_keys=True) + head_sha(pr)).encode())
    if key not in seen or seen[key][0] != fingerprint:
        seen[key] = [fingerprint, max([t for _, t in seen.values()] + [0]) + 1]
        tmp = f"{path}.{os.getpid()}"
        with open(tmp, "w") as f:
            json.dump(seen, f)
        os.replace(tmp, path)
    minutes = seen[key][1]
    return f"2026-10-13T{10 + minutes // 60:02d}:{minutes % 60:02d}:00Z"


def head_repository(owner, name="proj"):
    """The PR's head repository: the base repo, or a fork of it ("head_owner")."""
    return {"name": name, "owner": {"login": owner}, "sshUrl": f"git@github.com:{owner}/{name}.git", "url": f"https://github.com/{owner}/{name}"}


def actor(login):
    """A comment's or review's author, as GraphQL gives it (no bots here)."""
    return {"login": login, "__typename": "User"}


def opened_at(t):
    """When thread `t`'s first comment was made, as the conversation shows it."""
    return t.get("at", "2026-10-11T11:00:00Z")


def activity(pr):
    """The PR's comments and threads as the poll sees them: what has an "at" is activity. A
    thread's comments are all there, those without an "at" with no time (null)."""
    timed = lambda cs: [{"author": actor(c["author"]), "createdAt": c["at"]} for c in cs if c.get("at")]
    authored = lambda cs: [{"author": actor(c["author"]), "createdAt": c.get("at")} for c in cs]
    return nodes(timed(pr.get("comments", []))), nodes([
        {"isResolved": t.get("resolved", False), "comments": nodes(authored([t] + t.get("replies", [])))}
        for t in pr.get("threads", [])])


def thread_comments(t):
    first = {"databaseId": t["comment_id"], "author": actor(t["author"]), "body": t.get("body", ""), "bodyHTML": t["html"],
             "createdAt": opened_at(t), "diffHunk": t.get("diff_hunk", ""), "url": ""}
    return nodes([first] + [{"databaseId": r["comment_id"], "author": actor(r["author"]), "body": "", "bodyHTML": r["html"],
                             "createdAt": r.get("at", "2026-10-11T11:30:00Z"), "diffHunk": "", "url": ""} for r in t.get("replies", [])])


def summary(pr):
    comments, threads = activity(pr)
    return {
        "number": pr["number"], "title": pr["title"], "url": f"https://github.com/owner/{pr.get('repo', 'proj')}/pull/{pr['number']}",
        "state": pr.get("state", "OPEN"), "isDraft": pr.get("draft", False), "updatedAt": updated_at(pr),
        "author": {"login": pr["author"]}, "headRefName": pr["head_ref"], "headRefOid": head_sha(pr),
        "baseRefName": pr["base_ref"], "reviewDecision": pr.get("decision", "REVIEW_REQUIRED"),
        "headRepository": head_repository(pr.get("head_owner", "owner"), pr.get("repo", "proj")),
        "reviews": nodes([]), "comments": comments, "reviewThreads": threads,
        "commits": checks(pr),
    }


def conversation(pr):
    c = summary(pr)
    c.update({
        "createdAt": "2026-10-10T09:00:00Z", "body": "", "bodyHTML": pr.get("body_html", ""),
        "labels": nodes([{"name": "review"}]), "reviewRequests": nodes([]),
        "comments": nodes([{"databaseId": i + 1, "author": actor(cm["author"]), "bodyHTML": cm["html"], "createdAt": cm.get("at", "2026-10-11T10:00:00Z"), "url": ""} for i, cm in enumerate(pr.get("comments", []))]),
        "reviews": nodes([]),
        "reviewThreads": nodes([{
            "id": t["id"], "isResolved": t.get("resolved", False), "isOutdated": t.get("outdated", False), "path": t["path"],
            "line": None if t.get("outdated") else t["line"], "originalLine": t["line"], "diffSide": t.get("side", "RIGHT"),
            "comments": thread_comments(t),
        } for t in pr.get("threads", [])]),
    })
    return c


def of_repo(items, name):
    return [i for i in items if i.get("repo", "proj") == name]


def resolve(owner, name):
    """The repo name that items are filed under for GitHub's owner/name, or None if GitHub
    knows no such repo: owner/proj lives at "full_name" (renamed or transferred; null:
    deleted) and only the REST API still answers for its old name."""
    full_name = DATA.get("full_name", "owner/proj")
    if f"{owner}/{name}" == full_name:
        return "proj"
    if (owner, name) == ("owner", "proj"):
        return None
    return name


def graphql(fields):
    query = fields.get("query", "")
    if query.lstrip().startswith("mutation"):
        threads = {t["id"] for pr in DATA["prs"] for t in pr.get("threads", [])}
        if "thread" in fields and fields["thread"] not in threads:
            return {"data": None, "errors": [{"type": "NOT_FOUND", "message": f"Could not resolve to a node with the global id of '{fields['thread']}'"}]}
        record({"graphql": query.split("(")[1].split("{")[-1].strip() if "{" in query else query, "vars": {k: v for k, v in fields.items() if k != "query"}})
        return {"data": {}}
    in_q = re.search(r"repo:([^/\s]+)/(\S+)", fields.get("q", ""))
    owner, name = (fields["owner"], fields["name"]) if "name" in fields else in_q.groups() if in_q else ("owner", "proj")
    repo = resolve(owner, name)
    if repo is None and "search(" in query:
        return {"data": None, "errors": [{"type": "INVALID", "path": ["search"], "message":
                "The listed users and repositories cannot be searched either because the resources do not exist or you do not have permission to view them."}]}
    if repo is None:
        return {"data": {"repository": None}, "errors": [{"type": "NOT_FOUND", "path": ["repository"],
                "message": f"Could not resolve to a Repository with the name '{owner}/{name}'."}]}
    prs, all_issues = of_repo(DATA["prs"], repo), of_repo(DATA.get("issues", []), repo)
    if "defaultBranchRef" in query:
        return {"data": {"repository": {"defaultBranchRef": {"name": DATA.get("default_branch", "main")}}}}
    if "search(" in query:
        return page(query, fields, *search(fields["q"], prs, all_issues))
    by_number = {p["number"]: p for p in prs}
    issues = {i["number"]: i for i in all_issues}
    if "issue(number: $number)" in query:
        return {"data": {"repository": {"issue": issue_summary(issues[int(fields["number"])])}}}
    issue_aliases = re.findall(r"i(\d+): issue\(number: (\d+)\)", query)
    if issue_aliases:
        return lookups("i", "Issue", [int(n) for n, _ in issue_aliases], issues, issue_summary)
    if "pullRequest(number: $number)" in query:
        # While $FAKE_GH_DIR/fail-conversation-<N> exists, PR N's conversation fails to load.
        if os.path.exists(os.path.join(DIR, f"fail-conversation-{fields['number']}")):
            return {"errors": [{"message": "Something went wrong while executing your query."}]}
        return {"data": {"repository": {"pullRequest": conversation(by_number[int(fields["number"])])}}}
    aliases = re.findall(r"p(\d+): pullRequest\(number: (\d+)\)", query)
    return lookups("p", "PullRequest", [int(n) for n, _ in aliases], by_number, summary)


def search(q, prs, all_issues):
    """What a search finds (open PRs or issues), and how to render one."""
    is_open = lambda i: i.get("state", "OPEN") == "OPEN"
    words = [w for w in q.split() if not re.match(r"^(repo|is|sort):", w)]
    matches = lambda i: all(w.lower() in (i["title"] + " " + i["author"] + " " + str(i["number"])).lower() for w in words)
    if "is:issue" in q:
        if "assignee:" in q:
            found = [i for i in all_issues if i.get("assigned") and is_open(i)]
        else:
            found = [i for i in all_issues if is_open(i) and matches(i)]
        return found, issue_summary
    head = re.search(r"head:(\S+)", q)
    if head:
        state = "MERGED" if "is:merged" in q else "OPEN"
        found = [p for p in prs if p["head_ref"] == head.group(1) and p.get("state", "OPEN") == state]
    elif f"-author:{ME}" in q:
        found = [p for p in prs if p["author"] != ME and is_open(p)]
    elif f"author:{ME}" in q:
        found = [p for p in prs if p["author"] == ME and is_open(p)]
    elif f"assignee:{ME}" in q:
        found = [p for p in prs if p.get("assigned") and is_open(p)]
    elif f"review-requested:{ME}" in q:
        found = [p for p in prs if p.get("requested") and is_open(p)]
    elif f"reviewed-by:{ME}" in q:
        found = [p for p in prs if p.get("reviewed") and is_open(p)]
    else:
        found = [p for p in prs if is_open(p) and matches(p)]
    return found, summary


def page(query, fields, found, render):
    """One page of search results, as GitHub pages them: `first` at a time, from the cursor
    `after` (here: the index to go on from)."""
    first = int(re.search(r"search\([^)]*first: (\d+)", query).group(1))
    start = int(fields.get("after") or 0)
    end = start + first
    return {"data": {"search": {"pageInfo": {"hasNextPage": end < len(found), "endCursor": str(end)},
                                "nodes": [render(i) for i in found[start:end]]}}}


def lookups(prefix, kind, numbers, known, render):
    """Aliased lookups by number, answered as GitHub does: an unknown number is null, with a
    NOT_FOUND error (and gh exits 1)."""
    answer = {"data": {"repository": {f"{prefix}{n}": render(known[n]) if n in known else None for n in numbers}}}
    missing = [n for n in numbers if n not in known]
    if missing:
        answer["errors"] = [{"type": "NOT_FOUND", "path": ["repository", f"{prefix}{n}"],
                             "message": f"Could not resolve to a {kind} with the number of {n}."} for n in missing]
    return answer


def log_call(argv):
    """Appends what this call asked for to $FAKE_GH_DIR/calls.jsonl (tests count what a poll
    fetched): for a GraphQL query, whether it searches, whether it asks for a PR's details
    (review threads), whether it searches for a branch's PR (head:), and the numbers it looks up."""
    entry = {"argv": argv[:2]}
    query = next((a[len("query="):] for a in argv if a.startswith("query=")), None)
    if query is not None:
        entry = {"graphql": True, "search": "search(" in query, "details": "reviewThreads" in query,
                 "head": any(a.startswith("q=") and "head:" in a for a in argv),
                 "numbers": sorted({int(n) for n in re.findall(r"[pi](\d+): (?:pullRequest|issue)\(number:", query)})}
    with open(os.path.join(DIR, "calls.jsonl"), "a") as f:
        f.write(json.dumps(entry) + "\n")


def main(argv):
    log_call(argv)
    # While $FAKE_GH_DIR/offline exists, GitHub can't be reached; $FAKE_GH_DIR/blips holds how
    # many more of the Inbox's searches fail so (each, one poll).
    blips = os.path.join(DIR, "blips")
    searching = any("search(query:" in a for a in argv)
    left = int(open(blips).read() or 0) if searching and os.path.exists(blips) else 0
    blip = left > 0
    if blip:
        open(blips, "w").write(str(left - 1))
    if blip or os.path.exists(os.path.join(DIR, "offline")):
        print('Post "https://api.github.com/graphql": dial tcp 192.0.2.1:443: i/o timeout', file=sys.stderr)
        return 1
    # While $FAKE_GH_DIR/rate-limited exists, GitHub's API budget is used up (resetting in two
    # minutes); `gh api rate_limit` itself always answers, as on GitHub.
    if argv[:3] == ["api", "--include", "rate_limit"]:
        # GitHub's clock: "now" in data.json (RFC 3339), else the real time.
        now = DATA.get("now")
        stamp = calendar.timegm(time.strptime(now, "%Y-%m-%dT%H:%M:%SZ")) if now else time.time()
        print(f"HTTP/2.0 200 OK\nDate: {email.utils.formatdate(stamp, usegmt=True)}\n\n{{}}")
        return 0
    if argv[:2] == ["api", "rate_limit"]:
        limited = os.path.exists(os.path.join(DIR, "rate-limited"))
        reset = int(time.time()) + 120
        print(json.dumps({"resources": {r: {"limit": 5000, "remaining": 0 if limited else 5000, "reset": reset} for r in ("graphql", "core")}}))
        return 0
    if os.path.exists(os.path.join(DIR, "rate-limited")):
        print("gh: API rate limit exceeded for user ID 1.", file=sys.stderr)
        return 1
    if argv[:2] == ["api", "user"]:
        print(ME)
        return 0
    if argv[:2] == ["api", "graphql"]:
        fields, i = {}, 2
        while i < len(argv):
            if argv[i] in ("-f", "-F"):
                k, _, v = argv[i + 1].partition("=")
                fields[k] = v
                i += 2
            else:
                i += 1
        answer = graphql(fields)
        print(json.dumps(answer))
        if answer.get("errors"):
            print(f"gh: {answer['errors'][0]['message']}", file=sys.stderr)
            return 1
        return 0
    if argv[0] == "api" and "--method" in argv and "--input" in argv:
        path = next(a for a in argv[1:] if "/" in a)
        body = json.loads(sys.stdin.read() or "{}")
        record({"post": path, "body": body})
        # PRs and issues share their numbers, as on GitHub.
        number = max([i["number"] for i in DATA["prs"] + DATA.get("issues", [])] + [99]) + 1
        in_repo = re.match(r"/?repos/[^/]+/([^/]+)/", path)
        name = in_repo.group(1) if in_repo else "proj"
        filed = {} if name == "proj" else {"repo": name}
        if path.endswith("/issues"):
            DATA.setdefault("issues", []).append({"number": number, "title": body["title"], "author": ME, "body": body.get("body", ""), **filed})
            save()
            print(json.dumps({"number": number, "html_url": f"https://github.com/owner/{name}/issues/{number}"}))
            return 0
        if path.endswith("/pulls"):
            DATA["prs"].append({"number": number, "title": body["title"], "author": ME, "head_ref": body["head"].split(":")[-1],
                                "base_ref": body["base"], "state": "OPEN", "body_html": body.get("body", ""), **filed})
            save()
            print(json.dumps({"number": number, "html_url": f"https://github.com/owner/{name}/pull/{number}"}))
            return 0
        # A review: one made without an event is pending until .../reviews/<id>/events.
        if path.endswith("/reviews"):
            print(json.dumps({"id": 7, "node_id": "PRR_7", "html_url": f"https://github.com/{path}/7"}))
            return 0
        print(json.dumps({"html_url": f"https://github.com/{path}"}))
        return 0
    if argv[0] == "api" and argv[1:3] == ["--method", "DELETE"]:
        record({"delete": argv[3]})
        return 0
    slug = re.fullmatch(r"repos/([^/]+)/([^/]+)", argv[1]) if argv[0] == "api" else None
    if slug and argv[2:] == ["--jq", ".full_name"]:
        owner, name = slug.groups()
        full_name = DATA.get("full_name", "owner/proj")
        # The old name redirects to the new one, as on GitHub.
        found = full_name if resolve(owner, name) in ("proj", None) else f"{owner}/{name}"
        if found:
            print(found)
            return 0
        print("gh: Not Found (HTTP 404)", file=sys.stderr)
        return 1
    if slug and argv[2:] == ["--jq", "[.full_name, .private] | @tsv"]:
        owner, name = slug.groups()
        private = DATA.get("private", [])
        if owner != "owner" or name not in ["proj"] + private + DATA.get("public", []):
            print("gh: Not Found (HTTP 404)", file=sys.stderr)
            return 1
        print(f"owner/{name}\t{'true' if name in private else 'false'}")
        return 0
    if argv[0] == "api" and "/actions/jobs/" in argv[1]:
        return 0
    print(f"fake gh: unsupported call {argv}", file=sys.stderr)
    return 1


sys.exit(main(sys.argv[1:]))
