#!/usr/bin/python3
"""Fake Antigravity managed runtime (the single executable `antigravity` 1.5.28) for install and lifecycle tests.

Started as `antigravity acp --gemini-dir DIR --app-data-dir antigravity-acp` with self-update and the Keychain off;
any other start exits 2 at once. Signed-in state is kept in `<GEMINI_HOME>/signed-in`, and `<GEMINI_HOME>/argv` gets
the arguments of the last start.
"""
import json
import os
import sys
import time

if "--version" in sys.argv[1:]:
    print("antigravity 1.5.28")
    sys.exit(0)

ARGS = sys.argv[1:]
if (ARGS[:2] != ["acp", "--gemini-dir"] or ARGS[3:] != ["--app-data-dir", "antigravity-acp"]
        or os.environ.get("AGY_CLI_DISABLE_AUTO_UPDATE") != "true"
        or os.environ.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE") != "1"):
    sys.exit(2)

GEMINI_HOME = os.environ.get("GEMINI_HOME", "")
if GEMINI_HOME:
    with open(os.path.join(GEMINI_HOME, "argv"), "w") as argv:
        argv.write(" ".join(ARGS))
STATE = os.path.join(GEMINI_HOME, "signed-in") if GEMINI_HOME else ""
HOLD = os.path.join(GEMINI_HOME, "hold-auth") if GEMINI_HOME else ""
CONFIG_OPTIONS = [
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


def send(msg):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **msg}) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    try:
        msg = json.loads(line)
    except Exception:
        continue
    method, rid = msg.get("method"), msg.get("id")
    if method == "initialize":
        send({
            "id": rid,
            "result": {
                "protocolVersion": 1,
                "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.28"},
                "agentCapabilities": {"auth": {"logout": {}}},
                "authMethods": [
                    {"id": "oauth-personal", "name": "Log in with Google"},
                    {"id": "gemini-api-key", "name": "Gemini API key"},
                ],
            },
        })
    elif method == "authenticate":
        if HOLD and os.path.exists(HOLD):
            time.sleep(30)
        if STATE:
            os.makedirs(GEMINI_HOME, exist_ok=True)
            open(STATE, "w").close()
        send({"id": rid, "result": {}})
    elif method == "session/new":
        if STATE and os.path.exists(STATE):
            send({"id": rid, "result": {"sessionId": "agy-s1", "configOptions": CONFIG_OPTIONS}})
        else:
            send({"id": rid, "error": {"code": -32000, "message": "auth_required"}})
    elif method == "logout":
        if STATE and os.path.exists(STATE):
            os.remove(STATE)
        send({"id": rid, "result": {}})
    elif method == "session/prompt":
        send({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ready."}}}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
