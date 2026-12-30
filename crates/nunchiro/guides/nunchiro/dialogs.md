# Nunchiro: dialogs, permission prompts and questions

A new worker can open a dialog before it accepts a prompt (folder trust, hook review). `agent prompt` is refused with
`agent_blocked` while one is open. A session token may answer a dialog with Esc (deny) only:

1. `nunchiro agent read <name>` and read the dialog.
2. Run `nunchiro agent send-keys <name> esc`. Any other keys are refused (`agent_blocked: unverified answer keys` or
   `dialog choices are terminal-only`); do not try option numbers or `down enter`.
3. Esc can end the worker. When `nunchiro agent get <name> --json` shows `exited`, start it again in a folder the user
   already trusts.
4. When the dialog has no option that Esc can answer, stop and tell the user what it asks. Choosing an option that saves
   trust or changes settings is the user's decision, made in the Nunchiro window or in the terminal.
5. `nunchiro agent read <name>` again to confirm the composer is ready, then prompt.

A worker's permission prompt (tool approval) is the user's to answer. You may press Esc (deny) and report what the worker
asked. Only when the user has turned on permission answering for the project may you allow it, and then only with a
"this time only" option; with it off, no allow is accepted. A worker's question with numbered options you may answer
only when the user's words or the project's rules settle it: `nunchiro agent send-keys <name> <option> enter` (for
example `2 enter`); the core takes only an option it verified. A plan approval takes Esc only; the user approves it.
Any other question is the user's: report what the worker asks and that it is blocked.

## Files that hold rights

An edit of a file that holds rights in Nunchiro's folder (`settings.json`, `approvals.json`, …) asks the user on a card,
except in Full access. When it is refused, tell the user the way that the refusal names; take no other road.

## Slash commands

A prompt or composer line that starts with `/` is refused unless it is `/clear` or `/compact`, except inner lines of a
bracketed paste after visible text starting with a word holding two or more `/` (such as `//...` or `/path/...`). Put
the instruction in plain words instead of a slash command.
