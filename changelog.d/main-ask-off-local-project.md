- "Into main: ask me" off now needs a test command: a project with no judge (no Cargo or package.json test, and none
  you set) keeps your merge card, and the card says so and where to set one. Before, such a project's reviewed work
  merged with no test run at all.
- "Into main: ask me" off works for a project whose only remote is a folder on this Mac: reviewed work that passed
  your judge merges locally and is not pushed. Before, the lead was told to open a pull request that no host could
  take.
