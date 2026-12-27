# Sidebar tree: two levels and one row grammar

The sidebar lists projects, then what each is made of: its Lead and bots, its worktrees and its notes. An ordinary
session of the main folder lives in the tab strip; child agents live in the Inspector's **Lineage** section. This note is the short public reference for the code in `web/src/Sidebar.tsx` and `web/src/tree/`.

## Levels

- **Level 0:** the project head.
  A linked git worktree is never a head: a session that runs in one is a worktree row of its repository, wherever the
  folder is, also while the repository's folder is away (a first start in that time has a head of its own until the
  repository is found again). Two clones are two heads. This is only where a session is drawn:
  its rules are read at its own folder. The head's own menu acts on the repository's folder, also when only worktree
  sessions are left; New session, New worktree and Tidy are off while that folder is not there.
- **Level 1:** Leads, bots and worktrees (with the sessions in them). A Lead is always the first row of its project,
  under every filter and grouping. A name starts under its project's name.
- An ordinary session of the main folder has no row: it is a tab, which shows its agent's mark and its state. The head
  bars count it, so one that works, waits or failed is one click from the head, folded or open. A message that waits for a
  gap in it shows its sender's face on the tab.
- **Level 2 (off by default):** the View menu (`⊞`) item **Show running subagents in sidebar** lists a Lead's
  running children one step in, under that Lead. Level 2 is one step in for any depth; there is never a third level.
- A child is a session that another session started (its `parent`), a seat a Lead staffed, or a provider subagent
  read from the parent's transcript. A child never becomes a Level 1 row and is never drawn apart from its Lead.
- Transcript subagents are read only while Level 2 is on (or while the Inspector's Lineage is open), so a large
  fleet does not cause one read per session every few seconds.

## Row grammar

Every row (Level 1, Level 2, the head-bar popovers and Lineage) has the same parts:

- a left bar in the state colour (wider for needs you and failed), or for a Lead its face with a state ring;
- a provider mark, the name, and for a Lead a `· N` pill (its running children; orange or red when one of them waits
  or failed; it opens Lineage);
- a tabular right column `[time] [14 px mark]`: `12m` and the needs-you mark, `2` asks in place of the time, the
  elapsed `H:MM` of working rows, the run length and a check for finished rows.

A waiting row has no line under it: the command and **Allow** / **Deny** are on the decision card above the composer
and in Decisions.

Nothing in a row animates. A finished row stays 10 minutes with a green bar, then counts in the head's green bar; a
session that had no row counts there at once. A finished session whose agent can start again reads "resumable" in its
tip, its tab, its header and its slot.

## Head bars

A project head (and a folded group head) shows up to four bars, in this order: **blue** working, **orange** needs
you, **red** failed, **green** done today (merged or removed worktrees count as done). A bar for one session is a bare
bar; two or more add the number, and the green number says "done" (a narrow sidebar leaves the word out). The bars count
every seat: hidden children and the sessions with no row included.

- One item: a click jumps to it.
- Two or more, or green: a click opens a popover of Level 1 rows; the green one ends with **Clean N merged** and a
  link to History.
- An open project dims its bars so the rows lead; a folded one shows them in full.

## More than one machine

Everything below appears only when two or more machines are linked. With one Mac the sidebar has no machine words.

- **Filter** (`All machines (N)` or one machine): hides rows on other machines and says how many projects it hid and
  how many of those need you. The filter never changes the bar counts.
- **Group by:** Project (default) or Machine (one band per machine, each with its state dot, a `Home`, `Read only` or `Offline`
  tag and its own four bars). Machines with no session share one line.
- **Machine pill:** on a row whose machine differs from the context machine (This Mac, the filtered machine, or the
  band's machine). A Lead never takes a pill.
- **Lead pin:** a Lead on another machine whose children run on the filtered machine stays visible, marked as a pin.

The view choice (Level 2, Group by, filter) is stored in the window's local storage.
