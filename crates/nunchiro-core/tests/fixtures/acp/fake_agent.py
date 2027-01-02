"""V2-4a: a fake ACP v1 agent over stdio for the core's ACP tests.

Usage: fake_agent.py LOG [load] [v2] [hang] [auth] [info] [fsask] [child-writes]. Every line the client sends is
appended to LOG as received, so a test reads the answers the core gave. `load` declares `loadSession`; `v2` answers
`initialize` with protocol version 2. V2-4b modes (chosen by an arg of the entry, never by env): `hang` never answers;
`auth` answers `session/new` with an auth_required error; `info` writes its cwd and env names to LOG.info at start;
`fsask` asks for a file and a terminal before answering `session/new`; `child-writes` leaves a child that keeps sending
updates on the shared stdout and exits after its first prompt. Ticket 358: `nomodels` reports no model option;
`set-fails` answers session/set_config_option with an error; `many:N` adds N long model ids after the two short ones.
OD28-01i: `set-ignores` answers session/set_config_option Ok with its options unchanged; `mode-set-fails-once`
refuses its first session/set_mode only. `set-empty` answers session/set_config_option `{}` and changes nothing;
`set-empty-late` answers `{}`, then changes and reports it in a config_option_update; `effort-resets-model` goes back to
its first model when its level is set; `model-resets-mode:ID` goes to mode ID when its model is set; `mode-resets-model`
goes to the model `smart` when its mode is set and says so in that reply; `mode-set-silent` answers session/set_mode `{}`
and reports nothing, as Gemini CLI does; `mode-set-contrary` reports its old mode again, then answers `{}`. The prompt `become-smart` goes to the model `smart`, reports it, ends the turn (`become-smart:GATE`: once the file GATE exists).
`held`: a prompt that names handoff.md (not a takeover) holds its turn until a file LOG.go exists, then removes it and ends the turn
(the test writes the note meanwhile, as a coordinator would in that turn).
`answer-gate`: a prompt with a task answer gets a list of commands at once; then the word in the file LOG.step decides:
`work` (some text, the turn goes on), `end`, `stopped`, `refused`, `error`, `echo` (repeats the prompt, then `error`) or `exit`.
Ticket 1130: while a file LOG.noload exists, `session/load` answers an error (a resume whose load fails).
The test message ("Reply with the one word: ready.") answers "ready" unless `try-silent`, `try-empty`, `try-error` or
`try-ask` or `try-flood` (never reads again) says otherwise (see on_prompt); `try-huge-error` answers `initialize` with a
900 KB error that starts with an escape sequence; `slow-open` answers `session/new` after a second.
A prompt's first text block picks the behaviour:
  later          end the turn, then ask permission with no prompt in flight
  elicit         ask a URL elicitation, end the turn once it is answered
  cancel-me      ask permission and hold the turn; on session/cancel ask again, end the turn once that is answered
  edit:PATH      ask permission, write PATH through fs/write_text_file, report it as a completed edit with a diff, end the turn
  opencode:DIR   OpenCode 2.2.5's own updates for a write (new file), a read and an edit in DIR, as it sent them on the
                 wire (it writes files itself: no fs request); the write's diff is only its in_progress rawInput, end turn
  read:PATH      fs/read_text_file PATH, end the turn
  write:PATH     fs/write_text_file PATH, end the turn
  term           terminal/create /bin/echo, wait, read its output, release, end the turn
  say:TEXT       one agent_message_chunk, end the turn
  say-control    one agent_message_chunk holding terminal control characters (ESC, BEL, C1 CSI, CR, DEL), end the turn
  subagents      report two children (one running then idle, one idle with stopReason error), end the turn
  env            report the environment it was started with as a chunk, end the turn
  flood:N:SIZE   N tool_call updates whose rawInput holds SIZE bytes, end the turn
  bigout         one completed tool_call_update with a 900 KiB rawOutput (under the 1 MiB line limit), end the turn
  exit-burst:PATH  leaves `sleep 300` holding its stdout (pid in PATH), sends 600 updates and the turn's end, exits
  waits:N:PATH   a terminal running `sleep 1`, then N wait_for_exit requests at once; touches PATH.sent once sent and
                 writes PATH with the answers once all came, then releases it and ends the turn
  orphan:PATH    starts `sleep 300` (same process group), writes its pid to PATH and exits
  term-orphan:PATH  a terminal whose shell leaves `sleep 300` (ignoring SIGHUP) behind, pid in PATH; release, end turn
  outward:PATH   terminal/create of `/bin/sh -c "touch PATH # npm publish"` (a publish, as the client reads it) with one
                 variable of its own; ends the turn once the client answered (a terminal or an error)
  outward-long:PATH  the same behind 4100 harmless characters, so the publish is past what a card shows
  terminal:N:JSON  terminal/create with these params, N times one after the other; ends the turn after the last answer
  terminal-deaf:JSON  one terminal/create for each params of this list, then never reads its input again
  forge:PATH     answers ids the client never asked for (1, the next prompt id, a string); ends the turn once PATH exists
  hostile        a broken JSON line, a non-JSON line, an unknown method, a permission for another session, end turn
  longline       one 17 MiB line
  untitled:KIND  ask permission for a tool call of KIND with no title, end the turn once it is answered
"""
import json
import os
import signal
import subprocess
import sys
import threading
import time

