# Product direction

Owner's decision, 2026-11-26 (owner). This page is where builders read who Nunchiro is for, what it is not, and where it
must lead. Ordered next work is in the roadmap.

## Who it is for

One person's agent company. A solo developer on a Mac runs several coding agents at once (Claude Code and Codex, plus
ACP agents) and directs them like a small company: coding is the main department, and Assistants (mail, calendar,
inbox) are the office. Typical day: three to six agents in parallel, many permission requests and questions, a lead
agent that splits and reviews work.

## Who it is not for

- People who use one agent at a time. A terminal or Claude Desktop serves them better.
- People who want to call models with their own API key. Nunchiro never calls a model; it runs the user's own `claude`
  and `codex` installs and sign-ins.
- Windows and Linux users (maybe later; the core is macOS only today).
- Centrally managed company fleets (maybe later; no SSO, central policy or audit console).

## How it differs

As easy for multi-agent work as the peer apps, but opinionated: it carries the owner's own way of working (one queue
for everything waiting on you, a lead with a team, standing bots, handoff to a new conversation).

| Peer | What it is | Where Nunchiro differs |
|---|---|---|
| Orca | Electron workspace, richest design tools | Lighter (idle memory as footprint: Orca 521 MiB with no session of ours, docs/measure/rubric.md peer table; Nunchiro 344 MiB with 20 shell sessions, docs/measure/results-2026-11-26.json, a floor with no agent session); one approval queue across agent kinds; asks before outward actions for every agent |
| T3 Code | Electron + Node, orchestrator, ACP registry | Native core and real terminals; T3 defaults to full access with no outward gate (packages/contracts/src/providerPolicy.ts:32) |
| herdr | Rust TUI multiplexer | A GUI with chat, files, diff and cards per session, not only panes |
| Claude Desktop | Anthropic's chat app with a Code tab | Used alongside it, not instead: Claude Desktop for conversation and planning, Nunchiro to run and watch many coding agents of several kinds in one window |

## Where it must lead

1. Speed and lightness.
2. Extensibility (agents, skills, hooks, MCP, ACP).
3. Bot quality (standing teammates and Assistants that do their job well).
4. Accuracy of the multi-agent functions (the right card at the right time, nothing missed, nothing sent outward
   without the owner), including the lead and team redesign (ticket 1163).

## Measured so far

From the verified 2026-12-03 scorecard run on commit `14b38b91d` (Mac16,10, 5 repeats, medians;
`docs/measure/results-2026-12-03.json`, rubric v2), compared against the same-machine peer runs
(`docs/measure/evidence/peers-2026-11-26-orca.json` and `peers-2026-11-26-t3code.json`, `docs/measure/rubric.md` peer
table) on matching measures:

- **Restored launch (`launch_restored_s`):** `0.425 s` restoring 20 sessions and a 5,000-event conversation, versus
  `1.05 s` for Orca and `1.39 s` for T3 Code (later launches to a window without restoring that workload, so the peer
  numbers are floors).
- **Cold launch (`launch_cold_s`):** `1.153 s` from fresh install to first snapshot drawn, versus `1.71 s` for Orca and
  `3.50 s` for T3 Code (first launch to a window, earlier than first snapshot drawn, so the peer numbers are also
  floors).
- **Core startup (`core_start_s`):** `0.075 s` to first answer.
- **Growth per session (`p14`):** `2.16 MiB` RAM (`mib_per_session`, 20 shell sessions, `nunchiro hold` processes
  counted), `1.25 KiB` in `sessions.json`, and `0.70 KiB` in `snapshot` per session.
- **Idle footprint (2026-11-26 floor):** Nunchiro `283 MiB` and `0.96 %` CPU with 5 shell sessions (`344 MiB` with 20
  shell sessions, `docs/measure/results-2026-11-26.json`) versus footprint of `521 MiB` for Orca and `620 MiB` for T3
  Code with no session of ours. All idle figures remain floors until measured with 5 real agent sessions.

Not yet measured: idle cost with real agent sessions, the peer tasks timed in the running apps, missed questions per
day and agent wait time, which would show the "nothing missed" claim directly.
