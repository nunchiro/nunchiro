# Nunchiro

> **Status: pre-release, in active development.** Expect breaking changes between versions, in the app, the
> `nunchiro` command and the files it keeps. There is no support yet: issues are read, but nothing is promised.

Nunchiro is a Mac app for working with coding agents. It runs Claude Code and Codex in real terminals under a small
background service, and shows each session as a terminal, a chat, its files and its diff, in one window. Images, HTML
and Markdown that an agent writes open as cards in the chat. Every permission request and question from every agent
lands in one queue, so nothing waiting on you gets buried. Nunchiro uses your own `claude` and `codex` installs and
sign-ins. The agent CLIs make model calls. A short test turn for new agent versions is off by default and uses your
plan if enabled. See [Privacy](PRIVACY.md) and the [security model](docs/security-architecture.md).

Nunchiro enforces safety boundaries through its central permission queue, fail-closed outward guards, pre-write secret
checks, and macOS Seatbelt isolation for approved script widgets, board integration sources, and Home Codex and ACP
seats (which run under a fail-closed Seatbelt daily lock; read-only agent Seatbelt confinement is opt-in via
`orch.seatbelt`). General coding-agent sessions still run on your Mac using your local CLI installs and sign-ins rather
than full OS-level container sandboxing.

If you enable everyday-life bots or Mac app control, Nunchiro stages a separate background helper (`Nunchiro Hands.app`)
that holds its own optional macOS permissions (Calendar, Reminders, Automation for Notes, Accessibility, and Screen
Recording). None of these permissions are requested unless you use those features.

<!-- Screenshot: the main window with a few sessions in the tree, one chat open and one request in the queue.
     Add it as docs/screenshot.png (taken on a clean test home) and put the image line here. -->

## How it is built today

Download `Nunchiro.dmg` from the [Releases page](https://github.com/nunchiro/nunchiro/releases) (Apple silicon only),
open it and drag Nunchiro to Applications. Release builds are signed with a Developer ID and notarized by Apple. An
installed release build checks the Releases page for a newer version and updates itself (see
[docs/first-run.md](docs/first-run.md#update)).

You can also build and run it from source, signed on your own Mac (`scripts/local-signing.sh`: self-signed, or ad hoc
when that identity is missing). A build from source does not update from the Releases page.

## Requirements

- macOS 15 (Sequoia) or later on Apple silicon. Intel Macs and older macOS versions are not supported.
- Claude Code (`claude`) and/or Codex (`codex`), installed and signed in by you.
- To build: Xcode Command Line Tools, rustup (it installs the toolchain pinned in `rust-toolchain.toml`), Node and
  pnpm 10.
- Optional: `gh` signed in, for pull request badges; `~/.ssh/config` entries, for agents on other Macs.

## Install from source

```sh
git clone https://github.com/nunchiro/nunchiro.git && cd nunchiro
pnpm install --frozen-lockfile
pnpm --filter nunchiro-web build
(cd app && pnpm exec tauri build --bundles app --config '{"bundle":{"active":true}}')
cargo install --locked --path crates/nunchiro --root "$HOME/.local"
mkdir -p ~/Applications && rm -rf ~/Applications/Nunchiro.app
cp -R target/release/bundle/macos/Nunchiro.app ~/Applications/
cp ~/.local/bin/nunchiro ~/Applications/Nunchiro.app/Contents/MacOS/nunchiro
scripts/local-signing.sh sign ~/Applications/Nunchiro.app
open ~/Applications/Nunchiro.app
```

Run `scripts/local-signing.sh create` once before the first install: without that identity, `sign` falls back to ad hoc
signing, and macOS may not keep folder permissions across installs.

[docs/first-run.md](docs/first-run.md) explains each step, the macOS folder permissions Nunchiro may ask for, and how
to quit and update. The `nunchiro` command is described in [docs/cli.md](docs/cli.md).
To add panels, commands, settings or checks of your own, write a plugin: [docs/plugins.md](docs/plugins.md).

A new worktree of this repository needs its own packages and `web/dist` before `cargo test` builds the app:
`scripts/setup-worktree.sh` does both. `orca.yaml` names it as the worktree setup script, so Nunchiro offers to run it
(once you approve its text) when it creates a worktree of this project.
How to run the checks, also from inside a Nunchiro session: [CONTRIBUTING.md](CONTRIBUTING.md#the-pull-request).

## CI

[.github/workflows/ci.yml](.github/workflows/ci.yml) runs on GitHub-hosted runners for every pull request, in the
merge queue and on every push to `main`. A pull request is the only way into `main`, and it lands through the merge
queue. Two checks are required: the `gate` job, which passes only when every other job passed, and `ci-guard`
([ci-guard.yml](.github/workflows/ci-guard.yml)), which holds a pull request that changes `.github/` or the ratchet
scripts until a maintainer has reviewed it.

The free plan runs only 5 macOS jobs at once, so a pull request runs the Linux jobs (`lint`, `changes`), plus `web`
when it changes `web/`, `scripts/` or `tests/scenario/`. The other macOS jobs run in the merge queue, on the tree that
will land, so nothing merges untested. The `ready-ci` label asks for a pull request's whole macOS run before it is
queued, to see a failure early. A pull request that changes only safe docs skips the Rust and web jobs.

- `lint` (Linux): `cargo fmt --check`, `sh -n` of the scenario scripts, `pnpm typecheck` in `web/`.
- `rust-linux` (Linux): the platform-independent crates' tests, and clippy of the whole workspace for macOS with
  warnings as errors.
- `rust-build` (macOS): doctests and one nextest archive of every Rust test.
- `rust-test` (macOS, two runners): the archive, split with `cargo nextest run --partition count:k/2`.
- `app` (macOS): `scripts/check-app.sh` (the Tauri app's fmt, clippy, tests and licence notices).
- `web` (macOS): `scripts/check-cli-docs.sh`, `scripts/scenario-tests.sh`, and the Playwright core set
  (`web/tests/core-set.txt`) on Chromium through `.github/scripts/web-core.sh`.

The Rust crates use macOS system calls and do not build on Linux, so they are built and tested on macOS. A push to `main`
only refreshes the build caches that pull requests read.

## Reporting a problem

Open an issue in this repository with what you did, what you expected and what happened, plus your macOS version and
the output of `nunchiro --version`. `nunchiro diagnose` writes a bundle of logs with secrets removed; read it before
you attach it. Please report a security problem privately through the repository's Security tab ("Report a
vulnerability"), not in a public issue; see [SECURITY.md](SECURITY.md).

## Privacy

Nunchiro has no telemetry. [PRIVACY.md](PRIVACY.md) lists every host it connects to and when.

## Contributing

Bug fixes and small, focused changes are welcome. Open an issue first; see [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

MIT, see [LICENSE](LICENSE). Code adapted from other MIT projects keeps its notice: [NOTICES](NOTICES),
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the dependency licences in [licenses/](licenses/).
The licence covers the code. It does not cover the Nunchiro name or mark; a fork must use its own name and mark.
