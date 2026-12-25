# Second machine over SSH

Each Mac runs its own core. Install the same Nunchiro version on the other Mac explicitly;
Nunchiro never installs it, enables Remote Login or edits SSH configuration. A share link (below) only fills the
Add machine form and pins one host key; it is not a pairing secret.
From an existing checkout on that Mac:

```sh
cargo install --locked --path crates/nunchiro --root "$HOME/.local"
```

Put `$HOME/.local/bin` on the remote login shell's PATH. The SSH command runs the relay in the remote user's login
shell (`$SHELL`, or `/bin/sh` when unset), so a Linux host without zsh works:
`sh -c 'exec "${SHELL:-/bin/sh}" -lc "exec nunchiro machine relay"'` (one-shot requests) or the same with
`relay --stream` (the channel below). The command is fixed text; the alias, host, user and port are separate
ssh arguments. Configure an SSH alias in your own
`~/.ssh/config` and verify its host key as the user before using it. Nunchiro uses `BatchMode=yes`,
`ConnectTimeout=3`, and `StrictHostKeyChecking=yes`; unknown or changed host keys fail without acceptance or prompts.
A fresh checkout needs no SSH configuration for local commands or fake-transport checks.

## Share link (ticket 1050)

Settings > SSH machines > **Share this Mac** shows a link for Add machine on the other Mac:

```text
nunchiro-machine:v1?host=<name>&user=<user>&port=<port>&hostkey=SHA256:<fingerprint>[&label=<name>]
```

- **What it holds.** `host` is this Mac's local host name (`<LocalHostName>.local`), or its Tailscale name when
  Tailscale runs (a picker shows each; no network scan). `user` is `$USER`. `port` is the first `Port` in
  `/etc/ssh/sshd_config.d/*` or `/etc/ssh/sshd_config`, else 22. `hostkey` is the fingerprint of
  `/etc/ssh/ssh_host_ed25519_key.pub` (read only). `label` is the local host name and becomes the machine's alias.
  When Remote Login is off (nothing answers on that port), the page says how to turn it on instead of a link.
- **What a leaked link gives.** A host name, a user name, a port and a public fingerprint. No password, key or token:
  it gives no access. Signing in still needs your own SSH key on that Mac.
- **Paste link.** Add machine > Paste link parses the link strictly (fields above only, each once; host
  `[A-Za-z0-9.-]`, user `[A-Za-z0-9._-]`, neither starting with `-`; port 1-65535; `SHA256:` and 43 base64
  characters; at most 1 KB), fills Host, User and Port, and shows the fingerprint. Nothing is added before Add.
  Editing Host, User or Port drops the link.
- **Test.** `ssh-keyscan -t ed25519 -p <port> -- <host>` reads the live key (no login). Equal to the link: that one
  line is written to `NUNCHIRO_HOME/known_hosts.d/<alias>`, and the usual batch-mode Test runs. Different: refused
  with both fingerprints, nothing written. `~/.ssh/config` and `~/.ssh/known_hosts` are never written.
- **Afterwards.** For an alias with that file, every ssh command adds
  `-o UserKnownHostsFile=~/.ssh/known_hosts ~/.ssh/known_hosts2 NUNCHIRO_HOME/known_hosts.d/<alias>`;
  `BatchMode=yes` and `StrictHostKeyChecking=yes` stay, so a key that changes later fails as before. When your key
  is not accepted, the form shows `ssh-copy-id -p <port> <user>@<host>` to run yourself.
- **Jump host, ProxyCommand, identity file.** No form fields: set them for the host in `~/.ssh/config`, which the
  Host field already reads.

## Persistent channel (V2-12m-a)

What you install: Nunchiro on the remote Mac (above), an SSH alias, and its host key in `known_hosts`. Nunchiro
installs, enables and restarts nothing there.

