//! `agent start` on an item, when the caller names no agent: the core chooses and reserves, as for `task staff`.
use super::*;
use nunchiro_core::{ledger::OwnSeat, team::Level};
use std::collections::BTreeMap;

/// Options that the reservation of the core cannot carry.
const NOT_CARRIED: [&str; 7] = [
    "--env", "--skill", "--mcp", "--no-mcp", "--hat", "--resume", "--",
];

pub(super) fn refused(option: &str) -> String {
    format!(
        "{option} does not go with an agent that Nunchiro chooses. Name the agent with --kind and --model, or leave {option} out. Nothing was started."
    )
}

fn has_item(m2: &StartM2) -> bool {
    m2.item.is_some() || m2.parent.is_some() || !m2.after.is_empty()
}

/// The words before `--`.
fn options(m2: &StartM2) -> &[String] {
    let at = m2.tail.iter().position(|word| word == "--");
    &m2.tail[..at.unwrap_or(m2.tail.len())]
}

/// Whether the core chooses the agent. An error: it would, but the caller asks for something that the choice cannot
/// carry. Asked before an item is made.
pub(super) fn core_chooses(
    table_on: bool,
    m2: &StartM2,
    machine: Option<&str>,
) -> Result<bool, String> {
    let named = |word: &String| ["--kind", "--agent", "--model"].contains(&word.as_str());
    if !table_on || !has_item(m2) || options(m2).iter().any(named) {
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
pub(super) fn role(m2: &StartM2) -> String {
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

/// What the caller typed for the seat. The core checks it before it reserves a place.
fn seat_request(item: &str, m2: &StartM2, own: &StartSession, receipt: &str) -> Request {
    let project = own.project.clone();
    let mut staff = work_request("staff", Some(item.into()), role(m2), Some(project));
    if let Request::Task {
        effort,
        account,
        item,
        ..
    } = &mut staff
    {
        effort.clone_from(&own.effort);
        account.clone_from(&own.account);
        *item = Some(Box::new(nunchiro_core::ledger::ItemParams {
            request_id: Some(receipt.into()),
            seat: Some(OwnSeat {
                name: own.label.clone(),
                worktree: own.worktree,
                read_only: m2.read_only,
                project: Some(own.project.clone()),
            }),
            ..Default::default()
        }));
    }
    staff
}

/// Asks the core for the seat and starts exactly what it reserved. A repeated `receipt` gets the session that runs.
pub(super) fn start(
    home: &Path,
    item: &str,
    m2: &StartM2,
    asked: Request,
    receipt: &str,
) -> Result<(Reply, Option<Level>), String> {
    let (own, anyway) = start_of(asked).ok_or("no start")?;
    let staffed = super::super::call_local(home, seat_request(item, m2, &own, receipt))?;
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

/// The agent of a model that the caller named alone. Without it, the start is an empty shell, which takes no model.
pub(super) fn named_agent(table_on: bool, m2: &StartM2) -> Option<[String; 2]> {
    let at = |word: &str| options(m2).iter().position(|w| w == word);
    if !table_on || !has_item(m2) || m2.preset.is_some() || at("--kind").or(at("--agent")).is_some()
    {
        return None;
    }
    let agent = nunchiro_core::ledger::agent_of_model(options(m2).get(at("--model")? + 1)?)?;
    Some(["--kind".into(), agent.into()])
}

#[cfg(test)]
#[path = "choice_tests.rs"]
mod tests;
