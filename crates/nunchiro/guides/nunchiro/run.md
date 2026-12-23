# Nunchiro: run a worker

`nunchiro --help` lists commands; there is no per-command help (`agent start --help` starts a session `--help`).

```
nunchiro agent start <name> --kind claude|codex|shell --project "$PWD" [--model <m>] [--worktree] [-- <agent args>...]
nunchiro agent prompt <name> "<text>" [--wait] [--until done|idle|blocked]... [--timeout <ms>]
nunchiro agent wait <name> --until working|done|idle|blocked|failed|exited [--timeout <ms>]
nunchiro agent read <name> [--lines N] [--source screen|transcript]
nunchiro agent get <name> --json
nunchiro agent send-keys <name> esc
nunchiro session close <session-id>
```

`<name>` accepts a full session id, a label, or a unique `>= 6`-char hex id prefix (ambiguous labels or prefixes are refused; `nunchiro session close` requires the exact full session id). An unreachable or unknown name is refused (`agent not found`).

## Run a worker

```bash
nunchiro agent start w1 --kind claude --project "$PWD" --model haiku
nunchiro agent read w1
nunchiro agent prompt w1 "Write notes.txt: done" --wait --until done --timeout 300000
nunchiro agent read w1 --lines 40
```

For work that takes more than about a minute, send the prompt without `--wait` and end your turn.

- Give each worker a short unique name; read it before you prompt (a dialog may be open). `--` passes arguments to
  the agent unchanged. A timeout means the worker still runs.
- A wait exits 2 when the worker is blocked (dialog, permission prompt, question) and `blocked` is not listed (what
  it asks is in `pending`). A failed or quit worker ends a `done`/`idle` wait at once (`agent_ended: <id> is failed`
  or `exited`). Exit 1: timeout, ended, refused.
- A startup dialog (folder trust, hook review) refuses prompts (`agent_blocked`); you may answer it only with
  `agent send-keys <name> esc`. A question's numbered option you may pick only when the user's words or the
  project's rules settle it (how: `dialogs.md`; the core takes only an option it verified). Other choices are the user's: a plan
  approval, and a permission allow unless the user turned on permission answering for the project (then "this time
  only"). On exit 2 or `agent_blocked`, read
  `dialogs.md` first.
- A prompt sent to a worker that is not yet ready for input (busy, blocked, or starting) waits in its send queue (not yet
  delivered); the command prints a queued notice and the exact `nunchiro agent cancel <id> <send-id>` command to drop it.
- Send follow-ups to a worker on the same Mac with `nunchiro agent send --to <name> "<text>"` (`workers.md`, Follow-ups).
- A prompt starting with `/` is refused unless it is `/clear` or `/compact`; say it in plain words.
- `agent get <name> --json` gives `status`, `completion_seq` (+1 per finished turn) and `id`; close a finished
  worker with `nunchiro session close <id>` unless the user may go on with it.