- **ControlMaster.** The first owner snapshot (the window, or `nunchiro snapshot` outside every session) starts one
  OpenSSH ControlMaster per alias, owned by the local core. Its options go on the command line with `-o` only
  (`ControlMaster=yes`, `ControlPersist=no`, `ServerAliveInterval=15`, `ServerAliveCountMax=2`, `ControlPath=…`) next
  to the three above; your ssh config is read as always and never written. The master has read it, so a request that
  rides the master skips it (`-F none`) and never connects by itself (`ProxyCommand=/usr/bin/false`): when the master
  has just died, that request fails. It still sends `LANG` and `LC_*` (`SendEnv`) when the settings the master read
  do so, as on macOS, because a request may start the remote core. When sshd gives the master no more sessions
  (`MaxSessions`, 10 by default), nothing of the request was sent, and it goes once more over its own connection with
  your settings; the time limit holds for both together. With no control socket, a request opens its own connection
  with your settings. A session token's snapshot never starts one. The master and its process group end with the core;
  when the core dies its stdin closes and the remote relay exits.
- **ControlPath.** `NUNCHIRO_HOME/mux/<n>`, where `<n>` counts this core's channels (no two aliases share a socket,
  and the path stays under the macOS 103-byte socket limit). The `mux` folder is created with mode 0700. If it exists
  as a symlink, is owned by another user, or has any other mode, the channel is refused (state `down`) and the folder
  is left as it is; fix it yourself. A leftover socket in it is removed before a new master binds.
- **Pushed rows.** The master's session runs `nunchiro machine relay --stream`. It sends a hello line, then the full
  list of the remote core's session rows (with their waiting items), and after it only what changed. The remote side
  reads its own core over the local socket every 200 ms and compares each row with what it sent last. A changed or new
  row goes at once and whole, but without its log of sent messages when that did not change; a removed row goes as its
  id. Changes of `last_activity` alone (terminal output moves it) go together about every 10 s. That message goes also
  when it is empty, as a sign of life. A new `ssh_login` value, or an order of rows that is not "the old ones, then
  the new ones", sends the full list again. New sessions stand at the end, because the list is in the order of the
  starts.
  The local core keeps the rows as received and shows them again as a whole after each finished check, also one with
  clocks alone, so an item appears once however often it is sent. Clocks alone are no push for the answered cards
  below: such a card stays hidden. Snapshots no longer start SSH requests.
- **Numbers.** Full lists and changes are numbered from 1 on each connection. Any other number than the next one means
  that a change was lost: the connection ends, and the next one starts with a full list.
- **An older Nunchiro on one side.** The local core asks for single rows with the line `rows 1` after its machine id.
  An older relay ignores that line and sends full lists without numbers. An older local core does not ask, and gets a
  full list for each change.
- **Requests.** `--machine` requests and answers ride the master (`-o ControlMaster=no -o ControlPath=…`) while it is
  up, and open their own connection otherwise. An answer leaves only for an item in the pushed rows and is taken out
  of them as it is sent, so a repeated answer is refused locally; a failed send puts it back. A push built before the
  remote applied the answer does not show the item again; once a push no longer holds it, its id is free again.
- **Answers while the channel is not up.** They still go, over their own SSH connection, from the last pushed rows.
  This is safe because the remote side checks again: the relay takes one answer per item id (it creates
  `NUNCHIRO_HOME/relay-answered/<id>` on the remote Mac once, swept after a day, and releases it whenever the answer
  did not apply: the core refused it, or the core could not be reached), and the remote queue answers only an item that
  is still pending. A claim left by a relay that died before applying does not block: if the item is still pending the
  next answer goes ahead. A retry after a lost reply whose answer did apply gets `already answered`, which counts as
  done and drops the row; if a second push after it still lists the item, the item shows again. An item the remote no longer
  holds gets
  `decision not found`, which is refused and drops the row. A local error before sending (such as recording the
  machine) leaves the item listed.
