import base64
import json
import os
import re
import subprocess
import time
from html.parser import HTMLParser
from http.cookiejar import CookieJar
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit
from urllib.request import (
    HTTPCookieProcessor,
    HTTPRedirectHandler,
    Request,
    build_opener,
    urlopen,
)

URL = "http://127.0.0.1:3000"
WEB = "http://127.0.0.1:8097"
CALLBACK = WEB + "/oauth/callback"
REPO = "/repos/admin/queue"
PASSWORD = "vm-test-password"


def auth(user):
    return "Basic " + base64.b64encode(f"{user}:{PASSWORD}".encode()).decode()


def request(
    path, *, user="admin", token=None, method="GET", body=None, missing=False
):
    headers = {
        "Authorization": auth(user) if token is None else f"token {token}"
    }
    if body is not None:
        headers["Content-Type"] = "application/json"
        body = json.dumps(body).encode()
    req = Request(URL + path, data=body, headers=headers, method=method)
    try:
        response = urlopen(req, timeout=10)
    except HTTPError as error:
        if missing and error.code == 404:
            return None
        raise AssertionError(
            (method, path, error.code, error.read())
        ) from error
    with response:
        data = response.read()
        return json.loads(data) if data else None


def api(path, **kwargs):
    return request("/api/v1" + path, **kwargs)


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def wait_for(predicate, description, seconds=30):
    for _ in range(seconds * 4):
        if result := predicate():
            return result
        time.sleep(0.25)
    raise AssertionError(f"Timed out waiting for {description}")


GIT_DIR = "/tmp/queue-test"
GIT_URL = URL + "/admin/queue.git"


def git(*args, user="alice", token=None, data=None):
    authorization = auth(user)
    if token is not None:
        authorization = (
            "Basic " + base64.b64encode(f"{user}:{token}".encode()).decode()
        )
    env = dict(
        os.environ,
        GIT_CONFIG_COUNT="1",
        GIT_CONFIG_KEY_0="http.extraHeader",
        GIT_CONFIG_VALUE_0="Authorization: " + authorization,
        GIT_TERMINAL_PROMPT="0",
    )
    return subprocess.check_output(
        ["git", "-C", GIT_DIR, *args], env=env, input=data, text=True
    ).strip()


def refs(pattern):
    return {
        ref: sha
        for sha, ref in (
            line.split()
            for line in git(
                "ls-remote", "--refs", GIT_URL, pattern
            ).splitlines()
        )
    }


def branch(name):
    ref = f"refs/heads/{name}"
    return refs(ref).get(ref)


def queued(number, previous=None):
    def current():
        sha = branch(f"merge-queue/{number}")
        return sha if sha != previous else None

    sha = wait_for(current, f"queue branch {number} (previously {previous})")
    base = refs(f"refs/merge-queue/{number}/base")[
        f"refs/merge-queue/{number}/base"
    ]
    git("fetch", "--quiet", GIT_URL, sha)
    git("merge-base", "--is-ancestor", base, sha)
    assert base != sha, (number, base)
    return sha


def drained():
    wait_for(
        lambda: not refs("refs/heads/merge-queue/*")
        and not refs("refs/merge-queue/*"),
        "queue refs deleted",
    )


def observe(sha, *args):
    git("fetch", "--quiet", GIT_URL, sha)
    return git(*args)


def raw_commit(parent, file, contents, message, change_id):
    git("read-tree", parent)
    blob = git("hash-object", "-w", "--stdin", data=contents)
    git("update-index", "--add", "--cacheinfo", f"100644,{blob},{file}")
    tree = git("write-tree")
    header = f"tree {tree}\nparent {parent}\nauthor Alice <alice@example.test> 1700000000 +0000\ncommitter Alice <alice@example.test> 1700000000 +0000\nchange-id {change_id}"
    return git(
        "hash-object",
        "-t",
        "commit",
        "-w",
        "--stdin",
        data=f"{header}\n\n{message}\n",
    )


def change_ids(sha):
    raw = observe(sha, "cat-file", "commit", sha)
    return [
        line.split()[1]
        for line in raw.split("\n\n", 1)[0].splitlines()
        if line.startswith("change-id ")
    ]


sequence = 0


def make_pr(
    changes, *, approve=True, user="alice", head_status="success", base="main"
):
    global sequence
    sequence += 1
    head = f"feature-{sequence}"
    tip = branch(base)
    git("fetch", "--quiet", GIT_URL, tip)
    ids = []
    for i, (file, content) in enumerate(changes, start=1):
        change_id = "".join(
            chr(ord("z") - int(c, 16)) for c in f"{sequence * 10 + i:032x}"
        )
        tip = raw_commit(tip, file, content, f"{head} commit {i}", change_id)
        ids.append(change_id)
    git("push", "--quiet", GIT_URL, f"{tip}:refs/heads/{head}", user=user)
    pr = api(
        f"{REPO}/pulls",
        user=user,
        method="POST",
        body={
            "base": base,
            "head": head,
            "title": head,
            "body": f"Body for {head}",
        },
    )
    number = pr["number"]
    wait_for(lambda: pull(number)["mergeable"], f"Gitea checking PR {number}")
    if approve:
        review = api(
            f"{REPO}/pulls/{number}/reviews",
            user="bob" if user == "alice" else "alice",
            method="POST",
            body={"event": "APPROVED", "body": "Reviewed"},
        )
        assert review["state"] == "APPROVED" and review["official"], review
    if head_status is not None:
        status(tip, head_status, event="pull_request")
    return number, ids


def pull(number):
    return api(f"{REPO}/pulls/{number}")


def command(number, verb, user="alice"):
    api(
        f"{REPO}/issues/{number}/comments",
        user=user,
        method="POST",
        body={"body": f"@merge-bot {verb}"},
    )


def comment(number, text):
    return wait_for(
        lambda: next(
            (
                item["body"]
                for item in api(f"{REPO}/issues/{number}/comments")
                if item["user"]["login"] == "merge-bot"
                and text in item["body"]
            ),
            None,
        ),
        f"bot comment on {number} containing {text!r}",
    )


def render(body):
    req = Request(
        URL + "/api/v1/markdown",
        data=json.dumps(
            {"Text": body, "Mode": "comment", "Context": "/admin/queue"}
        ).encode(),
        headers={
            "Authorization": auth("admin"),
            "Content-Type": "application/json",
        },
        method="POST",
    )
    with urlopen(req, timeout=10) as response:
        return response.read().decode()


def landed(number, sha):
    comment(number, f"Landed in {sha}.")
    pr = pull(number)
    assert (
        pr["state"] == "closed"
        and pr["merged"]
        and pr["merge_commit_sha"] == sha
    ), pr
    assert not branch(pr["head"]["ref"]), pr


