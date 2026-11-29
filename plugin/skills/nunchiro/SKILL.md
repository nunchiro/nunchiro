---
name: nunchiro
description: "Control other coding agents through the `nunchiro` CLI: start workers, prompt them, wait, read their results and answer their startup dialogs. Use when the user mentions Nunchiro or asks you to run work in other Nunchiro agents. Requires NUNCHIRO_SESSION to be set. Not for splitting one task into parallel lanes (use orchestration) or for your own built-in subagents."
---

# Nunchiro

The `nunchiro` CLI starts other agents (Claude, Codex) and talks to the ones you started. If
`test -n "${NUNCHIRO_SESSION:-}" && echo inside` prints nothing, you are not in Nunchiro: tell the user and stop.
`nunchiro --help` lists commands; there is no per-command help (`agent start --help` starts a session `--help`).

```
nunchiro agent start <name> --kind claude|codex --project "$PWD" [--model <m>] [--worktree] [-- <agent args>...]
nunchiro agent prompt <name> "<text>" [--wait] [--until done|idle|blocked]... [--timeout <ms>]
nunchiro agent wait <name> --until working|done|idle|blocked|failed|exited [--timeout <ms>]
nunchiro agent read <name> [--lines N] [--source screen|transcript]
nunchiro agent get <name> --json
nunchiro agent send-keys <name> esc
nunchiro session close <session-id>
```

Any name you did not give `agent start` (your own session too) is refused as `agent not found in grants`: expected.

## Run a worker

```bash
nunchiro agent start w1 --kind claude --project "$PWD" --model haiku
nunchiro agent read w1
nunchiro agent prompt w1 "Write notes.txt: done" --wait --until done --timeout 300000
nunchiro agent read w1 --lines 40
```

- Read before you prompt: a dialog may be open. `--worktree` gives a worker its own git worktree. Several workers:
  start all, prompt each without `--wait`, then `agent wait` each. A timeout means it still runs.
- A wait exits 2 when the worker is blocked (dialog, permission prompt, question) and `blocked` is not listed; what
  it asks is under `pending` on stdout. Exit 1 is a failure (timeout, ended, refused).
- A startup dialog (folder trust, hook review) refuses prompts (`agent_blocked`). Answer it only with
  `agent send-keys <name> esc` (it can end the worker); any other choice, a permission allow and a worker's question
  are the user's: report what it asks.
- A prompt starting with `/` is refused unless it is `/clear` or `/compact`; say it in plain words.
- `agent get <name> --json` gives `status`, `completion_seq` (one more per finished turn) and `id`; close a finished
  worker with `nunchiro session close <id>` unless the user may continue with it.

## More, on demand

`nunchiro skill get nunchiro --file <file>`, when the task needs it:

- `dialogs.md`: dialogs, permission prompts and questions, step by step.
- `workers.md`: parallel workers, the send queue, results, another Mac, other commands.
- `widgets.md`: a widget for the Nunchiro window.
- `browser.md`: your browser space (`nunchiro browser`).
