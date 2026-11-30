---
title: Nunchiro
---

# Nunchiro

Nunchiro is a Mac app for working with coding agents. It runs Claude Code and Codex in real terminals under a small
background service and shows each session as a terminal, a chat, its files and its diff, in one window. Every
permission request and question from every agent lands in one queue. Nunchiro uses your own `claude` and `codex`
installs and sign-ins; it does not call a model itself.

Nunchiro is a pre-release. Expect breaking changes between versions.

## Get started

- [Install](install.md): download, first open, updates
- [First run](first-run.md): from the first launch to the first prompt

## How to

1. [Send your first prompt](tasks/t01-first-prompt.md)
2. [Start a session in a project folder](tasks/t02-new-session.md)
3. [Answer a permission request](tasks/t03-permission.md)
4. [Switch the model of a running session](tasks/t04-switch-model.md)
5. [Find a past conversation](tasks/t05-find-conversation.md)
6. [Run two agents at once, each in its own worktree](tasks/t06-two-worktrees.md)
7. [See what the agent changed](tasks/t07-diff.md)
8. [Open a shell beside the agent](tasks/t08-shell.md)
9. [Quit and reopen without losing sessions](tasks/t09-quit-reopen.md)
10. [Add an MCP server or a skill](tasks/t10-integration.md)
11. [Answer a multiple-choice question with the keyboard](tasks/t11-keyboard-answer.md)
12. [Start a fresh conversation when an agent is stuck](tasks/t12-fresh-conversation.md)

Keys on these pages: ⌘ Command, ⌥ Option, ⇧ Shift, ⌃ Control. "The prefix" is ⌃. (Control and period) or
⌃Space, pressed before a letter key, as in tmux.

[Source code](https://github.com/nunchiro/nunchiro) · [Changelog](https://github.com/nunchiro/nunchiro/blob/main/CHANGELOG.md)