def refused(number, reason, strategy="rebase", user="alice"):
    main = branch("main")
    command(number, strategy, user)
    comment(number, reason)
    assert not pull(number)["merged"] and not branch(f"merge-queue/{number}")
    assert branch("main") == main


def content(sha, file):
    return observe(sha, "show", f"{sha}:{file}")


def absent(sha, file):
    assert not observe(sha, "ls-tree", "--name-only", sha, "--", file), (
        sha,
        file,
    )


def status(
    sha, state, target_url="https://ci.example.test/result", *, event="push"
):
    api(
        f"{REPO}/statuses/{sha}",
        method="POST",
        body={
            "context": f"ci/test ({event})",
            "state": state,
            "target_url": target_url,
        },
    )


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class Forms(HTMLParser):
    def __init__(self, body):
        super().__init__()
        self.forms = []
        self.fields = None
        self.feed(body.decode())

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "form" and attrs.get("method", "").lower() == "post":
            self.fields = {}
            self.forms.append((attrs.get("action", ""), self.fields))
        if tag == "input" and self.fields is not None and "name" in attrs:
            self.fields[attrs["name"]] = attrs.get("value", "")

    def handle_endtag(self, tag):
        if tag == "form":
            self.fields = None


def open_page(browser, url, *, headers=None, data=None):
    req = Request(url, headers=headers or {}, data=data)
    try:
        response = browser.open(req, timeout=10)
    except HTTPError as error:
        response = error
    with response:
        return response.code, response.headers, response.read()


def get_web(browser, path="/", **kwargs):
    code, _, body = open_page(browser, WEB + path, **kwargs)
    return code, body


def start_login(browser):
    code, headers, _ = open_page(browser, WEB + "/login")
    assert code == 303
    cookie = headers["Set-Cookie"]
    assert all(
        flag in cookie for flag in ("HttpOnly", "SameSite=Lax", "Path=/")
    )
    assert "Secure" not in cookie
    url = headers["Location"]
    assert url.split("?")[0] == URL + "/login/oauth/authorize"
    query = parse_qs(urlsplit(url).query)
    assert query["response_type"] == ["code"]
    assert query["redirect_uri"] == [CALLBACK]
    assert query["scope"] == ["read:repository read:user"]
    assert query["code_challenge_method"] == ["S256"]
    assert (
        len(query["state"][0]) >= 22 and len(query["code_challenge"][0]) == 43
    )
    return url, query["state"][0], cookie.split(";", 1)[0]


def authorize(browser, url, user):
    headers = {"Sec-Fetch-Site": "same-origin"}
    data = None
    for _ in range(12):
        if url.split("?")[0] == CALLBACK:
            return url
        assert url.startswith(URL + "/"), "unexpected OAuth redirect"
        code, response_headers, body = open_page(
            browser, url, headers=headers, data=data
        )
        if code in (302, 303):
            url = urljoin(url, response_headers["Location"])
            data = None
            continue
        assert code == 200, f"unexpected Gitea OAuth HTML status: {code}"
        for action, fields in Forms(body).forms:
            if "user_name" in fields and "password" in fields:
                fields.update(user_name=user, password=PASSWORD)
            elif urlsplit(action).path == "/login/oauth/grant":
                fields["granted"] = "true"
            else:
                continue
            # Older Gitea forms carry a hidden CSRF token; newer versions check the origin.
            headers.update(Origin=URL, Referer=url)
            url = urljoin(url, action)
            data = urlencode(fields).encode()
            break
        else:
            raise AssertionError(
                "Gitea did not present a login or OAuth consent form"
            )
    raise AssertionError("Gitea OAuth did not reach the bot callback")


def login(user):
    jar = CookieJar()
    browser = build_opener(HTTPCookieProcessor(jar), NoRedirect())
    url, state, pre_login = start_login(browser)
    callback = authorize(browser, url, user)
    args = parse_qs(urlsplit(callback).query)
    assert "code" in args and args.get("state") == [
        state
    ], "Gitea returned no valid code"
    code, headers, body = open_page(browser, callback)
    assert code == 303 and headers["Location"] == "/", (code, body)
    cookie = next(c for c in jar if c.name == "mergebot_session")
    assert (
        len(cookie.value) == 43 and cookie.value != pre_login.split("=", 1)[1]
    )
    assert headers["Referrer-Policy"] == "no-referrer"
    session_header = next(
        c
        for c in headers.get_all("Set-Cookie")
        if c.startswith(f"{cookie.name}=")
    )
    assert all(
        flag in session_header
        for flag in ("HttpOnly", "SameSite=Lax", "Path=/")
    )
    assert (
        open_page(
            build_opener(NoRedirect()), callback, headers={"Cookie": pre_login}
        )[0]
        == 400
    )
    return browser, f"{cookie.name}={cookie.value}"


def web_scenarios(number):
    print(
        "Web: browser-bound OAuth, private repo access and logout", flush=True
    )
    anon = build_opener(NoRedirect())
    code, headers, body = open_page(anon, WEB + "/")
    assert (
        code == 200
        and b"Sign in with Gitea" in body
        and b"admin/queue" not in body
    )
    assert headers["Cache-Control"] == "no-store"
    assert headers["Referrer-Policy"] == "same-origin"
    assert headers["X-Content-Type-Options"] == "nosniff"
    assert headers["Content-Security-Policy"] == (
        f"default-src 'none'; style-src 'unsafe-inline'; font-src 'self'; "
        f"form-action 'self' {URL}; "
        "frame-ancestors 'none'; base-uri 'none'"
    )
    for path in (
        "/fonts/roboto-400.woff2",
        "/fonts/roboto-500.woff2",
        "/fonts/roboto-700.woff2",
        "/fonts/roboto-mono.woff2",
    ):
        code, font_headers, font = open_page(anon, WEB + path)
        assert code == 200 and font[:4] == b"wOF2" and len(font) > 1000
        assert font_headers["Content-Type"] == "font/woff2"
        assert (
            font_headers["Cache-Control"]
            == "public, max-age=31536000, immutable"
        )
    for path in ("/fonts/", "/fonts/roboto.woff2", "/fonts/other.woff2"):
        assert get_web(anon, path) == (code, body)
    repo = "/admin/queue"
    pr = f"{repo}/pulls/{number}"
    history = f"{repo}/history"
    for path in (repo, pr, history, "/does/not/exist", "/logout"):
        assert get_web(anon, path) == (code, body)

    for params in ({"state": "wrong"}, {}):
        _, state, pre_login = start_login(anon)
        valid_query = "?" + urlencode(dict(code="placeholder", state=state))
        invalid_query = "?" + urlencode(dict(code="placeholder", **params))
        assert open_page(anon, CALLBACK + valid_query)[0] == 400
        assert (
            open_page(
                anon, CALLBACK + invalid_query, headers={"Cookie": pre_login}
            )[0]
            == 400
        )
        assert (
            open_page(
                anon, CALLBACK + valid_query, headers={"Cookie": pre_login}
            )[0]
            == 400
        )

    reader, cookie = login("reader")
    title = pull(number)["title"].encode()
    code, page = get_web(reader)
    assert code == 200 and b"admin/queue into main" in page and title in page
    code, page = get_web(reader, repo)
    assert code == 200 and title in page
    code, page = get_web(reader, pr)
    assert code == 200 and title in page and b"est. lands in" in page
    assert (
        b"PR checks passed" in page
        and b"joined the queue at position 1" in page
    )
    assert b"ci/test (pull_request)" in page
    code, page = get_web(reader, history)
    assert code == 200 and b"History</h2>" in page
    assert b"Not in the queue" in get_web(reader, f"{repo}/pulls/999999")[1]

    outsider, _ = login("outsider")
    code, page = get_web(outsider)
    assert code == 200 and b"admin/queue" not in page and title not in page
    nonexistent = get_web(outsider, "/admin/doesnotexist")
    assert nonexistent[0] == 404
    for path in (
        repo,
        pr,
        history,
        "/nosuchowner/x",
        "/admin/doesnotexist/pulls/1",
        "/admin/doesnotexist/history",
        "/outsider/untracked",
        "/outsider/untracked/history",
    ):
        assert get_web(outsider, path) == nonexistent

    code, headers, _ = open_page(reader, WEB + "/logout", data=b"")
    assert code == 303 and headers["Location"] == "/"
    assert "Max-Age=0" in headers["Set-Cookie"]
    assert get_web(anon, pr, headers={"Cookie": cookie}) == (200, body)
    viewer, _ = login("reader")
    return viewer


