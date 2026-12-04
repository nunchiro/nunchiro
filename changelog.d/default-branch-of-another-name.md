- You now name a project's default branch with `nunchiro task default-branch <name> --project DIR`. Until you do,
  every branch there follows "Into main: ask me", so reviewed work no longer merges into any branch as if it were a
  lead's working branch: before, a default branch not named main or master got such work with no card and no test.
  Nothing an agent can write in the repository (`origin/HEAD`, git config, a tag, a branch switch) changes the branch
  you named.
- A goal run no longer takes work that your rules let into a working branch for reviewed work on main: a merge
  cleared with no card counts only on the branch it was cleared for. Your own yes on a merge card counts everywhere,
  as before.
