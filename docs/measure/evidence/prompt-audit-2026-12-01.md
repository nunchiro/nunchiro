# Prompt audit 2026-12-01 (scorecard p31 SK5)

Next audit due by 2026-12-15 (SK5 counts an audit for 14 days).

Read in full: plugin/skills/nunchiro/SKILL.md, plugin/skills/orchestration/SKILL.md, plugin/skills/artifacts/SKILL.md;
every reference file they name, which is all of crates/nunchiro/guides/ (nunchiro/: dialogs.md, workers.md,
widgets.md, browser.md; orchestration/: guide.md, brief-template.md, report-template.md, review.md, levels.md); the
seat prompt head that `task staff` writes (crates/nunchiro-core/src/sessions/seats.rs, `with_notes`, "You sit on a
task as"); the lead's and the Home assistants' first text (crates/nunchiro-core/src/team.rs `brief_text` and
`brief_end`, crates/nunchiro-core/src/team/guide.rs `ONE_WRITER`, crates/nunchiro-core/src/team/chief.rs `duties`,
crates/nunchiro-core/src/team/briefed.rs `send_rule`, crates/nunchiro-core/src/team/bots/first.rs `First::rules`);
CONTRIBUTING.md.
AGENTS.md and CLAUDE.md are not in this repository (the public tree has neither), so they were not read.

Machine check: `sh scripts/check-guidance.sh` ("guidance names 163 documented commands; 12 guides and 3 instruction
files checked", exit 0) and `sh scripts/check-cli-docs.sh` ("cli docs cover 142 help commands", exit 0). The lead and
Home prompts live in Rust strings that check-guidance does not read: each `nunchiro` command and flag they name was
looked up in docs/cli.md by hand (outbox stage, task promise|waiting, task loop-close, task loops, schedule
propose|list|change, bot offer, memory read|add|forget and their flags, team open --level, task digest, task goal,
task list --all-places): all there.
Checked against the code: the guide's numbers (16 live task seats, 3 review rounds, 3 Reviewer start tries, stall 5,
20, 5 and 10 minutes, round cap 6 and 12, 50 unread, 8 KB, 10000 messages or 8 MB, 30 minute ask timeout) match
crates/nunchiro-core/src/advance.rs and src/sessions/room.rs; the answer-key rules against
crates/nunchiro-core/src/sessions/send.rs `agent_keys` and src/grants.rs `check_answer`; the Settings place names
against web/src.

Two checks ran with this audit: the trigger test (docs/measure/evidence/skill-eval-2026-12-01-trigger.json) and the
task trial (docs/measure/evidence/skill-eval-2026-12-01-tasks.json). Finding 1 came from the trigger test, finding 9
from the task trial.

## Findings

| # | File:line | Finding | Kind | State |
|---|---|---|---|---|
| 1 | plugin/skills/artifacts/SKILL.md:3 | The 11-30 description loads the skill only "when NUNCHIRO_ARTIFACTS is set": it dropped "in a Nunchiro session" and the sign a model can see (an additional working directory ending in /artifacts/<id>). The trigger test missed 3 of 8 should-load prompts (load-03, load-07, load-08: a Markdown report, a flowchart, a status report) | stale | closed: the session and the folder sign are back (62 words, "Not for" kept); trigger test rerun |
| 2 | plugin/skills/nunchiro/SKILL.md:39 | "Other choices and questions are the user's" contradicts the orchestration guide ("A blocked worker", step 2: pick a verified numbered option), the lead's prompt ("Answer your workers' questions yourself when the project's rules or the user's words settle them") and the core, which takes a verified option from an agent (`grants::check_answer`) | contradictory | closed: a numbered option only when the user's words settle it; a plan approval and a permission allow stay the user's |
| 3 | crates/nunchiro/guides/nunchiro/dialogs.md:17 | "A worker's question is the user's to answer too": the same contradiction as 2 | contradictory | closed: same rule as 2, with the command and the plan-approval exception |
| 4 | crates/nunchiro/guides/orchestration/guide.md:119 | "If it is a question with numbered options, pick one" has no word that a plan approval is a question the core refuses from an agent ("an agent cannot approve a plan; only the owner can") | missing | closed: one sentence added |
| 5 | crates/nunchiro/guides/orchestration/guide.md:72 | "Worker models setting (Settings > Team)": it moved to the Bots view, under Models and limits (web/src/bots/BotsMoved.tsx) | stale | closed |
| 6 | crates/nunchiro/guides/orchestration/guide.md:214 | "Settings > Schedules" is not a Settings page any more (the Schedules view, web/src/schedule/); "asks the user to add one" leaves out that the place's lead may propose one on a card (`nunchiro schedule propose`, docs/cli.md: for a place's lead) | stale | closed |
| 7 | crates/nunchiro/guides/nunchiro/widgets.md:13 | Script widgets run only while settings.json has `script_widgets` on (crates/nunchiro-core/src/widgets/mod.rs `OFF`, off until a security review); the guide says so for web widgets only | missing | closed: one sentence, and never turn it on yourself |
| 8 | crates/nunchiro-core/src/team/chief.rs:14 | The Home chief of staff reads "Every number in a brief ... comes only from `nunchiro task digest` and `nunchiro schedule list`", while the same prompt (team.rs:822) and guide.md:222 take every number from `task digest` and `task list --all-places` | contradictory | closed: the line names all three; team/tests.rs asserts it (red on the old text) |
| 9 | plugin/skills/nunchiro/SKILL.md:13, docs/cli.md:315 | `agent start --kind claude\|codex`: the core also starts a plain shell (`--kind shell`, the same kinds as `session start`). A task-trial run asked for a shell worker, started `--kind claude` from the skill's line, got "Claude is not installed" on the trial core and gave up (task-worker 0.4); the run before it guessed `--kind shell` after the same failure and passed | missing | closed: both lines list `shell`; the task trial rerun passed 1.0 and started `--kind shell` first |
| 10 | plugin/skills/nunchiro/SKILL.md:39 | The fix for 2 let an agent pick a question's numbered option "only when the user's words settle it", while the fix for 3 (dialogs.md:17) says "the user's words or the project's rules": two wordings of one rule (found in review) | contradictory | closed: SKILL.md uses the dialogs.md wording |

Open findings: 0.

## Kept on purpose

- A project lead's prompt says "One writer per task" twice (team/guide.rs `ONE_WRITER` with its four checks, then
  the general line every lead reads). A repeat, not a contradiction; both say the same rule.
- The orchestration skill stays a stub that points at `nunchiro skill get orchestration`: the guide it serves is the
  one the binary ships, so the stub cannot go stale against it.

## Not checked

- Each sentence of guide.md was not traced to code; the numbers, the answer rules and the place names above were.
- The scheduled-run prompts in crates/nunchiro-core/src/schedule/mod.rs (only their number line, which agrees with 8).