- **Reconnect.** A dropped master is retried after 1, 2, 4, 8, 16, then every 30 seconds. The first message with
  clocks resets that (from an older relay: the first list). The link also ends when no list that can be read came
  within 60 s after the hello, or, with a relay that numbers its lines, when no byte came for 90 s. On each reconnect
  the relay sends the full current rows, so items raised during the gap arrive. While it is not up, the last rows stay
  with a problem card saying why.
- **Untrusted lines.** Each relay line is data: a malformed, unknown or repeated-hello line is dropped (when it was a
  change, the next number shows the gap, after about 10 s at most). Rows with an invalid or repeated id, and
  items of another session, are dropped; a line over 8 MiB drops the master. No relay line answers or approves
  anything locally. ssh's stderr reaches only the status text, without control characters and cut to 512 characters.
- **State.** `nunchiro machine status` reports, for an alias with a channel, `channel`: `state` (`connecting`, `up`,
  `reconnecting`, `down`, `version_mismatch`), `since_ms`, `error`, `local_protocol`, `remote_protocol` and
  `remote_version`, without another SSH request. Settings > Advanced > Machines (V2-12m-b) reads the same.

## Core start from an SSH login (macOS)

macOS ties the login keychain to the session a process was started in. A core started as the child of an SSH login,
and every agent it starts, cannot read it: Claude Code says "Not logged in" and `gh` says its token is invalid. So a
`nunchiro` command that runs inside an SSH login (the relay included) and finds no core does not start one itself:

- **With someone logged in at that Mac's screen.** It loads a one-shot launchd job into that user's login session
  (`launchctl bootstrap gui/<uid>`, label `dev.nunchiro.core-start.<pid>`), which runs `nunchiro serve start --here`
  there with `NUNCHIRO_HOME` and launchd's own environment, as the app starts its core. When the core answers (or
  after 10 seconds) the job is removed again (`launchctl bootout`), and its file, written to the temp folder with
  mode 0600, is deleted right after loading. Nothing is added to `~/Library/LaunchAgents`, nothing stays loaded, and
  the core stops as any core does (`nunchiro serve stop`).
- **With nobody logged in.** launchd has no login session, so the core starts inside the SSH login as before. The
  relay then tells the machine that drives it, and `nunchiro machine status` and Settings > Advanced > Machines
  there say that the other Mac's agents may not be signed in. Log in at that Mac's screen, run
  `nunchiro --machine <m> serve restart` (the next core starts in the login session), and start its sessions again:
  agents that were already running stay where they were started.

To macOS a core started this way is its own program, not part of the SSH login: files under Desktop, Documents or
Downloads, or on an external volume, can need the user's consent on that Mac's screen the first time.
A restart asked from inside a session still starts the next core from the old core's record, in the same place.
The job also removes itself when its run ends, so a dropped connection leaves none behind. Other systems start the
core directly, and so does a test run: one that names its keychain (`NUNCHIRO_KEYCHAIN`, as the tests and scenarios
do) or whose home is under the temp folder, unless `NUNCHIRO_LAUNCHCTL` names the `launchctl` executable for a fixture.

## Version window

Local and remote compare the relay protocol (`nunchiro_core::machines::PROTOCOL`, now 3; 1 was the v1a relay), not
the package version. The local core accepts a remote on its own protocol or the previous one. A remote on an older or
newer protocol gives `version_mismatch` with both protocols and versions, which the problem card shows; the remote
core is not restarted, its agents keep running, and no request is sent to it until a later reconnect says hello on an
accepted protocol. A v1a remote has no `--stream` relay; it shows as `version_mismatch` (protocol 1). The relay
therefore accepts requests on its own protocol and the next one; a request without a
protocol (a v1a client) still needs exactly the same package version.

```sh
nunchiro machine status [<label>]
nunchiro --machine <m> ...
nunchiro --machine macbook session start --kind claude --project '/remote/project' --label worker
nunchiro --machine macbook agent prompt worker 'Reply with OK only.' --wait --until done
nunchiro --machine macbook agent read worker
nunchiro snapshot --json
```

