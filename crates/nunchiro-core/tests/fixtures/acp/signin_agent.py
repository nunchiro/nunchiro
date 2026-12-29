"""Ticket 358: a fake ACP v1 agent for sign-in, with its signed-in state in a file so it survives between runs.

Usage: signin_agent.py STATE [mode ...]. STATE exists: signed in. `STATE.log` gets every line the client sends and
`STATE.argv` this run's arguments, `STATE.pid` its pid. Modes:
  methods:a,b,..  the authMethods reported; each of agent, agent2, terminal, env (env is env_var)
  logout          advertise agentCapabilities.auth.logout
  link:URL        `authenticate` asks a URL elicitation with URL first
  hold            `authenticate` and `logout` are never answered, and the agent outlives its stdin (only a kill ends it)
  exit            `authenticate` makes the agent exit
  flaky-check     a run that starts signed in never answers `session/new`
  browser:URL     `authenticate` runs `$BROWSER` with URL by Python's webbrowser rules (split on ":", shell-split, %s)
  stderr-link:URL `authenticate` writes the runtime's link line with URL to stderr
  callback        `authenticate` listens on 127.0.0.1 and hands out Google's link for that port both ways; a GET with
                  state `st4te` finishes it (`STATE.get` gets every request line); with `refuse-get` every GET is a 500
  open-callback   as callback, but the link is the 1.5.28 runtime's (redirect `http://localhost:<port>/auth/callback`)
                  and goes only to `open <link>`, found through `PATH` as the runtime finds it; `STATE.open` gets
                  which `open` ran
  env             `STATE.env` gets this run's variables, one `NAME=value` a line
  slow-start:SEC  sleep SEC seconds before writing `STATE.pid` or reading stdin
  close-before-init exit without answering `initialize`
Methods google, apikey and term-login are Antigravity's `oauth-personal`, `gemini-api-key` and `terminal-login`.
A run whose arguments hold `login` is the terminal method: it prints an invented link, signs in and exits.
"""
import json
import os
import shlex
import subprocess
import sys
import threading
import time

STATE = sys.argv[1]
MODES = sys.argv[2:]
METHODS = {
    "agent": {"id": "oauth", "name": "Sign in with Acme", "type": "agent"},
    "agent2": {"id": "sso", "name": "Company SSO", "type": "agent"},
    "terminal": {"id": "cli", "name": "Terminal login", "type": "terminal", "args": ["login", "--device"]},
    "env": {"id": "key", "name": "API key", "type": "env_var", "vars": [{"name": "ACME_KEY"}]},
    "google": {"id": "oauth-personal", "name": "Sign in with Google", "type": "agent"},
    "apikey": {"id": "gemini-api-key", "name": "Gemini API key", "type": "agent"},
    "term-login": {"id": "terminal-login", "name": "Terminal", "type": "terminal", "args": ["--login"]},
}
GOOGLE = ("https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=c&redirect_uri="
          "http%3A%2F%2F127.0.0.1%3A{}%2F&scope=openid&state=st4te&code_challenge=x&code_challenge_method=S256")
OPEN_GOOGLE = ("https://accounts.google.com/o/oauth2/auth?client_id=c&code_challenge=x&code_challenge_method=S256"
               "&prompt=consent&redirect_uri=http%3A%2F%2Flocalhost%3A{}%2Fauth%2Fcallback&response_type=code"
               "&scope=openid&state=st4te")
for m in MODES:
    if m.startswith("slow-start:"):
        time.sleep(float(m[len("slow-start:"):]))
with open(STATE + ".argv", "w") as argv:
    argv.write(" ".join(sys.argv[2:]))
with open(STATE + ".pid", "w") as pid:
    pid.write(str(os.getpid()))


if "env" in MODES:
    with open(STATE + ".env", "w") as seen:
        seen.write("".join(f"{k}={v}\n" for k, v in sorted(os.environ.items())))
if "login" in MODES:
    print("Open https://sign-in.example.invalid/cli", flush=True)
    open(STATE, "w").close()
    sys.exit(0)
SIGNED_AT_START = os.path.exists(STATE)


