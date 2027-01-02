# Contributing to Nunchiro

Bug fixes and small, focused changes are welcome. Nunchiro is built by one maintainer with a team of coding agents, so
review time is the limit: a small pull request with a clear reason gets in fastest.

## Before you write code

- **Open an issue first** for anything other than a typo or an obvious bug fix. Say what you want to change and why.
  Wait for a reply before you build a new feature; a pull request for a feature with no agreed issue may be closed.
- **Security problems** go through the Security tab ("Report a vulnerability"), never a public issue. See
  [SECURITY.md](SECURITY.md).

## The pull request

- **One change per pull request.** Link its issue (`Fixes #123`).
- **Tests:** a bug fix comes with a test that failed before the fix. A new feature comes with tests of what it does.
- **Run the checks** that the [README's CI section](README.md#ci) lists for the parts you touched. Changes in `app/`
  also need `scripts/check-app.sh`. From inside a Nunchiro session, run each check as `sh scripts/test.sh <command>`
  (for example `sh scripts/test.sh cargo nextest run --workspace`): a session's own `NUNCHIRO_` variables point at the
  real home, and the runner clears them and runs the check outside the session's process tree.
- **Tests a change can break:** before you open or update a pull request, run `sh scripts/pre-pr.sh` (add `--web` when changing `web/src`) or `sh scripts/changed-tests.sh` (base
  `origin/main`; `--print` shows the choice without running). It lists what changed, which Rust tests, window specs and
  scenario tests it chose and why, runs them, and says what share of the Rust set it ran; the merge queue runs the rest.
  It runs the whole Rust set itself, and says so, when the change touches what every test depends on (Cargo files, the
  toolchain, the nextest config, `scripts/test.sh`, a `build.rs`, `lib.rs` or `main.rs`, the shared test helpers) or a
  module most test files name (`api`, `server`). Its blind spots: a test that reaches a changed module only through
  another module, items a macro makes, and core behaviour a CLI test sees over the socket (only `src/api` changes
  choose the CLI tests). Tests that read whole source folders are always chosen, from a table in
  `scripts/changed-tests.py`; a new one goes there. When your change sits in a blind spot, run the whole set:
  `sh scripts/test.sh cargo nextest run --config-file scripts/nextest.toml`. A change of a permission or a start mode runs
  the `modes` profile of that file first (the command stands there).
- **Write for users** in the pull request text: what changes for someone using Nunchiro. When users can see the
  change, add its line as a new file `changelog.d/<short-slug>.md` (see [changelog.d/README.md](changelog.d/README.md));
  do not edit CHANGELOG.md, which changes only at a version bump.
- **Strings:** existing translations stay intact; new interface text is English-first and falls back to English until the other languages are filled in before a release.
- **Waits in tests:** a Rust test that waits for something uses `wait_until` or `wait_for` from
  `crates/nunchiro-core/tests/fixtures/home.rs`, which names what it waited for and what it last saw. Hand-written
  `Instant::now() + ...` deadlines in tests may only become fewer (`scripts/test-deadlines.py`).
- **Flaky tests:** fix the cause, never a longer time limit, a retry or a looser threshold. A pull request that repairs
  a flaky test includes the failure counts from `scripts/load-flake.sh` for that test binary before and after the fix
  (same runs, burners and threads).
- **Keep files within their size limits** (`scripts/file-size-ratchet.sh`) and do not raise a ratchet baseline to make
  a check pass. `pnpm install` (via `package.json` `prepare`) and `scripts/setup-worktree.sh` set
  `core.hooksPath .githooks` only when `core.hooksPath` is unset in git config (preserving any global or per-worktree
  hooks manager; if you use one, chain `.githooks/pre-push` or set `core.hooksPath` locally). Setting `core.hooksPath`
  replaces default `.git/hooks/*` for this clone; in a linked worktree, plain `git config` writes the shared
  `.git/config`, and because `.githooks` is a relative path, each worktree runs its own checkout's hooks. You can also
  run `git config core.hooksPath .githooks` manually. Before each push, `.githooks/pre-push` scans the commits being
  pushed for personal data (a personal path such as `/Users/<name>`, a personal email address) and, when gitleaks is
  installed, for secrets; a hit or a failed gitleaks run blocks the push, because a pushed commit is public at once.
  Set `git config nunchiro.prePushRatchets true` to also run the advisory CI ratchets on push (otherwise `scripts/pre-pr.sh`
  and CI's `lint` job run them). `scripts/check-personal-data.sh` explains its rules; `git push --no-verify` skips the
  hook and CI scans the same.

## What happens next

- CI runs on GitHub-hosted runners. A pull request from a fork waits until a maintainer approves its first run.
- A pull request merges only when the `gate` check is green. A change to `.github/` or the ratchet scripts also waits
  for a maintainer's review (the `ci-guard` check).
- Pull requests that touch approvals, sessions, the queue, authentication, the sandbox, outward actions (mail,
  calendar, posting) or updates get a closer review and are never merged automatically.
- A pull request that has had merge conflicts for 14 days with no reply may be closed; you can reopen it.

## Licence

By contributing you agree that your contribution is licensed under the [MIT licence](LICENSE) of this repository.