Replace bracketed placeholders; `machine status` without a label checks configured and remembered
aliases. It reports `reachable`, `unreachable`, or `version_mismatch`, with an error when applicable.
Both cores must be within the version window below. Each SSH request has a six-second
wall-clock bound, including subprocess descendants; longer remote operations can have completed
when a timeout is reported. Inspect status before repeating a state-changing command.
The internal relay accepts a versioned JSON request on stdin and returns one serialized API result.
Requests are capped at 512 KiB and replies at 8 MiB, like the local socket protocol.
`NUNCHIRO_SSH` overrides the executable for fixtures; it is core startup configuration.

## Session authority

Owner calls (no `NUNCHIRO_TOKEN`, from outside every Nunchiro session) carry SSH user authority; the remote
CLI the SSH relay runs is outside the remote core's sessions, so it stays the owner there. A session's CLI always authenticates
to its local core first. For remote starts, the owner must configure a project mapping in the
local `NUNCHIRO_HOME/settings.json`. Settings > Machines edits the folders in the window (Project folders), and the
owner's `machine_set` request writes them too; neither needs a core restart. A hand edit of settings.json is read at
the next core start:

```json
{
  "machines": {
    "macbook": {
      "projects": {
        "/absolute/canonical/local/project": "/absolute/remote/project"
      }
    }
  }
}
```

A session passes that mapped remote path as `--project`. An unmapped project is refused. Remote
workers are recorded locally by alias, remote session ID and remote project, with the local
session as parent. Only that parent may prompt, send keys, read, wait on, close, label or answer
the worker. Existing permission, startup-dialog, composed-input and send-log guards also run on
the remote core; startup dialogs remain deny/Esc-only. Agents never receive a remote owner token.
The existing same-user threat model remains: these grants govern callers using session tokens,
and do not contain a hostile process with the user's filesystem/SSH authority.