def mode(prefix):
    return next((m[len(prefix):] for m in MODES if m.startswith(prefix)), None)


def send(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()


def finish_authenticate(rid):
    if "hold" in MODES:
        return
    open(STATE, "w").close()
    send({"id": rid, "result": {}})


def run_browser(url):
    for choice in os.environ.get("BROWSER", "").split(os.pathsep):
        argv = [part.replace("%s", url) for part in shlex.split(choice)]
        if argv:
            subprocess.call(argv)
            return


def stderr_link(url):
    sys.stderr.write("Open the following link to authenticate the ACP server: " + url + "\n")
    sys.stderr.flush()


def run_open(url):
    import shutil
    found = shutil.which("open", path=os.environ.get("PATH", ""))
    with open(STATE + ".open", "w") as ran:
        ran.write(found or "")
    if found:
        subprocess.call([found, url])


def listen(rid, link=GOOGLE):
    import http.server

    class Redirect(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            with open(STATE + ".get", "a") as got:
                got.write(self.requestline + "\n")
            taken = "state=st4te" in self.path and "refuse-get" not in MODES
            self.send_response(200 if taken else 500)
            self.end_headers()
            if taken:
                finish_authenticate(rid)

        def log_message(self, *args):
            pass

    server = http.server.HTTPServer(("127.0.0.1", 0), Redirect)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return link.format(server.server_port)


pending = None
for line in sys.stdin:
    with open(STATE + ".log", "a") as log:
        log.write(line)
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None and rid == "elicit":
        if message["result"]["action"] == "accept":
            finish_authenticate(pending)
        else:
            send({"id": pending, "error": {"code": -32000, "message": "the link was declined"}})
    elif method == "initialize":
        if "close-before-init" in MODES:
            os._exit(0)
        listed = (mode("methods:") or "").split(",")
        caps = {"auth": {"logout": {}}} if "logout" in MODES else {}
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": caps,
                                    "authMethods": [METHODS[m] for m in listed if m]}})
    elif method == "authenticate":
        if "exit" in MODES:
            os._exit(3)
        pending = rid
        link = mode("link:")
        handed = [mode("browser:"), mode("stderr-link:")]
        if "callback" in MODES:
            handed = [listen(rid)] * 2
        if "open-callback" in MODES:
            run_open(listen(rid, OPEN_GOOGLE))
            continue
        if handed[0]:
            run_browser(handed[0])
        if handed[1]:
            stderr_link(handed[1])
        if any(handed):
            if "callback" not in MODES and "hold" not in MODES:
                send({"id": rid, "error": {"code": -32000, "message": "nobody signed in"}})
        elif link:
            send({"id": "elicit", "method": "elicitation/create",
                  "params": {"mode": "url", "url": link, "message": "Sign in", "elicitationId": "e1"}})
        else:
            finish_authenticate(rid)
    elif method == "session/new":
        if "flaky-check" in MODES and SIGNED_AT_START:
            continue
        if os.path.exists(STATE):
            res = {"sessionId": "s1"}
            if "models" in MODES:
                res["configOptions"] = [
                    {
                        "id": "model",
                        "name": "Model",
                        "category": "model",
                        "type": "select",
                        "currentValue": "gemini-2.5-pro",
                        "options": [
                            {"value": "gemini-2.5-pro", "name": "Gemini 2.5 Pro"},
                            {"value": "gemini-2.5-flash", "name": "Gemini 2.5 Flash"},
                        ],
                    },
                    {
                        "id": "thought_level",
                        "name": "Thinking",
                        "category": "thought_level",
                        "type": "select",
                        "currentValue": "medium",
                        "options": [
                            {"value": "low", "name": "Low"},
                            {"value": "medium", "name": "Medium"},
                            {"value": "high", "name": "High"},
                        ],
                    },
                ]
            send({"id": rid, "result": res})
        else:
            send({"id": rid, "error": {"code": -32000, "message": "auth_required"}})
    elif method == "logout":
        if "hold" in MODES:
            continue
        if os.path.exists(STATE):
            os.remove(STATE)
        send({"id": rid, "result": {}})
if "hold" in MODES:
    time.sleep(300)
