---
title: First run
---

# First run

The first time Nunchiro opens, its setup page opens by itself.

1. **An agent and Git.** Nunchiro looks for Claude Code and Codex. If neither is found, the page says "Install a
   coding agent first" with an install link for each; install one and come back, the page checks again. If Git is
   missing it says "Install Git first".
2. **Quick setup.** Once an agent is found and you have no project yet, Quick setup asks for two things:
   - **Folder**: filled in with the folder you last used with Claude or Codex ("last used with ..."). Press
     "Choose folder…" to pick another. With no agent history, the line reads "No project yet: this runs in
     Assistants."
   - **First prompt**: what the agent should do. Type it and press Enter (or the Start button). The session starts in
     that folder and gets the prompt.

   "Add a project without starting" adds the folder and starts nothing.
3. The agent may ask whether it trusts the folder before it reads your prompt. That question shows in the window like
   any other; answer it there.

The rest of the setup page (notifications, importing existing conversations, your assistant) can be done later from
Settings (⌘,).

## The window

- **Left**: the tree of projects, their worktrees and sessions. Hover a project for its + button.
- **Centre**: the session in front, as a chat with a composer at the bottom, or as its terminal.
- **Right**: the side pane of the session in front (⌘J), where its shell opens.
- **Bottom**: the status bar, with your account, usage and any update.
- ⌘K opens the command palette: every command, with its key.