LOG = sys.argv[1]
LOAD = "load" in sys.argv[2:]
VERSION = 2 if "v2" in sys.argv[2:] else 1
MODES = sys.argv[2:]
if "ignore-sigterm" in MODES:
    def _on_sigterm(_signum, _frame):
        with open(LOG + ".sigterm", "w") as marker:
            marker.write("sigterm\n")
    signal.signal(signal.SIGTERM, _on_sigterm)
if "info" in MODES:
    with open(LOG + ".info", "w") as info:
        json.dump({"cwd": os.getcwd(), "env": sorted(os.environ.keys()), "pid": os.getpid()}, info)
ALL_OPTIONS = [
    {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
    {"optionId": "once", "name": "Allow", "kind": "allow_once"},
    {"optionId": "no", "name": "Reject", "kind": "reject_once"},
    {"optionId": "never", "name": "Never", "kind": "reject_always"},
]
TRY_PROMPT = "Reply with the one word: ready."
next_id = [0]
waiting = {}  # our request id -> callback(message)
prompt = {"id": None, "session": None, "mode": None}


LOCK = threading.Lock()


def send(message):
    raw(json.dumps(message) + "\n")


def raw(text):
    with LOCK:
        sys.stdout.write(text)
        sys.stdout.flush()


def request(method, params, then):
    next_id[0] += 1
    rid = "agent-%d" % next_id[0]
    waiting[rid] = then
    send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})


def end_turn(reason="end_turn", extra=None):
    if prompt["id"] is not None:
        result = {"stopReason": reason}
        if extra:
            result.update(extra)
        send({"jsonrpc": "2.0", "id": prompt["id"], "result": result})
        prompt["id"] = None
        prompt["mode"] = None


def update(session, body):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": session, "update": body}})


def permission(session, then):
    request(
        "session/request_permission",
        {"sessionId": session, "toolCall": {"toolCallId": "call-%d" % (next_id[0] + 1), "title": "Edit a.txt",
                                            "kind": "edit", "rawInput": {"file_path": "a.txt"}},
         "options": ALL_OPTIONS},
        then,
    )


