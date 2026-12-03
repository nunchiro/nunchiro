#!/bin/sh
# Ticket 1013 (F5): what a fresh worktree of this repository needs before its tests run: its own node_modules (web and
# app, one pnpm workspace), web/dist (which tauri's `generate_context!` reads at compile time), and the repository's
# pre-push hook (personal-data and secret scans). Nunchiro runs it as the worktree setup script (orca.yaml
# `scripts.setup`, approved once); by hand: `scripts/setup-worktree.sh` from the root.
# `--prefer-offline` takes packages from the pnpm store when it has them, so a second worktree needs no network.
set -eu
cd "$(dirname "$0")/.."
if [ -e .git ] && command -v git >/dev/null 2>&1; then
  if [ -z "$(git config --get core.hooksPath 2>/dev/null || true)" ]; then
    git config core.hooksPath .githooks || echo "setup-worktree: could not set core.hooksPath" >&2
  fi
fi
pnpm install --frozen-lockfile --prefer-offline
pnpm --filter nunchiro-web build
