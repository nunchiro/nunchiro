- The work modes `classic` and `unattended` are gone. Nunchiro no longer starts a review, forwards findings, closes a seat, replaces a writer or changes the account by itself; the Lead does this work. `[[policy]]` rows in `.nunchiro/playbook.toml` say nothing any more.

- A project that had `unattended` keeps two limits until you clear them: an agent's close needs the core's proof, and requests that nobody answers are refused after 10 minutes. `nunchiro task profile interactive --project DIR` clears the old mode and says what ends. `nunchiro task policy list` shows the limits in force and where they come from.

- When an older version stopped a writer and did not replace it, the task shows a card that says so. Nunchiro starts nobody in its place.