A remote session that waits at a start question (Claude's folder trust) shows on the driving machine as that
question's card on the session's row, like a local one. The owner's window can approve it over a verified SSH
`machine relay` (plain CLI/socket answers, session tokens, and paired browsers remain refused). A prompt the owner sends
it (`nunchiro --machine <m> agent prompt`) is kept in the session's queue until the question is answered,
or `agent cancel` drops it; the command says which session waits, on which machine, and what to
do. Trusting the folder once avoids the question at later starts.

A session keeps its remote workers when either core restarts, or both. Its first request to another machine gives its
run a random name, saved in `sessions.json` before the request leaves. The other core keeps that name as the parent of
the workers, over its own restarts too. Rights to remote workers stay in memory: after a local restart the core asks
the other machine which workers that run owns, and only the answer gives a right. No stored file, pushed row or reply
to a start with a receipt does.

- A request that names a worker waits up to 6 s for that question. If it gets no answer, the request fails with the SSH
  error and was not sent.
- The list without `--machine` never waits. It shows the workers once the link is up and the core has asked in the
  background; a failed question is repeated a few times, with pauses.
- A resumed session is a new run with a new name and does not get the workers of the run before. An ended agent gets
  nothing back. The owner can inspect and close such workers over SSH.
- An edit of a machine's host, user or port ends every right there. A start repeated with the same receipt after it is
  refused with `start_receipt_stale`, since the alias may reach another machine: look for the first worker, or use a new
  receipt. A run remembers its last 1,024 receipts; a start repeated with an older one is not checked this way.
- A command goes only to the address that was checked for it: after an edit in between it is refused and was not sent.
  The late reply to a start from before the edit gives no right.
- An answer also takes rights away: a worker it names as closed, or does not name, is lost to the session.

Already authorized visible sends may finish remotely after a local restart. No restart replays approval answers.

`Session.machine` is absent for local sessions and equals the SSH alias on remote rows. Pending
queue items remain nested in their labelled session. Local snapshots return the last pushed remote
rows immediately; the first owner snapshot starts the channel, so it can have no remote rows. After an
outage cached rows carry a problem card until the channel is up again; use `machine status` for its
state and an explicit remote read before acting. Session-token snapshots filter
remote rows by the local child registry. The window's machine group is outside this ticket.

## Machine access

Each machine has an access level: the highest permission a session this Mac starts there may run with. The levels
use T3 Code's words: `approval-required` (Approval required, the default), `auto-accept-edits` (Auto-accept edits),
`auto` (Auto) and `full-access` (Full access). Settings > Machines sets it per machine (the window sends
`machine_set {alias, access}`); a changed level applies from the next start, and running sessions keep theirs.

The level is a ceiling over that Mac's own setting: the session runs with `min(machine cap, remote agents.permission)`.
This Mac sends each owner start (the window's New session here, the CLI's `--machine <m> session start`) as
`machine_start {access, start}`, and the other Mac's core enforces it:

| Level | Claude there | Codex there |
|---|---|---|
| Approval required | `--permission-mode manual` | `-a on-request -s workspace-write -c approvals_reviewer=user` |
| Auto-accept edits | `--permission-mode acceptEdits` | as Approval required (Codex has no accept-edits mode) |
| Auto | `--permission-mode auto` (`manual` where Claude's settings turn auto off) | `--approve-for-me` |
| Full access | that Mac's stored choice, as a start in its own window | that Mac's stored choice |

A stricter stored choice there stays: `ask` stays Ask under Auto-accept edits or Auto, `accept-edits` stays under
Auto. Below Full access no start gets `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions` or
Codex's bypass flag, and a resumed session does not return to Skip permissions. A capped start whose arguments, or
the approved command's arguments, state a permission is refused, and so is a Home seat start. Shell and ACP agents
get no flags at any level: their own settings decide.

Folder trust questions and new-command approvals stay the owner's at every level. A session's own remote workers
(started with a session token) are not capped by the level, as before; below Full access their permission questions
go to the owner instead of following this Mac's per-project answer setting.

An older core on the other Mac cannot read `machine_start`; the start is refused with "<alias> runs an older Nunchiro
that cannot keep this machine's access level. Update Nunchiro there (Settings > Machines shows the command)." Nothing
falls back to an unwrapped start, so every machine needs this version before this Mac can start sessions there. An
older core reading settings.json fails on a machine stored above Approval required (the default writes no `access`
field); set such a machine back to Approval required before a downgrade.

Worker starts across machines are wrapped in `admit` with the origin's configured worker cap (when set). The
destination core linearizes capacity admission (`active + reserved < min(origin_cap, destination_cap)`) under its
registry lock using an atomic reservation with a 90 s lease and commit-time re-check, and preserves idempotency
receipts across retries and destination restarts via `Session.start_receipt`. An older destination core that cannot
read `admit` fails closed with `unsupported_version:`; remote start refusals use five exact error-code prefixes:
`offline:`, `unsupported_version:`, `project_not_allowed:`, `approval_required:`, and `capacity_full:`.

## Verification

```sh
cargo test -j 4 --workspace
scripts/scenario/remote.sh --fake
```

The fake scenario runs named CLI/socket/PTY integration checks. Each worker test starts an
isolated local and remote core under the worktree `.scratch/`, drives `fake-ssh`, uses only the
synthetic Claude/Codex fixtures, and stops its owned cores and agents. No SSH client is invoked.
No installed Claude or Codex is launched by `--fake`.

The real scenario is deliberately gated:

```sh
NUNCHIRO_REMOTE_APPROVED=1 NUNCHIRO_REMOTE_PROJECT=/remote/project \
  NUNCHIRO_REMOTE_CODEX_HEADROOM=1 scripts/scenario/remote.sh macbook
```

Run only after coordinator approval, installation and trust/headroom review. It uses the
ticket-01 local config guard and trivial Haiku/Codex prompts; it never answers startup trust.
Its local guard cannot prove the remote user's configuration stayed unchanged. Real hardware,
remote config inspection and real-agent compatibility remain coordinator acceptance work.
