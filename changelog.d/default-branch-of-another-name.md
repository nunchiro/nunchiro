- A default branch that is not named main or master, in a project with no origin, now follows "Into main: ask me":
  the core remembers the branch the project was on when you first set a rule for it. Before, reviewed work merged
  into such a branch with no card and no test, as if it were a lead's working branch. When nothing names the default
  branch, the branch that is checked out counts as it, so your card stays.
- A goal run no longer takes work that your rules let into a working branch for reviewed work on main: a merge
  cleared with no card counts only on the branch it was cleared for. Your own yes on a merge card counts everywhere,
  as before.
