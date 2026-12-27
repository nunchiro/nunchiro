use crate::api::{AgentKind, Briefing, Reply, Response, Session};
use crate::ledger::{Ledger, Task, blockers, round};
use nunchiro_vocab::RouteLine;
use nunchiro_wire::board::{Dependency, Fact, FactBy, LineageHop};
use std::path::Path;

fn verified<T>(value: T) -> Fact<T> {
    Fact {
        value,
        by: FactBy::Core,
    }
}

pub(super) fn route(task: &Task, sessions: &[Session]) -> RouteLine {
    let why = task
        .seats
        .last()
        .and_then(|seat| {
            seat.route.as_ref().or_else(|| {
                sessions
                    .iter()
                    .find(|s| s.id == seat.session)?
                    .route
                    .as_ref()
            })
        })
        .map_or("", |r| r.why.as_str());
    RouteLine::new(why)
}

fn lineage(task: &Task, all: &[Task], sessions: &[Session]) -> Vec<LineageHop> {
    let items = all
        .iter()
        .filter(|i| i.place == task.place && task.parent.as_ref() == Some(&i.id))
        .chain(
            all.iter()
                .filter(|i| i.place == task.place && i.parent.as_ref() == Some(&task.id)),
        );
    let mut hops: Vec<_> = items
        .map(|i| LineageHop {
            item: i.id.clone(),
            session: None,
            parent: i.parent.clone(),
            label: i.title.clone(),
        })
        .collect();
    for seat in &task.seats {
        let live = sessions.iter().find(|s| s.id == seat.session);
        hops.push(LineageHop {
            item: task.id.clone(),
            session: Some(seat.session.clone()),
            parent: seat.follows.clone().or_else(|| live?.parent.clone()),
            label: seat.name.clone(),
        });
    }
    for s in sessions.iter().filter(|s| {
        s.parent
            .as_ref()
            .is_some_and(|p| task.seats.iter().any(|seat| &seat.session == p))
            && !task.seats.iter().any(|seat| seat.session == s.id)
    }) {
        hops.push(LineageHop {
            item: task.id.clone(),
            session: Some(s.id.clone()),
            parent: s.parent.clone(),
            label: s.label.clone(),
        });
    }
    hops
}

pub(super) fn serve(
    home: &Path,
    sessions: &[Session],
    id: &str,
    pin: Option<(Option<AgentKind>, Option<AgentKind>)>,
) -> Response {
    let ledger = Ledger::open(home);
    let all = ledger.list()?;
    let task = all
        .iter()
        .find(|t| t.id == id)
        .ok_or("board item not found")?;
    let place = if let Some((kind, expected)) = pin {
        let updated = ledger.set_rule(&task.place, |p| {
            if p.pins.get("reviewer").copied() != expected {
                return Err("card changed".into());
            }
            match kind {
                Some(k @ (AgentKind::Claude | AgentKind::Codex)) => {
                    p.pins.insert("reviewer".into(), k);
                }
                None => {
                    p.pins.remove("reviewer");
                }
                _ => return Err("operation not granted".into()),
            }
            Ok(())
        })?;
        crate::events::tasks(&task.place);
        updated
    } else {
        ledger.try_place(&task.place)?
    };
    let blocked = blockers(task, &all)
        .into_iter()
        .map(|b| Fact {
            by: all
                .iter()
                .find(|t| t.id == b.id)
                .map_or(FactBy::Seat, title_source),
            value: Dependency {
                id: b.id,
                title: b.title,
                stage: b.stage,
            },
        })
        .collect();
    let source = |by: &str| {
        if by == "user" {
            FactBy::Owner
        } else if task.lead.as_deref() == Some(by) {
            FactBy::Lead
        } else {
            FactBy::Seat
        }
    };
    Ok(Reply::BoardBrief {
        briefing: Box::new(Briefing {
            title: Fact {
                value: task.title.clone(),
                by: title_source(task),
            },
            route_line: verified(route(task, sessions)),
            review_stale: verified(round::stale(task)),
            review_pending: verified(round::pending(task)),
            lineage: lineage(task, &all, sessions),
            blocked,
            waiting: task.wait.as_ref().map(|w| Fact {
                value: w.note.clone(),
                by: source(&w.by),
            }),
            outcome: crate::ledger::current_signal(task).map(|s| Fact {
                value: s.note.clone(),
                by: source(&s.by),
            }),
            review_pin: place.pins.get("reviewer").copied(),
        }),
    })
}

fn title_source(task: &crate::ledger::Task) -> FactBy {
    if task.auto {
        FactBy::Seat
    } else if task.lead.is_some() {
        FactBy::Lead
    } else {
        FactBy::Owner
    }
}