def setup_oauth():
    app = api(
        "/user/applications/oauth2",
        method="POST",
        body={
            "name": "Merge queue VM test",
            "redirect_uris": [CALLBACK],
            "confidential_client": True,
        },
    )
    secret = Path("/run/merge-bot-oauth-secret")
    secret.touch(mode=0o600)
    secret.write_text(app["client_secret"], encoding="ascii")

    # The client ID is allocated by Gitea at runtime; keep the module's ExecStart
    # and credential configuration, replacing only the placeholder ID.
    client_id = app["client_id"]
    assert re.fullmatch(r"[a-zA-Z0-9_-]+", client_id)
    unit = run("systemctl", "cat", "merge-bot.service")
    start = next(
        line for line in unit.splitlines() if line.startswith("ExecStart=")
    )
    assert start.count("vm-oauth-client-id") == 1
    dropin = Path("/run/systemd/system/merge-bot.service.d/oauth.conf")
    dropin.parent.mkdir(parents=True, exist_ok=True)
    dropin.write_text(
        "[Service]\nExecStart=\n"
        + start.replace("vm-oauth-client-id", client_id)
        + "\n"
    )
    run("systemctl", "daemon-reload")


def setup():
    run(
        "runuser",
        "-u",
        "gitea",
        "--",
        "gitea",
        "--work-path",
        "/var/lib/gitea",
        "--config",
        "/var/lib/gitea/custom/conf/app.ini",
        "admin",
        "user",
        "create",
        "--username",
        "admin",
        "--email",
        "admin@example.test",
        "--password",
        PASSWORD,
        "--admin",
        "--must-change-password=false",
    )
    for name in (
        "merge-bot",
        "alice",
        "bob",
        "reader",
        "outsider",
        "maintainer",
    ):
        api(
            "/admin/users",
            method="POST",
            body={
                "username": name,
                "email": f"{name}@example.test",
                "password": PASSWORD,
                "must_change_password": False,
            },
        )
    scopes = [
        "write:repository",
        "write:issue",
        "read:user",
        "read:organization",
    ]
    token_info = api(
        "/users/merge-bot/tokens",
        method="POST",
        user="merge-bot",
        body={"name": "queue", "scopes": scopes},
    )
    token = token_info["sha1"]
    assert set(token_info["scopes"]) == set(scopes)
    assert api("/user", token=token)["login"] == "merge-bot"
    api(
        "/user/repos",
        method="POST",
        body={
            "name": "queue",
            "private": True,
            "auto_init": True,
            "default_branch": "main",
        },
    )
    api(
        "/user/repos",
        user="outsider",
        method="POST",
        body={"name": "untracked", "private": True},
    )
    api(
        REPO,
        method="PATCH",
        body={
            "allow_manual_merge": True,
            "autodetect_manual_merge": False,
            "default_delete_branch_after_merge": True,
            "allow_merge_commits": False,
            "allow_rebase": False,
            "allow_rebase_explicit": False,
            "allow_squash_merge": False,
            "has_actions": False,
        },
    )
    for user, permission in (
        ("merge-bot", "admin"),
        ("maintainer", "admin"),
        ("alice", "write"),
        ("bob", "write"),
        ("reader", "read"),
    ):
        api(
            f"{REPO}/collaborators/{user}",
            method="PUT",
            body={"permission": permission},
        )
    api(
        f"{REPO}/contents/.gitea/merge-bot.toml",
        method="POST",
        body={
            "branch": "main",
            "message": "Configure merge queue",
            "content": base64.b64encode(
                b'strategies = ["rebase", "squash", "rebase-merge"]\n'
            ).decode(),
        },
    )
    protection = api(
        f"{REPO}/branch_protections",
        method="POST",
        body={
            "rule_name": "main",
            "enable_push": True,
            "enable_push_whitelist": True,
            "push_whitelist_usernames": ["merge-bot"],
            "enable_status_check": True,
            "status_check_contexts": ["ci/test (*)"],
            "required_approvals": 1,
        },
    )
    assert protection["rule_name"] == "main", protection
    assert protection["push_whitelist_usernames"] == ["merge-bot"]
    assert protection["required_approvals"] == 1
    assert protection["status_check_contexts"] == ["ci/test (*)"]
    assert api(f"{REPO}/branch_protections", token=token)[0] == protection
    assert (
        api(f"{REPO}/collaborators/alice/permission", token=token)[
            "permission"
        ]
        == "write"
    )
    assert (
        api(f"{REPO}/collaborators/reader/permission", token=token)[
            "permission"
        ]
        == "read"
    )
    assert any(
        repo["full_name"] == "admin/queue" and repo["permissions"]["push"]
        for repo in api("/user/repos", token=token)
    )
    assert (
        api(f"{REPO}/contents/.gitea/merge-bot.toml?ref=main", token=token)[
            "type"
        ]
        == "file"
    )
    sha = api(f"{REPO}/branches/main")["commit"]["id"]
    status(sha, "success")
    assert (
        api(f"{REPO}/commits/{sha}/status", token=token)["state"] == "success"
    )
    swagger = request("/swagger.v1.json")
    paths = swagger["paths"]
    print(
        "Merge GET:",
        paths["/repos/{owner}/{repo}/pulls/{index}/merge"]["get"]["summary"],
    )
    print(
        "Protection fields:",
        sorted(swagger["definitions"]["BranchProtection"]["properties"]),
    )
    Path("/run/merge-bot-token").write_text(token, encoding="ascii")
    Path("/run/merge-bot-token").chmod(0o600)
    setup_oauth()
    run("systemctl", "start", "merge-bot.service")
    wait_for(
        lambda: "serving merge queue web UI"
        in run("journalctl", "-u", "merge-bot", "--no-pager"),
        "bot web listener",
    )
    print("Gitea API and merge-bot service ready")
    return token


