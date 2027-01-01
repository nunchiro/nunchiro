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
- **Level 1:** the current Lead, bots and worktrees (with the sessions in them). The Lead is the first row of its project,
  under every filter and grouping. An icon starts under its project's name, and a thin guide line stands beside the rows.
- **Bots:** every bot has a row at all times, also at rest. A session that a bot started is its child (the count pill and
  Lineage). Any other session of the Home folder has a row under the first bot until it is closed. The bars of the Bots
  head and of its machine count it, also when it is finished.
- An ordinary session of the main folder has no row: it is a tab, which shows its agent's mark and its state. The head
  bars count it, so one that works, waits or failed is one click from the head, folded or open. Messages that wait
  for a gap in it stand in its chat only.
- **Level 2 (off by default):** the View menu (`⊞`) item **Show running subagents in sidebar** lists a Lead's
  running children one step in, under that Lead. Level 2 is one step in for any depth; there is never a third level.
- A child is a session that another session started (its `parent`), a seat a Lead staffed, or a provider subagent
  read from the parent's transcript. A child never becomes a Level 1 row and is never drawn apart from its Lead.
- Transcript subagents are read only while Level 2 is on (or while the Inspector's Lineage is open), so a large
  fleet does not cause one read per session every few seconds.

## Row grammar

Each project shows one current **Lead** per machine. If two machines have a Lead in the same block, both rows
show their machine names. The bot portrait or provider logo sits under the project name with the usual state line.
The logo identifies the provider without a second label. A resumable bot that still leads keeps its badge and workers.
The chat header uses the same outlined Lead badge. Its name and the tab title follow the tree's model or chosen name.
In a narrow chat the details shorten first. The level bars and a plus for New conversation leave room for the bell and menu.
The SSH banner keeps Details on one line, the hand-off summary wraps, and the Board toolbar wraps above the four watch columns.
Next come the Lead badge, the chosen name or current model, and the combined worker count. With no known model
the default name shows the provider. A narrow window shortens the name first. The time gives way to **N needs you**
for questions and permissions from the current Lead, former Leads and their workers, even after the last worker ends.

Pressing the count opens **Lineage**. The current Lead's workers come first, then former Leads with workers, newest
first. A linked window uses session start time when it has no assignment history. Each former Lead with workers has
a **From [name] · N** group with **Open chat**. Workers keep reporting to the Lead that started them. The group
disappears when the last worker ends, and the conversation stays available in its tab and History.

Sidebar rows share these parts:

- a shared icon column as wide as the current row height minus 2 px, up to 28 px. A borderless portrait fills the
  column. Provider marks and other glyphs keep their size and sit in the centre. Rows without an icon reserve the
  same space so names align. **One state line** (14 x 2.5 px) sits below the icon or overlaps its lower edge when
  space is tight. It stays inside the row. Orange means needs you, blue working,
  red failed, green just finished, none at rest. A Lead's and a bot's line read their children too: needs you, then
  failed, come first;
- a light wash of the same colour over the row for needs you and failed only; a selected row keeps its tint and takes an
  edge;
- the name, and for a parent or a bot a `· N` pill (its running children; orange or red when one of them waits
  or failed; it opens Lineage);
- a tabular right column `[time] [14 px mark]`: `12m` and the needs-you mark, `2` asks in place of the time, the
  elapsed `H:MM` of working rows, the run length and a check for finished rows.

The tooltip and the accessible label say the state in words, that a child waits or failed, the level and the model, the machine and (the
tooltip only) the prompt-cache countdown. The head-bar popovers and Lineage keep a left bar in the state colour in place of
the line.

A waiting row has no line under it: the command and **Allow** / **Deny** are on the decision card above the composer
and in Decisions.

Nothing in a row animates. A finished row stays 10 minutes with a green line, then counts in the head's green bar; a
session that had no row counts there at once. A finished session whose agent can start again reads "resumable" in its
tip, its tab, its header and its slot.

Messages of other senders that wait for a gap stand in the session's chat: one line above the input box says how many and
why, and opens the list. The row says the number in its tooltip and label. An **orange envelope** with the number stands
left of the time only when the agent does nothing, waits for nobody, and a message that is not "Later" and not attached
has waited more than 10 minutes; a press opens that chat. A message on another Mac counts from the moment this window first
saw it, because that Mac's clock can be wrong. A session with no input box (a running terminal) has no line: its row's menu
has **Messages waiting (N)** while messages wait, and that item and the envelope open the same list at the row. The command
opens it at the row or the tab (`web/tests/waiting-envelope.spec.ts`, `web/tests/waiting-model.spec.ts`).

## Head icons

The head of a project, the Bots and a group shows up to four state icons, the marks of the rows, in this order: **blue**
working, **orange** needs you, **red** failed, **green** done today (merged or removed worktrees count as done). One
session is the bare icon; two or more add the number. The icons count every seat: hidden children and the sessions with
no row included.

- One item: a click jumps to it.
- Two or more, or green: a click opens a popover of Level 1 rows; the green one ends with **Clean N merged** and a
  link to History.
- The icons look the same on an open and on a folded head. In a narrow sidebar "main" gives way first,
  then the name of the project or group: it ends with "…", also when the hover tools need its room, and its tooltip has
  the whole name. No icon leaves the row, and no hover tool lies over an icon (`web/tests/tree-head-icons.spec.ts`).
- With three or four icons in a narrow sidebar, only New session and New worktree show under the pointer. Open in editor,
  Set icon and the locations are in the head's right-click menu at every width (`web/tests/tree-head-menu.spec.ts`).

## More than one machine

Everything below appears only when two or more machines are linked. With one Mac the sidebar has no machine words.

**All machines** shows the union of projects on linked machines in the same order with the same names, including projects without sessions and the last known projects of offline machines.

For a shared project a chosen name wins over a folder name. Ties use the first name in code unit order.
A pin on any machine puts the project first within its section. Ungrouped projects precede groups. The earliest
group position wins, then group name, then position in the group. Within each section use the saved group
position or earliest added position, then project name. Projects without a saved position come last.
The head shows a disconnected machine only when the whole project is offline. A disconnected session still
shows its own machine. The filter, grouping and folds stay local to the window.

- **Filter** (`All machines (N)` or one machine): hides rows on other machines and says how many projects it hid and
  how many of those need you. The filter never changes the bar counts.
- **Group by:** Project (default) or Machine (one band per machine, each with its state dot, a `Home`, `Read only` or `Offline`
  tag and its own four bars). Machines with no session share one line.
- **Machine names** appear in each row's tooltip and label. A pill identifies an offline machine, two rows with the
  same name on different machines, or two current Leads in the same project block. An offline project's head shows
  its machine once when all rows run there. Those rows are dimmed and show no state of their own.
- **Lead pin:** a Lead on another machine whose children run on the filtered machine stays visible, marked as a pin.

The window stores Level 2, Group by, the filter and folds for groups from linked machines in local storage.
