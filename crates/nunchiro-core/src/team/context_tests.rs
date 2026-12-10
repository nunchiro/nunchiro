//! CT3 (docs/measure/rubric.md) for a team seat: the fixed text of its brief comes on top of what every session loads
//! (`sessions::skill`), and the two together stay under 4 KB. Run with `--nocapture` to see the sizes.
use super::{Teammate, brief_end, brief_text, briefed::send_rule};
use crate::api::AgentKind;
use std::path::Path;

/// The brief with nothing of the user's in it: no name, job, SOUL, memory, teammate or place rule.
fn fixed(lead: bool, home: bool, kind: AgentKind, led: bool, shell_unasked: bool) -> String {
    let mate = |lead: bool| Teammate {
        id: String::new(),
        name: String::new(),
        job: String::new(),
        kind,
        agent: None,
        model: None,
        effort: None,
        level: None,
        level_max: None,
        next_level: None,
        project: (!home).then(|| "/p".into()),
        lead,
    };
    let boss = mate(true);
    let others: &[&Teammate] = if led { &[&boss] } else { &[] };
    let none = Path::new("");
    brief_text(
        &mate(lead),
        none,
        none,
        "",
        "",
        others,
        "",
        &brief_end(None, None, none),
        shell_unasked,
    )
}

#[test]
fn a_seat_always_loads_under_4_kb() {
    let plain = crate::sessions::skill::claude_always_loaded();
    let (claude, codex) = (AgentKind::Claude, AgentKind::Codex);
    let mut over = vec![];
    for (seat, brief) in [
        ("home lead", fixed(true, true, claude, false, false)),
        (
            "home lead, full shell",
            fixed(true, true, claude, false, true),
        ),
        ("home lead, codex", fixed(true, true, codex, false, false)),
        ("project lead", fixed(true, false, claude, false, false)),
        ("led teammate", fixed(false, false, claude, true, false)),
        ("teammate", fixed(false, false, claude, false, false)),
    ] {
        let sum = plain + brief.len();
        eprintln!("{sum:>6} B  {seat}: {plain} plain + {} brief", brief.len());
        if sum >= 4000 {
            over.push(format!("{seat}: {sum} B"));
        }
    }
    assert!(over.is_empty(), "keep each seat under 4000 B: {over:?}");
}

/// What left the brief is in the guide it names (`nunchiro skill get team`), with the words the core itself uses.
#[test]
fn the_guides_hold_what_left_the_brief() {
    let member = include_str!("../../../nunchiro/guides/team/member.md");
    let lead = include_str!("../../../nunchiro/guides/team/lead.md");
    let home = include_str!("../../../nunchiro/guides/team/home.md");
    let designer = include_str!("../../../nunchiro/guides/team/designer.md");
    let designer_soul = include_str!("../../../nunchiro/guides/templates/bot-designer/soul.md");
    for (guide, part) in [
        (
            member,
            "`nunchiro bot offer \"<name>\" --job \"<one sentence>\" --why \"<what you counted>\"`",
        ),
        (member, "nothing is made before they press Create"),
        (
            member,
            "what you add waits for the user's look as a proposal",
        ),
        (lead, "Kept notes may say which level"),
        (
            lead,
            "check all four: the parts are independent, each part has its own tests, the parts touch different files, and no part needs another's result",
        ),
        (
            lead,
            "Read-only scouts, reviewers and verifiers may run in parallel freely.",
        ),
        (home, "`nunchiro task digest`"),
        (
            home,
            "comes only from `nunchiro task digest`, `nunchiro task list --all-places` and `nunchiro schedule list`",
        ),
        (home, "`nunchiro task loops` lists them"),
        (home, "nothing is kept or closed before their yes"),
        (
            home,
            "one simple command at a time with full paths (no loops, pipes or chains)",
        ),
        (home, &crate::folder_grant::tool_rules()),
        (home, send_rule(false)),
        (home, send_rule(true)),
        (designer, "question tool"),
        (designer, "seat = \"none\""),
        (
            designer,
            "{ private = false, web = \"none\", hands = false }",
        ),
        (designer, "nunchiro bot face propose"),
        (designer, "nunchiro bot install"),
        (designer_soul, "designer.md"),
        (designer_soul, "bot.toml and soul.md only"),
    ] {
        assert!(guide.contains(part), "{part} missing in:\n{guide}");
    }
    assert!(
        !designer_soul.contains("skills"),
        "bot-designer soul must stay declarative without skills:\n{designer_soul}"
    );
}
