- "Into main: ask me" off now needs a test command: a project with no judge (no Cargo or package.json test, and none
  you set) keeps your merge card, and the card says so and where to set one. Before, such a project's reviewed work
  merged with no test run at all.
- "Into main: ask me" off works for a project whose only remote is a folder on this Mac: reviewed work that passed
  your judge merges locally and is not pushed. Before, the lead was told to open a pull request that no host could
  take.
- The project's own test command (the default judge) is read from the Cargo.toml or package.json committed on the
  default branch. A file that is only in the working folder, or only on a task's branch, no longer counts.
- A project that had a remote on a host keeps your merge card when that remote is later removed or turned into a
  folder: the rule alone no longer merges it locally.
- The judge of a no-card merge runs on exactly the commit the review named, and "Judge passed" is noted only once the
  merge is cleared.
- Changing or clearing the judge takes back a merge that the old judge had cleared and that has not happened yet.