def queue_scenarios():
    print("1: single PR, multi-commit rebase", flush=True)
    first, ids = make_pr([("one", "first"), ("one", "second")])
    command(first, "rebase")
    ack = comment(first, "Queued with strategy `rebase`")
    marker = ack.splitlines()[0]
    assert marker.startswith("<!-- merge-bot/v1 {")
    assert marker.endswith("} -->")
    assert f"{WEB}/admin/queue/pulls/{first}" in ack.split("\n", 1)[1]
    rendered = render(ack)
    assert "merge-bot/v1" not in rendered
    assert "enqueue" not in rendered
    assert "Waiting for PR checks" in rendered
    tip = queued(first)
    viewer = web_scenarios(first)
    pr_path = f"/admin/queue/pulls/{first}"
    # Gitea Actions reports run links relative to Gitea.
    status(tip, "pending", "/admin/queue/actions/runs/1")
    wait_for(
        lambda: b'<span class="name">ci/test (push)</span>'
        in (page := get_web(viewer, pr_path)[1])
        and b'<span class="state">Running' in page,
        "running check in UI",
    )
    assert (
        f'href="{URL}/admin/queue/actions/runs/1"'.encode()
        in get_web(viewer, pr_path)[1]
    )
    assert content(tip, "one") == "second"
    status(tip, "success")
    landed(first, tip)
    wait_for(
        lambda: b"Landed on main as" in get_web(viewer, pr_path)[1]
        and b"Queue build passed" in get_web(viewer, pr_path)[1],
        "landed outcome in UI",
    )
    assert branch("main") == tip
    assert change_ids(tip) == ids[1:]
    assert change_ids(git("rev-parse", f"{tip}^")) == ids[:1]
    drained()

    pr_check_scenarios(viewer)
    tip = branch("main")

    print(
        "2: three branches tested in parallel, land in queue order",
        flush=True,
    )
    a, _ = make_pr([("two-a", "a")])
    b, b_ids = make_pr([("two-b", "b")])
    c, c_ids = make_pr([("two-c", "c")], user="bob")
    for number, strategy in (
        (a, "rebase"),
        (b, "squash"),
        (c, "rebase-merge"),
    ):
        command(number, strategy)
    sa, sb, sc = [queued(n) for n in (a, b, c)]
    assert content(sc, "two-a") == "a"
    assert content(sc, "two-b") == "b"
    assert content(sc, "two-c") == "c"
    status(sc, "success")
    time.sleep(2)
    assert branch("main") == tip
    status(sa, "success")
    landed(a, sa)
    assert branch("main") == sa and not pull(c)["merged"]
    assert branch(f"merge-queue/{c}") == sc
    status(sb, "success")
    landed(b, sb)
    landed(c, sc)
    assert branch("main") == sc
    assert observe(
        sc, "rev-list", "--first-parent", "--reverse", f"{tip}..{sc}"
    ).splitlines() == [sa, sb, sc]
    assert change_ids(sb) == b_ids
    assert change_ids(sc) == []
    assert change_ids(git("rev-parse", f"{sc}^2")) == c_ids
    drained()

    print(
        "3: middle PR fails; rebuild third (multi-commit squash)", flush=True
    )
    a, _ = make_pr([("three-a", "a")])
    b, _ = make_pr([("three-b", "b")])
    c, c_ids = make_pr([("three-c", "c1"), ("three-c", "c2")])
    for number, strategy in ((a, "rebase"), (b, "rebase"), (c, "squash")):
        command(number, strategy)
    sa, sb, sc = [queued(n) for n in (a, b, c)]
    assert content(sc, "three-b") == "b"
    status(sc, "success")
    status(sb, "failure")
    assert "https://ci.example.test/result" in comment(
        b, "required check `ci/test (push)` failure"
    )
    wait_for(
        lambda: b"Removed: queue build failed"
        in (page := get_web(viewer, f"/admin/queue/pulls/{b}")[1])
        and b'href="https://ci.example.test/result" class="chip failed"'
        in page,
        "removed outcome in UI",
    )
    rebuilt = queued(c, sc)
    assert branch(f"merge-queue/{a}") == sa and not branch(f"merge-queue/{b}")
    assert content(rebuilt, "three-a") == "a"
    assert content(rebuilt, "three-c") == "c2"
    absent(rebuilt, "three-b")
    status(sa, "success")
    landed(a, sa)
    assert branch("main") == sa and not pull(c)["merged"]
    status(rebuilt, "success")
    landed(c, rebuilt)
    assert branch("main") == rebuilt
    assert change_ids(rebuilt) == c_ids[:1]
    assert not pull(b)["merged"]
    drained()

    print("4: conflicting PR ejected", flush=True)
    a, _ = make_pr([("four", "a")])
    b, _ = make_pr([("four", "b")])
    command(a, "rebase")
    command(b, "rebase")
    sa = queued(a)
    comment(b, "merge conflict")
    assert not branch(f"merge-queue/{b}") and not pull(b)["merged"]
    status(sa, "success")
    landed(a, sa)
    assert branch("main") == sa and content(sa, "four") == "a"
    drained()

    jump_scenario(viewer)


