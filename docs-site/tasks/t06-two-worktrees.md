---
title: Run two agents at once, each in its own worktree
---

# Run two agents at once, each in its own worktree

1. Select the project (or a session in it).
2. Press ⇧⌘N. Nunchiro makes a new Git worktree and starts your default agent in it.
3. Press ⇧⌘N again for the second one.

Both agents run at the same time, each on its own branch in its own folder. Both show under the project in the tree.

⌘N opens the New worktree dialog instead, where you choose the details first.

Good to know:

- The project must be a Git repository on this Mac.
- With no default agent set, ⇧⌘N opens the dialog.
- If the project has a setup script, it runs first and can stop the start.

[All tasks](../index.md)
