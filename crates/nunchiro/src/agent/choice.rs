//! `agent start` on an item, when the caller names no agent: the core chooses and reserves, as for `task staff`.
use super::*;
use nunchiro_core::{ledger::OwnSeat, team::Level};
use std::collections::BTreeMap;

/// Options that the reservation of the core cannot carry.
const NOT_CARRIED: [&str; 8] = [
    "--env",
    "--skill",
    "--mcp",
    "--no-mcp",
    "--hat",
    "--account",
    "--resume",
    "--",
];

pub(super) fn refused(option: &str) -> String {
    format!(
        "{option} does not go with an agent that Nunchiro chooses. Name the agent with --kind and --model, or leave {option} out. Nothing was started."
    )
}

fn has_item(m2: &StartM2) -> bool {
    m2.item.is_some() || m2.parent.is_some() || !m2.after.is_empty()
}

/// Whether the core chooses the agent. An error: it would, but the caller asks for something that the choice cannot
/// carry. Asked before an item is made.
pub(super) fn core_chooses(
    table_on: bool,
    m2: &StartM2,
    machine: Option<&str>,
) -> Result<bool, String> {
    let at = m2.tail.iter().position(|word| word == "--");
    let options = &m2.tail[..at.unwrap_or(m2.tail.len())];
    let named = |word: &String| ["--kind", "--agent", "--model"].contains(&word.as_str());
    if !table_on || !has_item(m2) || options.iter().any(named) {
        return Ok(false);
    }
    let here = |m: &str| ["local", "this", "this-mac"].contains(&m.to_ascii_lowercase().as_str());
    if machine.is_some_and(|m| !here(m)) {
        return Err(refused("--machine"));
    }
    if !m2.needs.is_empty() {
        return Err(refused("--needs"));
    }
    if !m2.skills.is_empty() {
        return Err(refused("--skills"));
    }
    match m2
        .tail
        .iter()
        .find(|word| NOT_CARRIED.contains(&word.as_str()))
    {
        Some(word) => Err(refused(word)),
        None => Ok(true),
    }
}

/// The role of the seat when no `--preset` names one.
fn role(m2: &StartM2) -> String {
    let own = if m2.read_only { "Scout" } else { "Builder" };
    m2.preset.clone().unwrap_or_else(|| own.into())
}

fn start_of(req: Request) -> Option<(StartSession, bool)> {
    match req {
        Request::Session(SessionReq::Start { session, .. }) => Some((session, false)),
        Request::Session(SessionReq::StartAnyway { start }) => Some((start_of(*start)?.0, true)),
        _ => None,
    }
}

/// Asks the core for the seat and starts exactly what it reserved. A repeated `receipt` gets the session that runs.
pub(super) fn start(
    home: &Path,
    item: &str,
    m2: &mut StartM2,
    asked: Request,
    receipt: &str,
) -> Result<(Reply, Option<Level>), String> {
    let (own, anyway) = start_of(asked).ok_or("no start")?;
    let role = role(m2);
    m2.preset = Some(role.clone());
    let mut staff = work_request("staff", Some(item.into()), role, Some(own.project.clone()));
    if let Request::Task { effort, item, .. } = &mut staff {
        effort.clone_from(&own.effort);
        *item = Some(Box::new(nunchiro_core::ledger::ItemParams {
            request_id: Some(receipt.into()),
            seat: Some(OwnSeat {
                name: own.label,
                worktree: own.worktree,
            }),
            ..Default::default()
        }));
    }
    let staffed = super::super::call_local(home, staff)?;
    let Reply::Staff {
        folder,
        session,
        level,
        receipt: Some(reserved),
        ..
    } = staffed
    else {
        return Ok((staffed, None));
    };
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.into());
    if !real(&own.project).starts_with(real(&session.project)) {
        return Err(format!(
            "task {item} belongs to {}: start it with this --project. Nothing was started.",
            session.project.display()
        ));
    }
    let start = Request::Session(SessionReq::Start {
        session,
        folder,
        env: BTreeMap::new(),
        receipt: Some(reserved),
    });
    let start = match anyway {
        true => Request::Session(SessionReq::StartAnyway {
            start: Box::new(start),
        }),
        false => start,
    };
    Ok((super::super::call_local(home, start)?, level))
}

/// What the core would choose, beside an agent that the caller named. No advice never stops a start.
pub(super) fn advice(home: &Path, table_on: bool, item: &str, m2: &StartM2) -> Option<String> {
    let shell = m2.tail.windows(2).any(|w| w == ["--kind", "shell"]);
    if !table_on || shell {
        return None;
    }
    let ask = work_request("explain", Some(item.into()), role(m2), None);
    match super::super::call_local(home, ask) {
        Ok(Reply::StaffExplanation { explanation }) => explanation["line"].as_str().map(Into::into),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_chooses_only_for_an_item_without_a_named_agent() {
        let asked = |on, words: &[&str], machine| {
            core_chooses(on, &parse_start_m2(words).unwrap(), machine)
        };
        for (words, chooses) in [
            (&["--item", "t1"][..], true),
            (&["--item", "t1", "--worktree", "--effort", "high"], true),
            (
                &["--parent", "t1", "--read-only", "--preset", "Scout"],
                true,
            ),
            (&["--after", "t1", "--keep-open", "--anyway"], true),
            (&["--worktree"], false),
            (&["--item", "t1", "--kind", "shell"], false),
            (&["--item", "t1", "--kind", "claude", "--env", "A=1"], false),
            (&["--item", "t1", "--agent", "acp:x"], false),
            (&["--item", "t1", "--model", "opus"], false),
        ] {
            assert_eq!(asked(true, words, None), Ok(chooses), "{words:?}");
            assert_eq!(asked(false, words, None), Ok(false), "off: {words:?}");
        }
        for (option, value) in [
            ("--env", "A=1"),
            ("--skill", "docs"),
            ("--skills", "docs"),
            ("--mcp", "x"),
            ("--hat", "b"),
            ("--account", "work"),
            ("--needs", "os:macos"),
            ("--", "x"),
        ] {
            let words = ["--item", "t1", option, value];
            let why = asked(true, &words, None).unwrap_err();
            assert!(why.contains(option) && why.contains("--kind"), "{why}");
            assert_eq!(asked(false, &words, None), Ok(false), "off: {option}");
        }
        let item = ["--item", "t1"];
        assert_eq!(asked(true, &item, Some("local")), Ok(true));
        assert!(asked(true, &item, Some("studio")).is_err());
        assert!(asked(true, &item, Some("auto")).is_err());
        assert_eq!(asked(false, &item, Some("studio")), Ok(false));
    }
}