def jump_scenario(reader):
    print(
        "Web: a repository admin moves the third PR to the front", flush=True
    )
    repo = "/admin/queue"
    main = branch("main")
    a, b, c = [make_pr([(f"jump-{letter}", letter)])[0] for letter in "abc"]
    for number in (a, b, c):
        command(number, "rebase")
    old = [queued(n) for n in (a, b, c)]

    admin, _ = login("maintainer")
    route = f"{repo}/jump/{c}"

    def move_fields():
        code, body = get_web(admin, repo)
        assert code == 200
        return dict(Forms(body).forms).get(route)

    fields = wait_for(move_fields, "admin move form on the third PR")
    assert fields["csrf"]
    code, body = get_web(reader, repo)
    assert code == 200 and b"Move to front" not in body
    missing = get_web(reader, "/admin/doesnotexist")
    assert missing[0] == 404
    data = urlencode(fields).encode()
    assert get_web(reader, route, data=data) == missing
    assert get_web(admin, route) == missing
    assert get_web(admin, "/admin/doesnotexist/jump/1", data=data) == missing
    outsider, _ = login("outsider")
    assert get_web(outsider, route, data=data) == missing
    assert get_web(admin, route, data=b"")[0] == 403
    assert get_web(admin, route, data=b"csrf=wrong")[0] == 403
    assert get_web(admin, route, data=data, headers={"Origin": URL})[0] == 403
    assert [branch(f"merge-queue/{n}") for n in (a, b, c)] == old

    code, headers, body = open_page(
        admin, WEB + route, data=data, headers={"Origin": WEB}
    )
    assert code == 303 and headers["Location"] == repo, (code, body)
    sa, sb, sc = [queued(n, sha) for n, sha in zip((a, b, c), old)]
    assert observe(sc, "rev-parse", f"{sc}^") == main
    assert observe(sa, "rev-parse", f"{sa}^") == sc
    assert observe(sb, "rev-parse", f"{sb}^") == sa
    assert content(sc, "jump-c") == "c"
    absent(sc, "jump-a")
    absent(sc, "jump-b")
    text = "Moved to the front of the merge queue by maintainer."
    notice = render(comment(c, text))
    assert text in notice and "merge-bot/v1" not in notice
    pull_page = f"{repo}/pulls/{c}"
    step = b"Moved to the front by maintainer"
    wait_for(
        lambda: step in get_web(reader, pull_page)[1], "move in PR journey"
    )

    status(sc, "success")
    landed(c, sc)
    assert (
        branch("main") == sc
        and not pull(a)["merged"]
        and not pull(b)["merged"]
    )
    wait_for(
        lambda: step in (page := get_web(reader, pull_page)[1])
        and b"Landed on main as" in page,
        "move retained in landed PR journey",
    )
    status(sa, "success")
    landed(a, sa)
    status(sb, "success")
    landed(b, sb)
    assert branch("main") == sb
    drained()


def pr_check_scenarios(viewer):
    print(
        "PR checks: pending, turned away, admitted at the back, and cancelled",
        flush=True,
    )
    repo = "/admin/queue"
    waiting, _ = make_pr([("waiting-file", "waiting")], head_status=None)
    failing, _ = make_pr([("failing-file", "failing")], head_status="pending")
    ahead, _ = make_pr([("ahead-file", "ahead")])
    cancelled, _ = make_pr([("cancelled-file", "cancelled")], head_status=None)
    waiting_path = f"{repo}/pulls/{waiting}"
    failed_path = f"{repo}/pulls/{failing}"
    waiting_head = pull(waiting)["head"]["sha"]
    for number in (waiting, failing, cancelled, ahead):
        command(number, "rebase")
        comment(number, "Waiting for PR checks before joining")
    sa = queued(ahead)
    wait_for(
        lambda: b"Checks not started" in (page := get_web(viewer, repo)[1])
        and b"Checks running" in page
        and b"3 waiting for PR checks" in page,
        "unranked PRs with missing and pending checks",
    )
    missing_page = get_web(viewer, waiting_path)[1]
    assert b"Not in the queue yet" in missing_page
    assert b'<ul class="checks">' not in missing_page
    status(
        waiting_head,
        "pending",
        "/admin/queue/actions/runs/2",
        event="pull_request",
    )
    wait_for(
        lambda: b"Join the back of the queue"
        in (page := get_web(viewer, waiting_path)[1])
        and b"ci/test (pull_request)" in page
        and b'<span class="state">Running' in page,
        "pending PR checks in journey",
    )
    assert refs("refs/heads/merge-queue/*") == {
        f"refs/heads/merge-queue/{ahead}": sa
    }
    absent(sa, "waiting-file")
    absent(sa, "failing-file")

    status(
        pull(failing)["head"]["sha"],
        "failure",
        "/admin/queue/actions/runs/3",
        event="pull_request",
    )
    turned = comment(
        failing,
        "Turned away before entering the merge queue: required check `ci/test (pull_request)` failure",
    )
    assert f"{URL}/admin/queue/actions/runs/3" in turned
    wait_for(
        lambda: b"Turned away: PR checks failed"
        in (page := get_web(viewer, failed_path)[1])
        and b"never entered the queue" in page
        and b'class="chip failed"' in page,
        "turned-away journey",
    )
    assert "PR checks passed: joined" not in "\n".join(
        item["body"]
        for item in api(f"{REPO}/issues/{failing}/comments")
        if item["user"]["login"] == "merge-bot"
    )
    assert refs("refs/heads/merge-queue/*") == {
        f"refs/heads/merge-queue/{ahead}": sa
    }
    assert not pull(failing)["merged"]

    command(cancelled, "cancel", "bob")
    comment(cancelled, "Cancelled: stopped waiting for PR checks")
    assert not branch(f"merge-queue/{cancelled}")
    wait_for(
        lambda: b"Last 24 hours" in (page := get_web(viewer)[1])
        and b"1 turned away" in page
        and b"1 cancelled" in page
        and b"1 landed" in page,
        "home tally of recent outcomes",
    )
    page = get_web(viewer, repo)[1]
    assert (
        b"never queued" in page
        and b"by bob" in page
        and b"Full history" in page
    )
    code, page = get_web(viewer, f"{repo}/history")
    assert code == 200 and page.index(b"by bob") < page.index(b"never queued")
    assert (
        f'href="{URL}/admin/queue/actions/runs/3" class="chip failed"'.encode()
        in page
    )

    status(waiting_head, "success", event="pull_request")
    comment(waiting, "PR checks passed: joined the merge queue at position 2")
    sw = queued(waiting)
    assert branch(f"merge-queue/{ahead}") == sa
    assert content(sw, "ahead-file") == "ahead"
    assert content(sw, "waiting-file") == "waiting"
    absent(sw, "failing-file")
    status(sw, "success")
    assert not pull(waiting)["merged"]
    status(sa, "success")
    landed(ahead, sa)
    landed(waiting, sw)
    wait_for(
        lambda: b"PR checks passed"
        in (page := get_web(viewer, waiting_path)[1])
        and b"Queue build passed" in page
        and b"Landed on main as" in page,
        "completed journey for admitted PR",
    )
    assert (
        f'href="{URL}/admin/queue/commit/{sw}"'.encode()
        in get_web(viewer, f"{repo}/history")[1]
    )
    drained()