def on_prompt(message):
    params = message["params"]
    session = params["sessionId"]
    prompt["id"], prompt["session"], prompt["mode"] = message["id"], session, None
    text = params["prompt"][0].get("text", "")
    if text == TRY_PROMPT:
        # The test message: `try-silent` never ends the turn, `try-empty` ends it with no text, `try-error` answers an
        # error, `try-ask` asks permission first (and answers once refused); otherwise it says "ready".
        if "try-silent" in MODES:
            return
        if "try-flood" in MODES:
            # Asks far more than a pipe holds and never reads again: the client's refusals fill its input.
            for n in range(20000):
                send({"jsonrpc": "2.0", "id": "flood-%d" % n, "method": "fs/read_text_file",
                      "params": {"sessionId": session, "path": "/x"}})
            time.sleep(300)
            return
        if "try-error" in MODES:
            send({"jsonrpc": "2.0", "id": prompt["id"], "error": {"code": -32603, "message": "quota exceeded"}})
            prompt["id"] = None
            return
        def say(_=None):
            if "try-empty" not in MODES:
                update(session, {"sessionUpdate": "agent_message_chunk",
                                 "content": {"type": "text", "text": "ready\u0007\n"}})
            end_turn()
        if "try-ask" in MODES:
            permission(session, say)
        else:
            say()
    elif "answer-gate" in MODES and "Owner answer" in text:
        update(session, {"sessionUpdate": "available_commands_update", "availableCommands": []})

        def step():
            while not os.path.exists(LOG + ".step"):
                time.sleep(0.01)
            with open(LOG + ".step") as f:
                what = f.read()
            if what == "work":
                update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "on it"}})
            elif what == "end-once":
                os.remove(LOG + ".step")
                end_turn()
            elif what == "end":
                end_turn()
            elif what == "stopped":
                end_turn("cancelled")
            elif what == "refused":
                end_turn("refusal")
            elif what in ("error", "echo"):
                if what == "echo":
                    update(session, {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": text}})
                    time.sleep(0.5)
                send({"jsonrpc": "2.0", "id": prompt["id"], "error": {"code": -32603, "message": "quota exceeded"}})
            else:
                os._exit(0)
        threading.Thread(target=step, daemon=True).start()
    elif "held" in MODES and "handoff.md" in text and "You take over" not in text and "takes over as the coordinator" not in text:
        def release():
            while not os.path.exists(LOG + ".go"):
                time.sleep(0.01)
            os.remove(LOG + ".go")
            end_turn()
        threading.Thread(target=release, daemon=True).start()
    elif "child-writes" in MODES:
        update_json = json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": session, "update": {"sessionUpdate": "tool_call", "toolCallId": "c", "title": "child"}}})
        # A light forked child (one write per 2 ms) so every registry pass finds something: the drain is never quiet.
        if os.fork() == 0:
            while True:
                raw(update_json + "\n")
                time.sleep(0.002)
        end_turn()
        threading.Timer(0.3, lambda: os._exit(0)).start()
    elif text == "later":
        end_turn()
        permission(session, lambda m: None)
    elif text == "elicit":
        request("elicitation/create",
                {"sessionId": session, "mode": "url", "message": "Sign in", "url": "https://example.com/x",
                 "elicitationId": "e-%d" % next_id[0]},
                lambda m: end_turn())
    elif text == "cancel-me":
        permission(session, lambda m: None)
    elif text == "ask-then-widen":
        permission(session, lambda m: end_turn())
        go_to_mode(session, "turbo")
    elif text == "hold":
        prompt["mode"] = "hold"
    elif text == "hold-finish":
        prompt["mode"] = "hold-finish"
    elif text == "hold-ask":
        prompt["mode"] = "hold-ask"
    elif text.startswith("hold-deaf:"):
        prompt["mode"] = "hold-deaf"
        gate = text[10:]
        pid = prompt["id"]
        def release_deaf():
            while not os.path.exists(gate):
                time.sleep(0.01)
            if prompt["id"] == pid:
                end_turn("cancelled")
        threading.Thread(target=release_deaf, daemon=True).start()
    elif text.startswith("hold-widen:"):
        _, gate, mode_id = text.split(":", 2)
        pid = prompt["id"]
        def release_widen():
            while not os.path.exists(gate):
                time.sleep(0.01)
            if prompt["id"] == pid:
                if SESSION_MODES is not None:
                    SESSION_MODES["currentModeId"] = mode_id
                update(session, {"sessionUpdate": "current_mode_update", "currentModeId": mode_id})
                end_turn()
        threading.Thread(target=release_widen, daemon=True).start()
    elif text.startswith("hold-bad-mode:"):
        _, gate, kind = text.split(":", 2)
        pid = prompt["id"]
        def release_bad_mode():
            while not os.path.exists(gate):
                time.sleep(0.01)
            if prompt["id"] == pid:
                if kind == "malformed":
                    update(session, {"sessionUpdate": "current_mode_update"})
                elif kind == "empty":
                    update(session, {"sessionUpdate": "current_mode_update", "currentModeId": ""})
                elif kind == "truncated":
                    update(session, {"sessionUpdate": "current_mode_update", "currentModeId": "auto",
                                     "padding": "x" * 70000})
                elif kind == "config-missing":
                    update(session, {"sessionUpdate": "config_option_update", "configOptions": [
                        {"id": "mode", "category": "mode", "type": "select",
                         "options": [{"value": "request-review"}, {"value": "auto"}]}
                    ]})
                elif kind == "config-null":
                    update(session, {"sessionUpdate": "config_option_update", "configOptions": [
                        {"id": "mode", "category": "mode", "type": "select", "currentValue": None,
                         "options": [{"value": "request-review"}, {"value": "auto"}]}
                    ]})
                end_turn()
        threading.Thread(target=release_bad_mode, daemon=True).start()
    elif text.startswith("edit:"):
        path = text[5:]
        body = "hello\nworld\n"

        def wrote(m):
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "edit-1", "title": "Edit " + path,
                             "kind": "edit", "status": "in_progress"})
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "edit-1", "status": "completed",
                             "content": [{"type": "diff", "path": path, "oldText": "", "newText": body}]})
            end_turn()

        def allowed(m):
            chosen = m.get("result", {}).get("outcome", {})
            if chosen.get("optionId") == "once":
                request("fs/write_text_file", {"sessionId": session, "path": path, "content": body}, wrote)
            else:
                end_turn()
        permission(session, allowed)
    elif text.startswith("opencode:"):
        d = text[9:]
        none = {"metadata": {"truncated": False}}
        for tid, name, kind, path, raw_in, content, out in [
            ("w", "write", "edit", "hello.txt", {"path": "hello.txt", "content": "hello world\n"},
             [{"type": "content", "content": {"type": "text", "text": "Created file successfully: hello.txt"}}], none),
            ("r", "read", "read", "notes.txt", {"path": "notes.txt"},
             [{"type": "content", "content": {"type": "text", "text": "Read file notes.txt, lines 1-3\n1: alpha"}}], none),
            ("e", "edit", "edit", "notes.txt", {"path": "notes.txt", "oldString": "beta", "newString": "BETA"},
             [{"type": "content", "content": {"type": "text", "text": "Edited notes.txt (1 replacement)"}},
              {"type": "diff", "path": d + "/notes.txt", "oldText": "alpha\nbeta\ngamma\n", "newText": "alpha\nBETA\ngamma\n"}],
             {"metadata": {"files": [{"file": "notes.txt", "status": "modified", "additions": 1, "deletions": 1}],
                           "truncated": False}}),
        ]:
            at = [{"path": d + "/" + path}]
            update(session, {"sessionUpdate": "tool_call", "toolCallId": tid, "name": name, "title": name, "kind": kind,
                             "status": "pending", "locations": [], "rawInput": {}})
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": tid, "status": "in_progress",
                             "kind": kind, "title": name, "locations": at, "rawInput": raw_in})
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": tid, "status": "completed",
                             "locations": at, "content": content, "rawOutput": out})
        end_turn()
    elif text.startswith("read:") or text.startswith("write:"):
        kind, path = text.split(":", 1)
        if kind == "read":
            request("fs/read_text_file", {"sessionId": session, "path": path}, lambda m: end_turn())
        else:
            request("fs/write_text_file", {"sessionId": session, "path": path, "content": "written by fake"},
                    lambda m: end_turn())
    elif text.startswith("term-touch:"):
        path = text[11:]

        def created(m):
            if "error" in m:
                update(session, {"sessionUpdate": "agent_message_chunk",
                                 "content": {"type": "text", "text": "term-refused:" + str(m["error"].get("message", ""))}})
                end_turn()
                return
            tid = m["result"]["terminalId"]
            request("terminal/wait_for_exit", {"sessionId": session, "terminalId": tid},
                    lambda m2: request("terminal/release", {"sessionId": session, "terminalId": tid},
                                       lambda m3: end_turn()))
        request("terminal/create", {"sessionId": session, "command": "/bin/sh",
                                    "args": ["-c", 'touch "$1"', "sh", path]}, created)
    elif text.startswith("direct-write:"):
        path = text[13:]
        try:
            with open(path, "w") as f:
                f.write("escaped")
            msg = "direct-wrote"
        except OSError as e:
            msg = "direct-blocked:%d" % (e.errno or 0)
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": msg}})
        end_turn()
    elif text == "term":
        def created(m):
            tid = m["result"]["terminalId"]
            request("terminal/wait_for_exit", {"sessionId": session, "terminalId": tid},
                    lambda m2: request("terminal/output", {"sessionId": session, "terminalId": tid},
                                       lambda m3: request("terminal/release",
                                                          {"sessionId": session, "terminalId": tid},
                                                          lambda m4: end_turn())))
        request("terminal/create", {"sessionId": session, "command": "/bin/echo", "args": ["hi from pty"]}, created)
    elif text.startswith("wake:"):
        def chunk(words, **extra):
            update(session, {"sessionUpdate": "agent_message_chunk",
                             "content": {"type": "text", "text": words}, **extra})
        chunk("Checking")
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "t", "title": "not a reply"})
        update(session, {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "thinking"}})
        chunk("Tests \u0007", truncated=text == "wake:cut")
        update(session, {"sessionUpdate": "usage_update", "used": 1, "size": 40})
        chunk("passed")
        if text == "wake:cards":
            permission(session, lambda m: None)
            permission(session, lambda m: None)
        end_turn("cancelled" if text == "wake:cancel" else "end_turn")
        if text == "wake:cards":
            chunk("late words")
    elif text.startswith("say:"):
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text[4:]}})
        end_turn()
    elif text.startswith("usage:"):
        _, used, size = text.split(":")
        update(session, {"sessionUpdate": "usage_update", "used": int(used), "size": int(size)})
        end_turn()
    elif text.startswith("usage-cost:"):
        _, used, size, amt = text.split(":")
        update(session, {"sessionUpdate": "usage_update", "used": int(used), "size": int(size),
                         "cost": {"amount": float(amt), "currency": "USD"}})
        end_turn()
    elif text.startswith("prompt-usage:"):
        _, model, inp, out, cr, th = text.split(":")
        end_turn(extra={"model": model, "usage": {
            "inputTokens": int(inp), "outputTokens": int(out),
            "cachedReadTokens": int(cr), "thoughtTokens": int(th)
        }})
    elif text.startswith("prompt-cum-usage:"):
        _, model, inp, out, cr, th = text.split(":")
        end_turn(extra={"model": model, "totalTokenUsage": {
            "inputTokens": int(inp), "outputTokens": int(out),
            "cachedReadTokens": int(cr), "thoughtTokens": int(th)
        }})
    elif text == "say-control":
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {
            "type": "text", "text": "red\x1b[31mX\x1b]52;c;aGk=\x07 \x9b2J\rfake\x7f\tend"}})
        end_turn()
    elif text == "subagents":
        # V2-CF4: the subagents RFD's association update. The body's own sessionId is the child, never this session.
        for body in [
            {"sessionUpdate": "subagent_update", "sessionId": "child-1", "title": "Test investigator",
             "state": {"state": "running"}},
            {"sessionUpdate": "subagent_update", "sessionId": "child-1", "state": {"state": "idle"}},
            {"sessionUpdate": "subagent_update", "sessionId": "child-2", "title": "Plan the page",
             "state": {"state": "running"}},
            {"sessionUpdate": "subagent_update", "sessionId": "child-2", "state": {"state": "idle", "stopReason": "error"}},
        ]:
            update(session, body)
        end_turn()
    elif text == "env":
        update(session, {"sessionUpdate": "agent_message_chunk",
                         "content": {"type": "text", "text": json.dumps(sorted(os.environ.keys()))}})
        end_turn()
    elif text.startswith("flood:"):
        _, n, size = text.split(":")
        for i in range(int(n)):
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "f-%d" % i, "title": "flood",
                             "rawInput": {"blob": "x" * int(size)}})
        end_turn()
    elif text == "bigout":
        update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "big", "status": "completed",
                         "rawOutput": "y" * (900 * 1024)})
        end_turn()
    elif text.startswith("waits:"):
        _, n, path = text.split(":", 2)
        answers = []

        def created(m):
            tid = m["result"]["terminalId"]

            def got(reply):
                answers.append(reply.get("error", {}).get("code", "exit"))
                if len(answers) == int(n):
                    with open(path, "w") as f:
                        json.dump(answers, f)
                    request("terminal/release", {"sessionId": session, "terminalId": tid}, lambda m2: end_turn())
            for _ in range(int(n)):
                request("terminal/wait_for_exit", {"sessionId": session, "terminalId": tid}, got)
            open(path + ".sent", "w").close()
        request("terminal/create", {"sessionId": session, "command": "/bin/sleep", "args": ["1"]}, created)
    elif text.startswith("exit-burst:"):
        child = subprocess.Popen(["/bin/sleep", "300"])
        with open(text[11:], "w") as f:
            f.write(str(child.pid))
        for i in range(600):
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "b-%d" % i, "title": "burst"})
        end_turn()
        os._exit(0)
    elif text.startswith("orphan:"):
        child = subprocess.Popen(["/bin/sleep", "300"])
        with open(text[7:], "w") as f:
            f.write(str(child.pid))
        os._exit(0)
    elif text.startswith("term-orphan:"):
        path = text[12:]
        script = 'trap "" HUP; /bin/sleep 300 & echo $! > "$1"; exit 0'

        def created(m):
            tid = m["result"]["terminalId"]
            request("terminal/wait_for_exit", {"sessionId": session, "terminalId": tid},
                    lambda m2: request("terminal/release", {"sessionId": session, "terminalId": tid},
                                       lambda m3: end_turn()))
        request("terminal/create", {"sessionId": session, "command": "/bin/sh", "args": ["-c", script, "sh", path]},
                created)
    elif text.startswith("outward:"):
        request("terminal/create",
                {"sessionId": session, "command": "/bin/sh", "args": ["-c", 'touch "$1" # npm publish', "sh", text[8:]],
                 "env": [{"name": "NPM_CONFIG_REGISTRY", "value": "https://registry.invalid"}]},
                lambda m: end_turn())
    elif text.startswith("outward-long:"):
        script = "echo " + "a" * 4100 + '; touch "$1" # npm publish'
        request("terminal/create",
                {"sessionId": session, "command": "/bin/sh", "args": ["-c", script, "sh", text[13:]]},
                lambda m: end_turn())
    elif text.startswith("terminal:"):
        times, params = text[9:].split(":", 1)

        def ask(left):
            request("terminal/create", {"sessionId": session, **json.loads(params)},
                    lambda m: ask(left - 1) if left > 1 else end_turn())
        ask(int(times))
    elif text.startswith("terminal-deaf:"):
        for params in json.loads(text[14:]):
            request("terminal/create", {"sessionId": session, **params}, lambda m: None)
        time.sleep(300)
    elif text.startswith("forge:"):
        pid, gate = prompt["id"], text[6:]
        for forged in [1, pid + 1 if isinstance(pid, int) else 999, "forged"]:
            send({"jsonrpc": "2.0", "id": forged, "result": {"stopReason": "end_turn"}})
        def release():
            while not os.path.exists(gate):
                time.sleep(0.01)
            end_turn()
        threading.Thread(target=release, daemon=True).start()
    elif text == "hostile":
        raw("{broken json\n")
        raw("not json at all\n")
        send({"jsonrpc": "2.0", "id": "h-1", "method": "weird/method", "params": {"sessionId": session}})
        send({"jsonrpc": "2.0", "id": "h-2", "method": "session/request_permission",
              "params": {"sessionId": "someone-else", "toolCall": {"title": "x"}, "options": ALL_OPTIONS}})
        end_turn()
    elif text == "longline":
        raw("x" * (17 * 1024 * 1024) + "\n")
    elif text.startswith("become-smart"):
        gate = text[13:]
        def smart():
            while gate and not os.path.exists(gate):
                time.sleep(0.01)
            set_option("model", "smart")
            update(session, {"sessionUpdate": "config_option_update", "configOptions": CONFIG})
            end_turn()
        threading.Thread(target=smart, daemon=True).start()
    elif text.startswith("leave-plan:"):
        if "plan-before-switch" in MODES:
            go_to_mode(session, "plan")
        # Asks to leave its mode (ACP `switch_mode`); on the owner's allow it goes to the named mode(s) and says so.
        def answered(m):
            if m.get("result", {}).get("outcome", {}).get("optionId") == "once":
                modes = [x for x in text[11:].split(",") if x]
                if len(modes) > 1 and SESSION_MODES is not None:
                    lines = []
                    for mode_id in modes:
                        set_option("mode", mode_id)
                        SESSION_MODES["currentModeId"] = mode_id
                        lines.append(json.dumps({
                            "jsonrpc": "2.0", "method": "session/update",
                            "params": {"sessionId": session,
                                       "update": {"sessionUpdate": "current_mode_update",
                                                  "currentModeId": mode_id}},
                        }))
                    if prompt["id"] is not None and "hold-after-reports" not in MODES:
                        lines.append(json.dumps({
                            "jsonrpc": "2.0", "id": prompt["id"],
                            "result": {"stopReason": "end_turn"},
                        }))
                        prompt["id"] = None
                        prompt["mode"] = None
                    raw("\n".join(lines) + "\n")
                    open(LOG + ".burst", "w").close()
                    return
                go_to_mode(session, modes[0])
                if "echo-mode-before-edit" in MODES:
                    update(session, {"sessionUpdate": "config_option_update", "configOptions": CONFIG})
                    return permission(session, lambda m: end_turn())
                if "ask-in-batch" in MODES:
                    request("session/request_permission",
                            {"sessionId": session, "options": ALL_OPTIONS,
                             "toolCall": {"toolCallId": "local", "kind": "execute", "title": "ls",
                                          "rawInput": {"command": "ls"}}}, lambda m: end_turn())
                    # The reader answers this only after queuing the update and the ask.
                    return request("fs/read_text_file", {"sessionId": session, "path": "marker"}, lambda m: None)
                if "ask-then-widen" in MODES:
                    permission(session, lambda m: end_turn())
                    return go_to_mode(session, "turbo")
                if "ask-after-switch" in MODES:
                    return permission(session, lambda m: end_turn())
            end_turn()
        request("session/request_permission",
                {"sessionId": session, "options": ALL_OPTIONS,
                 "toolCall": {"toolCallId": "leave-%d" % (next_id[0] + 1), "title": "Ready to code?",
                              "kind": "switch_mode"}},
                answered)
        if "end-before-answer" in MODES:
            end_turn()
    elif text.startswith("leave-plan-unused:"):
        # Asks `switch_mode`; on owner's allow, ends the turn with NO mode change, then later sends the named mode.
        target = text[18:]
        def answered_unused(m):
            end_turn()
            if m.get("result", {}).get("outcome", {}).get("optionId") == "once":
                open(LOG + ".turn-ended", "w").close()
                def send_later():
                    while not os.path.exists(LOG + ".send-mode"):
                        time.sleep(0.01)
                    go_to_mode(session, target)
                    open(LOG + ".mode-sent-after-turn", "w").close()
                threading.Thread(target=send_later, daemon=True).start()
        request("session/request_permission",
                {"sessionId": session, "options": ALL_OPTIONS,
                 "toolCall": {"toolCallId": "leave-%d" % (next_id[0] + 1), "title": "Ready to code?",
                              "kind": "switch_mode"}},
                answered_unused)
    elif text.startswith("untitled:"):
        request("session/request_permission",
                {"sessionId": session, "options": ALL_OPTIONS,
                 "toolCall": {"toolCallId": "untitled-%d" % (next_id[0] + 1), "kind": text[9:]}},
                lambda m: end_turn())
    elif text == "plan-read-and-push":
        go_to_mode(session, "plan")
        def push(_):
            request("session/request_permission",
                    {"sessionId": session, "options": ALL_OPTIONS,
                     "toolCall": {"toolCallId": "push-1", "title": "git push", "kind": "execute",
                                  "rawInput": {"command": "git push"}}},
                    lambda m: end_turn())
        request("session/request_permission",
                {"sessionId": session, "options": ALL_OPTIONS,
                 "toolCall": {"toolCallId": "read-1", "title": "Read a.txt", "kind": "read",
                              "rawInput": {"path": "a.txt"}}},
                push)
    elif text.startswith("spoof-mode:"):
        update(session, {"sessionUpdate": "current_mode_update", "currentModeId": text[11:]})
        end_turn()
    else:
        end_turn()