def refusal_cancel_scenarios():
    print(
        "8: disallowed strategy and (a)-(c) authorization refusals", flush=True
    )
    a, _ = make_pr([("refused", "a")])
    refused(a, "strategy is disallowed", strategy="merge")
    refused(a, "commenter lacks write access", user="reader")
    api(
        f"{REPO}/branch_protections/main",
        method="PATCH",
        body={
            "enable_merge_whitelist": True,
            "merge_whitelist_usernames": ["alice"],
        },
    )
    refused(a, "commenter is not on the merge whitelist", user="bob")
    api(
        f"{REPO}/branch_protections/main",
        method="PATCH",
        body={"enable_merge_whitelist": False},
    )
    b, _ = make_pr([("no-approval", "b")], approve=False)
    refused(b, "not enough approvals")
    api(
        f"{REPO}/branch_protections/main",
        method="PATCH",
        body={
            "block_on_rejected_reviews": True,
            "block_on_official_review_requests": True,
        },
    )
    api(
        f"{REPO}/pulls/{a}/requested_reviewers",
        method="POST",
        user="alice",
        body={"reviewers": ["admin"]},
    )
    refused(a, "review request")
    api(
        f"{REPO}/branch_protections/main",
        method="PATCH",
        body={"block_on_official_review_requests": False},
    )
    rejected = api(
        f"{REPO}/pulls/{b}/reviews",
        method="POST",
        user="bob",
        body={"event": "REQUEST_CHANGES", "body": "Do not merge"},
    )
    assert (
        rejected["state"] == "REQUEST_CHANGES" and rejected["official"]
    ), rejected
    refused(b, "rejected review")
    api(
        f"{REPO}/branch_protections/main",
        method="PATCH",
        body={
            "block_on_rejected_reviews": False,
            "block_on_official_review_requests": False,
        },
    )
    drained()

    print("9: cancellation deletes branch and rebuilds suffix", flush=True)
    a, _ = make_pr([("nine-a", "a")])
    b, _ = make_pr([("nine-b", "b")])
    command(a, "rebase")
    command(b, "squash")
    queued(a)
    sb = queued(b)
    command(a, "cancel")
    comment(a, "Cancelled: removed from the merge queue")
    rebuilt = queued(b, sb)
    assert not branch(f"merge-queue/{a}") and not pull(a)["merged"]
    absent(rebuilt, "nine-a")
    status(rebuilt, "success")
    landed(b, rebuilt)
    assert branch("main") == rebuilt and content(rebuilt, "nine-b") == "b"
    drained()


def change_scenarios(token):
    print(
        "5/(d): new push drops queued PR and rebuilds its successor",
        flush=True,
    )
    main = branch("main")
    a, _ = make_pr([("five-a", "a")])
    b, _ = make_pr([("five-b", "b")])
    command(a, "rebase")
    command(b, "squash")
    queued(a)
    sb = queued(b)
    head = pull(a)["head"]
    new_head = raw_commit(
        head["sha"], "five-a", "changed", "replace queued head", "z" * 32
    )
    git("push", "--quiet", GIT_URL, f"{new_head}:refs/heads/{head['ref']}")
    comment(a, "PR head changed")
    rebuilt = queued(b, sb)
    assert pull(a)["head"]["sha"] == new_head
    assert not pull(a)["merged"] and not branch(f"merge-queue/{a}")
    assert branch("main") == main
    absent(rebuilt, "five-a")
    status(rebuilt, "success")
    landed(b, rebuilt)
    assert branch("main") == rebuilt and content(rebuilt, "five-b") == "b"
    drained()

    print("A waiting PR's replacement head needs a fresh enqueue", flush=True)
    waiting, _ = make_pr([("replacement", "old")], head_status="pending")
    command(waiting, "rebase")
    comment(waiting, "Waiting for PR checks before joining")
    head = pull(waiting)["head"]
    replacement = raw_commit(
        head["sha"], "replacement", "new", "replace waiting head", "x" * 32
    )
    git("push", "--quiet", GIT_URL, f"{replacement}:refs/heads/{head['ref']}")
    comment(waiting, "PR head changed; enqueue again after review")
    status(head["sha"], "success", event="pull_request")
    assert not branch(f"merge-queue/{waiting}")
    wait_for(lambda: pull(waiting)["mergeable"], "replacement head checked")
    api(
        f"{REPO}/pulls/{waiting}/reviews",
        user="bob",
        method="POST",
        body={"event": "APPROVED", "body": "Reviewed replacement"},
    )
    status(replacement, "success", event="pull_request")
    command(waiting, "rebase")
    rebuilt = queued(waiting)
    assert content(rebuilt, "replacement") == "new"
    status(rebuilt, "success")
    landed(waiting, rebuilt)
    drained()

    print("6: movement of main outside the bot rebuilds the queue", flush=True)
    a, _ = make_pr([("six", "a")])
    command(a, "rebase")
    old = queued(a)
    main = branch("main")
    updated = raw_commit(
        main, "outside", "external", "external push on main", "y" * 32
    )
    git(
        "push",
        "--quiet",
        GIT_URL,
        f"{updated}:refs/heads/main",
        user="merge-bot",
        token=token,
    )
    rebuilt = queued(a, old)
    assert branch("main") == updated
    assert observe(rebuilt, "rev-parse", f"{rebuilt}^") == updated
    assert content(rebuilt, "outside") == "external"
    status(rebuilt, "success")
    landed(a, rebuilt)
    assert branch("main") == rebuilt and content(rebuilt, "six") == "a"
    drained()

    print("7: restart with and without the queue state file", flush=True)
    a, _ = make_pr([("seven-a", "a")])
    command(a, "rebase")
    sa = queued(a)
    run("systemctl", "restart", "merge-bot.service")
    assert branch(f"merge-queue/{a}") == sa
    status(sa, "success")
    landed(a, sa)
    assert content(sa, "seven-a") == "a"
    drained()

    waiting, _ = make_pr([("seven-waiting", "pending")], head_status="pending")
    a, _ = make_pr([("seven-b", "a")])
    b, _ = make_pr([("seven-c", "b")])
    command(waiting, "rebase")
    comment(waiting, "Waiting for PR checks before joining")
    command(a, "rebase")
    command(b, "squash")
    sa, sb = [queued(n) for n in (a, b)]
    run("systemctl", "stop", "merge-bot.service")
    state = Path("/var/lib/merge-bot/admin/queue/queue.json")
    state.unlink()
    time.sleep(1.1)
    run("systemctl", "start", "merge-bot.service")
    rebuilt_a, rebuilt_b = queued(a, sa), queued(b, sb)
    assert state.exists()
    assert not branch(f"merge-queue/{waiting}")
    absent(rebuilt_b, "seven-waiting")
    assert observe(rebuilt_b, "rev-parse", f"{rebuilt_b}^") == rebuilt_a
    status(pull(waiting)["head"]["sha"], "failure", event="pull_request")
    comment(waiting, "Turned away before entering the merge queue")
    status(rebuilt_a, "success")
    status(rebuilt_b, "success")
    landed(a, rebuilt_a)
    landed(b, rebuilt_b)
    assert branch("main") == rebuilt_b
    assert content(rebuilt_b, "seven-b") == "a"
    assert content(rebuilt_b, "seven-c") == "b"
    for number in (a, b):
        comments = api(f"{REPO}/issues/{number}/comments")
        assert (
            sum("Queued with strategy" in item["body"] for item in comments)
            == 1
        )
    drained()

    print("(d): reauthorize immediately before landing", flush=True)
    a, _ = make_pr([("dismissed", "a")])
    main = branch("main")
    command(a, "rebase")
    sa = queued(a)
    review = api(f"{REPO}/pulls/{a}/reviews")[0]
    dismissed = api(
        f"{REPO}/pulls/{a}/reviews/{review['id']}/dismissals",
        method="POST",
        body={"message": "Approval withdrawn"},
    )
    assert dismissed["dismissed"], dismissed
    status(sa, "success")
    comment(a, "landing re-check failed: not enough approvals")
    assert branch("main") == main and not pull(a)["merged"]
    drained()

    a, _ = make_pr([("lost-write", "a")])
    command(a, "rebase")
    sa = queued(a)
    api(
        f"{REPO}/collaborators/alice",
        method="PUT",
        body={"permission": "read"},
    )
    status(sa, "success")
    comment(a, "landing re-check failed: commenter lacks write access")
    assert branch("main") == main and not pull(a)["merged"]
    drained()
    api(
        f"{REPO}/collaborators/alice",
        method="PUT",
        body={"permission": "write"},
    )


HOOK = WEB + "/webhook"
CONFIG = f"{REPO}/contents/.gitea/merge-bot.toml"


def bot_hooks():
    return [
        hook for hook in api(f"{REPO}/hooks") if hook["config"]["url"] == HOOK
    ]


def bot_hook():
    hooks = bot_hooks()
    assert len(hooks) == 1, hooks
    hook = hooks[0]
    assert hook["type"] == "gitea" and hook["active"], hook
    assert hook["config"] == {"url": HOOK, "content_type": "json"}, hook
    assert hook["branch_filter"] == "main", hook
    assert sorted(hook["events"]) == [
        "pull_request",
        "pull_request_comment",
        "pull_request_sync",
        "push",
        "status",
    ], hook
    return hook


def webhook_scenarios(token):
    print(
        "Webhooks: the bot registers its hook on served repos only", flush=True
    )
    hook = bot_hook()
    assert api("/repos/outsider/untracked/hooks", user="outsider") == []
    other = api(
        f"{REPO}/hooks",
        method="POST",
        body={
            "type": "gitea",
            "active": False,
            "config": {
                "url": "http://127.0.0.1:9/other",
                "content_type": "json",
            },
            "events": ["push"],
        },
    )
    body = json.dumps({"repository": {"full_name": "admin/queue"}}).encode()
    anon = build_opener(NoRedirect())
    for headers in ({"X-Gitea-Signature": "0" * 64}, {}):
        code, _, _ = open_page(anon, HOOK, headers=headers, data=body)
        assert code == 403, (code, headers)
    assert "rejected webhook delivery with an invalid signature" in run(
        "journalctl", "-u", "merge-bot", "--no-pager"
    )

    print("Webhooks: a drifted hook is corrected in place", flush=True)
    api(
        f"{REPO}/hooks/{hook['id']}",
        method="PATCH",
        body={"active": False, "events": ["push"]},
    )
    wait_for(
        lambda: (hooks := bot_hooks())
        and hooks[0]["active"]
        and len(hooks[0]["events"]) == 5,
        "hook correction",
        seconds=60,
    )
    assert bot_hook()["id"] == hook["id"]

    print(
        "Webhooks: opting out deletes the hook, opting in restores it",
        flush=True,
    )
    config = api(f"{CONFIG}?ref=main", token=token)
    api(
        CONFIG,
        token=token,
        method="DELETE",
        body={"branch": "main", "message": "Opt out", "sha": config["sha"]},
    )
    wait_for(lambda: not bot_hooks(), "hook deletion", seconds=60)
    api(
        CONFIG,
        token=token,
        method="POST",
        body={
            "branch": "main",
            "message": "Opt in",
            "content": config["content"],
        },
    )
    wait_for(bot_hooks, "hook registration", seconds=60)
    hook = bot_hook()
    assert {h["id"] for h in api(f"{REPO}/hooks")} == {hook["id"], other["id"]}

    print(
        "Webhooks: with a 600 s poll interval, deliveries drive the queue",
        flush=True,
    )
    dropin = Path("/run/systemd/system/merge-bot.service.d/oauth.conf")
    unit = dropin.read_text()
    assert unit.count('"--poll-interval" "1"') == 1
    dropin.write_text(
        unit.replace('"--poll-interval" "1"', '"--poll-interval" "600"')
    )
    run("systemctl", "daemon-reload")
    run("systemctl", "restart", "merge-bot.service")
    invocation = run(
        "systemctl", "show", "-P", "InvocationID", "merge-bot.service"
    )
    wait_for(
        lambda: "tracking repositories"
        in run(
            "journalctl", f"_SYSTEMD_INVOCATION_ID={invocation}", "--no-pager"
        ),
        "bot restart",
    )
    # Let the startup poll finish so only a delivery can act on what follows.
    time.sleep(3)
    number, _ = make_pr([("webhook", "fast")])
    command(number, "rebase")
    sha = wait_for(
        lambda: branch(f"merge-queue/{number}"),
        "queue branch after a comment delivery",
        seconds=10,
    )
    status(sha, "success")
    wait_for(
        lambda: pull(number)["merged"],
        "landing after a status delivery",
        seconds=10,
    )
    landed(number, sha)
    drained()
    received = [
        line
        for line in run(
            "journalctl", f"_SYSTEMD_INVOCATION_ID={invocation}", "--no-pager"
        ).splitlines()
        if "received webhook" in line and "admin/queue" in line
    ]
    for event in ("issue_comment", "status"):
        assert any(f'"{event}"' in line for line in received), (
            event,
            received,
        )
    assert bot_hook()["id"] == hook["id"], "secret lost across the restart"
    assert {h["id"] for h in api(f"{REPO}/hooks")} == {hook["id"], other["id"]}


def head_branch(number):
    return pull(number)["head"]["ref"]


def own_commits(number, sha):
    ref = f"refs/merge-queue/{number}/base"
    base = refs(ref)[ref]
    return base, observe(sha, "rev-list", f"{base}..{sha}").splitlines()


def retargeted(number):
    wait_for(
        lambda: pull(number)["base"]["ref"] == "main",
        f"Gitea retargeting {number} to main",
    )