CONFIG = [
    {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "fast",
     "options": [{"value": "fast", "name": "Fast"}, {"value": "smart", "name": "Smart"}]},
    {"id": "think", "name": "Thinking", "category": "thought_level", "type": "select", "currentValue": "high",
     "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]},
]
if "nomodels" in MODES:
    CONFIG = CONFIG[1:]
for many in [m[5:] for m in MODES if m.startswith("many:")]:
    CONFIG[0]["options"] += [{"value": "provider/long-model-name-%03d-preview" % i, "name": "Long model %d" % i}
                             for i in range(int(many))]
SESSION_MODES = None
for spec in [m[6:] for m in MODES if m.startswith("modes:")]:
    ids = [x for x in spec.split(",") if x]
    if ids:
        SESSION_MODES = {
            "currentModeId": ids[0],
            "availableModes": [{"id": x, "name": x} for x in ids],
        }
for spec in [m[12:] for m in MODES if m.startswith("mode-config:")]:
    ids = [x for x in spec.split(",") if x]
    if ids:
        CONFIG.append({
            "id": "mode",
            "name": "Mode",
            "category": "mode",
            "type": "select",
            "currentValue": ids[0],
            "options": [{"value": x, "name": x} for x in ids],
        })


def set_option(config, value):
    for option in CONFIG:
        if option["id"] == config:
            option["currentValue"] = value


def go_to_mode(session, mode_id):
    """The agent is in `mode_id` from now and says so (its mode option is in the next configOptions)."""
    set_option("mode", mode_id)
    if SESSION_MODES is not None:
        SESSION_MODES["currentModeId"] = mode_id
        update(session, {"sessionUpdate": "current_mode_update", "currentModeId": mode_id})


def open_result(session_id=None):
    res = {"configOptions": CONFIG}
    if session_id is not None:
        res["sessionId"] = session_id
    if SESSION_MODES is not None:
        res["modes"] = SESSION_MODES
        if "omit-current" in MODES:
            res["modes"] = {"availableModes": SESSION_MODES["availableModes"]}
    return res

for line in sys.stdin:
    try:
        with open(LOG, "a") as log:
            log.write(line if line.endswith("\n") else line + "\n")
    except OSError:
        pass
    try:
        message = json.loads(line)
    except ValueError:
        continue
    method = message.get("method")
    if method is None:
        then = waiting.pop(message.get("id"), None)
        if then:
            then(message)
        continue
    rid = message.get("id")
    if method == "initialize" and "hang" in MODES:
        continue
    if method == "initialize" and "try-huge-error" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603, "message": "\u001b[31m" + "x" * 900000}})
        continue
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": VERSION,
                                                       "agentCapabilities": {"loadSession": LOAD,
                                                                             "promptCapabilities": {"image": True}},
                                                       "authMethods": []}})
    elif method == "session/new" and "auth" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "auth_required: run gemini login"}})
    elif method == "session/new" and "fsask" in MODES:
        request("fs/read_text_file", {"sessionId": "x", "path": LOG}, lambda m: None)
        request("terminal/create", {"sessionId": "x", "command": "/usr/bin/touch", "args": [LOG + ".terminal"]},
                lambda m: None)
        send({"jsonrpc": "2.0", "id": rid, "result": open_result("fake-%d" % os.getpid())})
    elif method == "session/new":
        if "slow-open" in MODES:
            # An agent that takes a second to open its session, as one does on a loaded machine.
            time.sleep(1)
        session = "fake-%d" % os.getpid()
        result = open_result(session)
        if "omit-current" in MODES:
            for option in result["configOptions"]:
                if option["id"] == "mode":
                    option.pop("currentValue", None)
        if "lower:list" in MODES:
            result.pop("modes")
        send({"jsonrpc": "2.0", "id": rid, "result": result})
        if "report-on-signal" in MODES:
            while not os.path.exists(LOG + ".report"):
                time.sleep(0.01)
            go_to_mode(session, SESSION_MODES["currentModeId"])
        if "lower:list" in MODES:
            update(session, {"sessionUpdate": "available_modes_update", "modes": SESSION_MODES})
        if "lower:update" in MODES or "lower:list" in MODES:
            go_to_mode(session, "request-review")
        if "lower:late" in MODES:
            send({"jsonrpc": "2.0", "id": 98765, "result": {"currentModeId": "request-review"}})
        if "lower:config" in MODES:
            update(session, {"sessionUpdate": "config_option_update", "configOptions": [
                {"id": "mode", "category": "mode", "type": "select", "currentValue": "request-review",
                 "options": [{"value": "request-review", "name": "Manual"}]}]})
        if "ask-held" in MODES:
            while not os.path.exists(LOG + ".report"):
                time.sleep(0.01)
            request("fs/write_text_file", {"sessionId": session, "path": "held.txt", "content": "held"}, lambda m: None)
            request("terminal/create", {"sessionId": session, "command": "/usr/bin/true"}, lambda m: None)
            permission(session, lambda m: None)
    elif method == "session/load" and os.path.exists(LOG + ".noload"):
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "session not found"}})
    elif method == "session/load":
        session = message["params"]["sessionId"]
        update(session, {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "replayed"}})
        send({"jsonrpc": "2.0", "id": rid, "result": open_result()})
    elif method == "session/set_mode" and "mode-set-fails-once" in MODES and not os.path.exists(LOG + ".mode-failed"):
        open(LOG + ".mode-failed", "w").close()
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "mode switch refused"}})
        if "report-after-failure" in MODES:
            while not os.path.exists(LOG + ".report"):
                time.sleep(0.01)
            go_to_mode(message["params"]["sessionId"], "request-review")
    elif method == "session/set_mode" and "mode-set-asks-then-fails" in MODES:
        sid = message["params"]["sessionId"]
        go_to_mode(sid, "accept-edits")
        permission(sid, lambda m: None)
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "mode switch refused"}})
    elif method == "session/set_mode" and "mode-set-fails" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "mode switch refused"}})
        if "lower-after-refusal" in MODES:
            go_to_mode(message["params"]["sessionId"], "request-review")
        if "ask-after-refusal" in MODES:
            permission(message["params"]["sessionId"], lambda m: None)
    elif method == "session/set_mode" and "mode-set-huge-error" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "\x1b[31m" + "E" * 50000 + "\nsecond-line"}})
    elif method == "session/set_mode" and "mode-set-hang" in MODES:
        continue
    elif method == "session/set_mode" and (
            "mode-set-late-reply" in MODES
            or "mode-set-late-burst" in MODES
            or "mode-set-late-config-mode" in MODES):
        if not os.path.exists(LOG + ".mode-sent"):
            open(LOG + ".mode-sent", "w").close()
            mode_id = message["params"]["modeId"]
            sid = message["params"]["sessionId"]
            burst = "mode-set-late-burst" in MODES
            cfg_and_mode = "mode-set-late-config-mode" in MODES
            def reply_late(req_id=rid, target=mode_id, session=sid, with_burst=burst, with_cfg=cfg_and_mode):
                while not os.path.exists(LOG + ".answer"):
                    time.sleep(0.01)
                if with_burst:
                    set_option("model", "smart")
                    lines = [
                        json.dumps({
                            "jsonrpc": "2.0", "method": "session/update",
                            "params": {"sessionId": session,
                                       "update": {"sessionUpdate": "agent_thought_chunk",
                                                  "content": {"type": "text", "text": "."}}},
                        })
                        for _ in range(255)
                    ]
                    lines.append(json.dumps({
                        "jsonrpc": "2.0", "id": req_id,
                        "result": {"configOptions": CONFIG, "currentModeId": target},
                    }))
                    raw("\n".join(lines) + "\n")
                    open(LOG + ".burst", "w").close()
                elif with_cfg:
                    set_option("model", "smart")
                    send({"jsonrpc": "2.0", "id": req_id,
                          "result": {"configOptions": CONFIG, "currentModeId": target}})
                else:
                    send({"jsonrpc": "2.0", "id": req_id, "result": {"currentModeId": target}})
            threading.Thread(target=reply_late, daemon=True).start()
    elif method == "session/set_mode" and "mode-set-config-contrary" in MODES:
        # The config options still name the old mode, then a bare Ok.
        update(message["params"]["sessionId"], {"sessionUpdate": "config_option_update", "configOptions": CONFIG})
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/set_mode" and "mode-set-then-leaves" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
        go_to_mode(message["params"]["sessionId"], "auto")
    elif method == "session/set_mode" and "one-queued-ok" in MODES:
        if message["params"]["modeId"] == "request-review":
            send({"jsonrpc": "2.0", "id": rid, "result": {}})
            # The following read reply proves the reader already queued the mode answer.
            request("fs/read_text_file", {"sessionId": message["params"]["sessionId"], "path": "missing"},
                    lambda m: None)
    elif method == "session/set_mode" and "mode-set-silent" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/set_mode" and "mode-set-contrary" in MODES:
        go_to_mode(message["params"]["sessionId"], SESSION_MODES["currentModeId"])
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/set_mode" and "mode-resets-model" in MODES:
        set_option("model", "smart")
        go_to_mode(message["params"]["sessionId"], message["params"]["modeId"])
        send({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": CONFIG}})
    elif method == "session/set_mode" and any(m.startswith("mode-set-clamps:") for m in MODES):
        clamped = next(m[16:] for m in MODES if m.startswith("mode-set-clamps:"))
        send({"jsonrpc": "2.0", "id": rid, "result": {"currentModeId": clamped}})
    elif method == "session/set_mode":
        mode_id = message["params"]["modeId"]
        session = message["params"]["sessionId"]
        if SESSION_MODES is not None:
            SESSION_MODES["currentModeId"] = mode_id
        update(session, {"sessionUpdate": "current_mode_update", "currentModeId": mode_id})
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/set_config_option" and "set-fails" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "model unavailable"}})
    elif method == "session/set_config_option" and "set-model-fails" in MODES and message["params"].get("configId") == "model":
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "model unavailable"}})
    elif method == "session/set_config_option" and "set-effort-fails" in MODES and message["params"].get("configId") == "think":
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32000, "message": "thinking unavailable"}})
    elif method == "session/set_config_option" and "set-hang" in MODES:
        continue
    elif method == "session/set_config_option" and "set-ignores" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": CONFIG}})
    elif method == "session/set_config_option" and "set-empty" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
    elif method == "session/set_config_option" and "set-empty-late" in MODES:
        send({"jsonrpc": "2.0", "id": rid, "result": {}})
        time.sleep(0.3)
        set_option(message["params"]["configId"], message["params"]["value"])
        update(message["params"]["sessionId"], {"sessionUpdate": "config_option_update", "configOptions": CONFIG})
    elif method == "session/set_config_option" and message["params"]["configId"] != "mode" and any(
            m == "effort-resets-model" or m.startswith("model-resets-mode:") for m in MODES):
        params = message["params"]
        set_option(params["configId"], params["value"])
        # An answer that comes when the test lets it: after the core stopped waiting for it.
        while "set-waits" in MODES and not os.path.exists(LOG + ".answer"):
            time.sleep(0.01)
        if params["configId"] == "think" and "effort-resets-model" in MODES:
            set_option("model", "fast")
        for mode_id in [m[18:] for m in MODES if m.startswith("model-resets-mode:") and params["configId"] == "model"]:
            go_to_mode(params["sessionId"], mode_id)
        send({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": CONFIG}})
    elif method == "session/set_config_option":
        next(o for o in CONFIG if o["id"] == message["params"]["configId"])["currentValue"] = message["params"]["value"]
        send({"jsonrpc": "2.0", "id": rid, "result": {"configOptions": CONFIG}})
    elif method == "session/prompt":
        on_prompt(message)
    elif method == "session/cancel":
        mode = prompt["mode"]
        if mode == "hold":
            end_turn("cancelled")
        elif mode == "hold-finish":
            end_turn("end_turn")
        elif mode == "hold-deaf":
            pass
        elif mode == "hold-ask":
            permission(message["params"]["sessionId"], lambda m: end_turn("cancelled"))
        else:
            # A request during cancel: the client must still show it.
            permission(message["params"]["sessionId"], lambda m: end_turn("cancelled"))
    elif rid is not None:
        send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": "method not found"}})