def stack_scenarios(token):
    viewer, _ = login("reader")
    repo = "/admin/queue"
    print(
        "Stacks: A <- B <- C queued top first, built on each other, landed in order",
        flush=True,
    )
    main = branch("main")
    a, a_ids = make_pr([("stack-a", "a")])
    b, b_ids = make_pr(
        [("stack-b", "b1"), ("stack-b", "b2")], base=head_branch(a)
    )
    c, c_ids = make_pr([("stack-c", "c")], base=head_branch(b))
    command(c, "rebase")
    comment(c, f"behind #{b}, which it is stacked on")
    command(b, "squash")
    comment(b, f"behind #{a}, which it is stacked on")
    wait_for(
        lambda: f"Waiting for #{a}".encode()
        in (page := get_web(viewer, repo)[1])
        and f"Waiting for #{b}".encode() in page,
        "stacked PRs waiting for their parents",
    )
    assert not refs("refs/heads/merge-queue/*")
    command(a, "rebase")
    sa, sb, sc = [queued(n) for n in (a, b, c)]
    for number, sha, parent in ((a, sa, main), (b, sb, sa), (c, sc, sb)):
        base, commits = own_commits(number, sha)
        assert base == parent and commits == [sha], (number, base, commits)
    assert content(sc, "stack-a") == "a"
    assert content(sc, "stack-b") == "b2"
    assert content(sc, "stack-c") == "c"
    assert change_ids(sa) == a_ids
    assert change_ids(sb) == b_ids[:1]
    assert change_ids(sc) == c_ids
    page = get_web(viewer, f"{repo}/pulls/{c}")[1]
    assert (
        f'stacked on <a class="pr" href="{repo}/pulls/{b}">'.encode() in page
    )
    for sha in (sc, sb, sa):
        status(sha, "success")
    landed(a, sa)
    retargeted(b)
    landed(b, sb)
    retargeted(c)
    landed(c, sc)
    assert branch("main") == sc
    assert observe(
        sc, "rev-list", "--reverse", f"{main}..{sc}"
    ).splitlines() == [
        sa,
        sb,
        sc,
    ]
    drained()

    print(
        "Stacks: A's head changes, ejecting B and C stacked on it", flush=True
    )
    main = branch("main")
    a, _ = make_pr([("eject-a", "a")])
    b, _ = make_pr([("eject-b", "b")], base=head_branch(a))
    c, _ = make_pr([("eject-c", "c")], base=head_branch(b))
    for number in (a, b, c):
        command(number, "rebase")
    for number in (a, b, c):
        queued(number)
    head = pull(a)["head"]
    pushed = raw_commit(
        head["sha"], "eject-a", "changed", "push to A", "v" * 32
    )
    git("push", "--quiet", GIT_URL, f"{pushed}:refs/heads/{head['ref']}")
    comment(a, "PR head changed")
    comment(
        b,
        f"Removed from the merge queue: stacked on #{a}, which left the merge queue: PR head changed",
    )
    comment(
        c,
        f"Removed from the merge queue: stacked on #{b}, which is stacked on #{a}, which left the merge queue",
    )
    drained()
    assert branch("main") == main
    assert not any(pull(n)["merged"] for n in (a, b, c))
    wait_for(
        lambda: b"which is stacked on"
        in get_web(viewer, f"{repo}/pulls/{c}")[1],
        "cascaded removal in the PR journey",
    )

    print("Stacks: cancelling A turns away B waiting on it", flush=True)
    a, _ = make_pr([("cancel-a", "a")], head_status="pending")
    b, _ = make_pr([("cancel-b", "b")], base=head_branch(a))
    command(a, "rebase")
    comment(a, "Waiting for PR checks before joining")
    command(b, "rebase")
    comment(b, f"behind #{a}")
    command(a, "cancel")
    comment(a, "Cancelled: stopped waiting for PR checks")
    comment(
        b,
        f"Turned away before entering the merge queue: stacked on #{a}, which left the merge queue: Cancelled by alice",
    )
    assert not refs("refs/heads/merge-queue/*")

    print("Stacks: refused bases and stale children", flush=True)
    a, _ = make_pr([("stale-a", "a")])
    b, _ = make_pr([("stale-b", "b")], base=head_branch(a))
    head = pull(a)["head"]
    moved = raw_commit(head["sha"], "stale-a", "moved", "move A", "u" * 32)
    git("push", "--quiet", GIT_URL, f"{moved}:refs/heads/{head['ref']}")
    wait_for(
        lambda: refs(f"refs/pull/{a}/head").get(f"refs/pull/{a}/head")
        == moved,
        "Gitea updating the head ref of A",
    )
    refused(b, f"PR is not based on the head of #{a}, which it is stacked on")

    main = branch("main")
    git("push", "--quiet", GIT_URL, f"{main}:refs/heads/lonely")
    lonely, _ = make_pr([("lonely", "x")], base="lonely")
    refused(
        lonely,
        "PR base `lonely` is neither the default branch nor the head branch of an open PR",
    )

    git("fetch", "--quiet", GIT_URL, main)
    for name in ("cycle-x", "cycle-y"):
        tip = raw_commit(main, name, name, name, "t" * 32)
        git("push", "--quiet", GIT_URL, f"{tip}:refs/heads/{name}")
    x, y = [
        api(
            f"{REPO}/pulls",
            user="alice",
            method="POST",
            body={"base": base, "head": head, "title": head},
        )["number"]
        for head, base in (("cycle-x", "cycle-y"), ("cycle-y", "cycle-x"))
    ]
    wait_for(lambda: pull(x)["mergeable"], "Gitea checking the cycle")
    refused(x, f"stacked PRs form a cycle through #{x}")

    print("Stacks: merging onto a rewritten parent is refused", flush=True)
    git("fetch", "--quiet", GIT_URL, main)
    allowed = raw_commit(
        main,
        ".gitea/merge-bot.toml",
        'strategies = ["rebase", "squash", "rebase-merge", "merge"]\n',
        "Allow merges",
        "s" * 32,
    )
    git(
        "push",
        "--quiet",
        GIT_URL,
        f"{allowed}:refs/heads/main",
        user="merge-bot",
        token=token,
    )
    a, _ = make_pr([("merge-a", "a")])
    b, _ = make_pr([("merge-b", "b")], base=head_branch(a))
    c, _ = make_pr([("merge-c", "c")], base=head_branch(a))
    command(c, "merge")
    comment(c, f"behind #{a}")
    command(a, "squash")
    sa = queued(a)
    refused(
        b,
        f"cannot merge a PR stacked on #{a}, which is queued to squash",
        strategy="merge",
    )
    comment(
        c,
        "Removed from the merge queue: merging would also bring in the original commits",
    )
    status(sa, "success")
    landed(a, sa)
    drained()


token = setup()
Path(GIT_DIR).mkdir()
git("init", "--quiet")
queue_scenarios()
change_scenarios(token)
refusal_cancel_scenarios()
stack_scenarios(token)
webhook_scenarios(token)
