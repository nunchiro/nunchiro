//! A Lead with workers on other Macs, on the side of its own core: the name of its run there, which outlives this core,
//! and the question that gives its right back. Only the other Mac's answer gives a right; nothing stored here does.
use super::{Sessions, Settings};
use super::{memory::seat_read_outside, placement::seat_class, start::lineage_vaulted};
use crate::{
    api::{MachineReq, Reply, Request, Response, Session, SessionReq, SessionState},
    grants::Caller,
    machines::{
        self, ChannelState,
        place::{SeatClass, local_only, local_only_refusal},
    },
    store,
};
use std::{
    collections::BTreeMap,
    panic::AssertUnwindSafe,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

type Registry = Arc<Mutex<Sessions>>;

/// How long a request waits for the question before it: the bound of the question's own ssh.
pub(crate) const ASK_WAIT: Duration = Duration::from_secs(6);
/// The pauses in seconds between failed questions; past the last one the core waits for a new connection.
const PAUSES: [u64; 6] = [1, 2, 4, 8, 16, 30];
// ponytail: past this many starts of one run the oldest receipt is forgotten; keep them all if a run ever gets there.
const STARTS_MAX: usize = 1024;

/// On the registry entry of a run, so a run that replaces it starts without a name.
#[derive(Default)]
pub(super) struct Lead {
    pub(super) name: Option<store::RemoteName>,
    /// The name came from disk: this core knows no right of the run, so every machine is still to be asked.
    restored: bool,
    asked: BTreeMap<String, Question>,
}
/// How one question ended, for everyone who waits for it.
type End = Arc<OnceLock<Result<(), String>>>;
/// What the core knows of one machine's answer to "which workers does this Lead own".
#[derive(Default)]
struct Question {
    /// Counts the questions. Only the answer to the newest one is used.
    number: u64,
    /// Not answered yet.
    open: bool,
    running: bool,
    end: End,
    tries: usize,
    again: Option<Instant>,
    /// The connection (`Channel::since_ms`) the tries were made on.
    since: u64,
}
impl Question {
    fn reopen(&mut self) {
        *self = Self {
            number: self.number + 1,
            open: true,
            ..Self::default()
        };
    }
    fn fail(&mut self) {
        let pause = PAUSES[self.tries.min(PAUSES.len() - 1)];
        self.again = Some(Instant::now() + Duration::from_secs(pause));
        (self.running, self.tries) = (false, self.tries + 1);
    }
}
impl Lead {
    pub(super) fn restored(name: Option<store::RemoteName>) -> Self {
        Self {
            // A name of another form would not be read as a Lead's by the other Mac.
            name: name.filter(|n| {
                machines::caller_lead_id(&machines::forwarded_caller_id(&n.id, "lead")).is_some()
            }),
            restored: true,
            asked: BTreeMap::new(),
        }
    }
    fn question(&mut self, alias: &str) -> &mut Question {
        let open = self.restored;
        (self.asked.entry(alias.into())).or_insert_with(|| Question {
            open,
            ..Question::default()
        })
    }
}

/// The caller id a session is forwarded under. Its random part is saved before the request leaves, and so is where a
/// start with a receipt goes: a repeated one that may reach another Mac would start a second worker there.
pub(super) fn send_as(
    s: &mut Sessions,
    lead: &str,
    alias: &str,
    receipt: Option<&str>,
) -> Result<String, String> {
    let start = receipt.map(|receipt| store::SentStart {
        receipt: receipt.into(),
        machine: alias.into(),
        link: machines::link_key(s, alias),
        peer: machines::meta::learned_peer(&machines::policy::load_v2_or_default(&s.home), alias)
            .map(str::to_string),
    });
    let left = s.left;
    let Some(entry) = s.entries.get_mut(lead) else {
        return Ok(machines::forwarded_caller_id(&store::new_id()?, lead)); // no run here to keep a name for
    };
    let before = entry.remote.name.clone();
    let mut name = match &before {
        Some(name) => name.clone(),
        None => store::RemoteName {
            id: store::new_id()?,
            starts: vec![],
        },
    };
    if let Some(start) = start {
        let first =
            (name.starts.iter()).find(|s| s.receipt == start.receipt && s.machine == start.machine);
        match first {
            Some(first) if !first.same_mac(&start) => {
                return Err(format!(
                    "start_receipt_stale: this receipt was already used for a start on {alias}, and {alias} has another \
                     address since, so it may be another Mac; look for that worker first, or use a new receipt"
                ));
            }
            Some(_) => {}
            None => {
                let over = (name.starts.len() + 1).saturating_sub(STARTS_MAX);
                name.starts.drain(..over);
                name.starts.push(start);
            }
        }
    }
    let id = machines::forwarded_caller_id(&name.id, lead);
    if before.as_ref() != Some(&name) {
        if left {
            return Err("core is stopping".into()); // a save writes nothing any more
        }
        entry.remote.name = Some(name);
        if let Err(e) = s.save() {
            if let Some(entry) = s.entries.get_mut(lead) {
                entry.remote.name = before;
            }
            return Err(format!("nothing was sent to {alias}: {e}"));
        }
    }
    Ok(id)
}

/// The reply to a start with a receipt may name a worker that was closed or replaced since: the machine is asked again.
pub(super) fn ask_again(s: &mut Sessions, lead: &str, alias: &str) {
    if let Some(entry) = s.entries.get_mut(lead) {
        entry.remote.question(alias).reopen();
    }
}
/// The alias may reach another Mac: every right there ends, and each Lead is to ask again.
pub(super) fn machine_changed(s: &mut Sessions, alias: &str) {
    s.remote.children.retain(|(machine, _), _| machine != alias);
    for entry in s.entries.values_mut().filter(|e| e.remote.name.is_some()) {
        entry.remote.question(alias).reopen();
    }
}

/// Before a Lead's request that names a worker on `alias`: waits for the answer if the machine is still to be asked. An
/// error means that the request was not sent.
pub(crate) fn ask_first(
    registry: &Registry,
    token: &str,
    alias: &str,
    request: &Request,
) -> Result<(), String> {
    if !crate::grants::names_worker(request) {
        return Ok(());
    }
    let until = Instant::now() + ASK_WAIT;
    loop {
        let mut s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let caller = s.agent_caller(token)?;
        let question = match s.entries.get_mut(&caller.id) {
            Some(entry) if entry.remote.name.is_some() => entry.remote.question(alias),
            _ => return Ok(()),
        };
        if !question.open {
            return Ok(());
        }
        // One question for everyone who waits, and its own end for each, also when another one runs by then.
        let end = if question.running {
            question.end.clone()
        } else {
            begin(&mut s, registry, &caller, alias)?
        };
        drop(s);
        while end.get().is_none() {
            if Instant::now() >= until {
                let secs = ASK_WAIT.as_secs();
                return Err(format!("machine {alias}: SSH gave no answer in {secs} s"));
            }
            thread::sleep(Duration::from_millis(20));
        }
        if let Some(Err(e)) = end.get() {
            return Err(e.clone());
        }
    }
}
/// The tick's part: a Lead with a worker among the rows a machine pushed gets its right back without a request, as its
/// own list never waits for ssh. A pushed row gives nothing itself.
pub(crate) fn ask_due(registry: &Registry) {
    let Ok(mut s) = registry.lock() else { return };
    let now = Instant::now();
    let mut due = Vec::new();
    for (id, entry) in &s.entries {
        let Some(name) = &entry.remote.name else {
            continue;
        };
        let name = machines::forwarded_caller_id(&name.id, id);
        for (alias, rows) in &s.remote.cache {
            let channel = s.remote.channels.get(alias);
            let since = channel.map_or(0, |c| c.since_ms);
            let waits = match entry.remote.asked.get(alias) {
                None => entry.remote.restored,
                Some(q) => {
                    q.open
                        && !q.running
                        && (q.since != since
                            || q.tries <= PAUSES.len() && q.again.is_none_or(|at| now >= at))
                }
            };
            if waits
                && channel.is_none_or(|c| c.state == ChannelState::Up)
                && rows.iter().any(|r| r.parent.as_ref() == Some(&name))
                && s.agent_running(entry)
            {
                let (id, project) = (id.clone(), entry.meta.project.clone());
                due.push((Caller { id, project }, alias.clone(), since));
            }
        }
    }
    for (caller, alias, since) in due {
        if let Some(entry) = s.entries.get_mut(&caller.id) {
            let q = entry.remote.question(&alias);
            if q.since != since {
                (q.since, q.tries) = (since, 0);
            }
        }
        if begin(&mut s, registry, &caller, &alias).is_err()
            && let Some(entry) = s.entries.get_mut(&caller.id)
        {
            entry.remote.question(&alias).fail();
        }
    }
}

struct Ask {
    lead: Caller,
    alias: String,
    /// The caller id the question went out under.
    name: String,
    number: u64,
    link: String,
    /// The workers it had there before the question left. The answer may be older than the start of any other one.
    had: Vec<String>,
    end: End,
    /// What it is prepared from, off the lock.
    meta: Session,
    settings: Settings,
}
/// Asks the machine on a thread of its own.
fn begin(s: &mut Sessions, registry: &Registry, lead: &Caller, alias: &str) -> Result<End, String> {
    let ask = next(s, lead, alias)?;
    let (number, end) = (ask.number, ask.end.clone());
    let (home, registry) = (s.home.clone(), registry.clone());
    thread::Builder::new()
        .spawn(move || carry(&home, &registry, &ask))
        .map_err(|e| format!("machine {alias}: not asked: {e}"))?;
    if let Some(q) = newest(s, &lead.id, alias) {
        (q.number, q.running, q.end) = (number, true, end.clone());
    }
    Ok(end)
}
fn next(s: &mut Sessions, lead: &Caller, alias: &str) -> Result<Ask, String> {
    Ok(Ask {
        lead: lead.clone(),
        alias: alias.into(),
        name: send_as(s, &lead.id, alias, None)?,
        number: newest(s, &lead.id, alias).map_or(0, |q| q.number) + 1,
        link: machines::link_key(s, alias),
        had: (s.remote.children.iter())
            .filter(|((machine, _), child)| machine == alias && child.parent == lead.id)
            .map(|((_, id), _)| id.clone())
            .collect(),
        end: End::default(),
        meta: (s.entries.get(&lead.id).map(|e| e.meta.clone())).ok_or("unauthorized")?,
        settings: s.settings.clone(),
    })
}
/// Checks and builds the question. The folders it resolves may be on a disk that hangs, so that is done off the lock,
/// and what it was made from is compared under it.
fn ready(home: &Path, registry: &Registry, ask: &Ask) -> Result<(Request, Option<usize>), String> {
    let class = seat_class(&ask.settings, home, &ask.meta);
    if local_only(class) && class != SeatClass::Lead {
        return Err(local_only_refusal(class));
    }
    let request = Request::Machine(MachineReq::Forwarded {
        caller: machines::Caller {
            id: ask.name.clone(),
            project: (ask.settings.remote_project(&ask.alias, &ask.lead.project))
                .ok_or("remote project is not mapped for this caller")?,
            permission_answers: false, // it answers no card
            after_reading: seat_read_outside(home, &ask.settings, &ask.meta),
            access: None,
        },
        request: Box::new(Request::Session(SessionReq::List)),
    });
    let mut s = (registry.lock()).map_err(|_| "session registry unavailable")?;
    unchanged(&s, ask)?;
    if s.left || s.is_remote_session(&ask.lead.id) || lineage_vaulted(&s, &ask.lead.id) {
        return Err("operation not granted".into());
    }
    let master = machines::lead_master(&s, &ask.alias, &request)?;
    s.remote.asking += 1; // from here on its time is bounded, so the core's stop may wait for it
    Ok((request, master))
}
/// The question's own thread: its ssh, off the lock, and then its answer.
fn carry(home: &Path, registry: &Registry, ask: &Ask) {
    let ready = ready(home, registry, ask);
    let open = usize::from(ready.is_ok());
    let sent = ready.and_then(|(request, master)| {
        let master = master.and_then(|slot| machines::control_path(home, slot).ok());
        let send = || machines::send(home, &ask.alias, request, master.as_deref());
        std::panic::catch_unwind(AssertUnwindSafe(send))
            .unwrap_or_else(|_| Err(format!("machine {}: the question broke off", ask.alias)))
    });
    let Ok(mut s) = registry.lock() else { return };
    s.remote.asking -= open;
    let changed = settle(&mut s, ask, sent);
    drop(s);
    if changed {
        crate::pty::wake_windows();
    }
}
fn newest<'a>(s: &'a mut Sessions, lead: &str, alias: &str) -> Option<&'a mut Question> {
    let entry = s.entries.get_mut(lead)?;
    Some(entry.remote.question(alias))
}
/// The run lives on under the name it asked with, and the machine has the address and settings it had.
fn unchanged(s: &Sessions, ask: &Ask) -> Result<(), String> {
    let (lead, alias) = (&ask.lead.id, &ask.alias);
    let same_run = s.entries.get(lead).is_some_and(|e| {
        (e.remote.name.as_ref())
            .is_some_and(|n| machines::forwarded_caller_id(&n.id, lead) == ask.name)
            && s.agent_running(e)
    });
    if !same_run {
        return Err("unauthorized".into());
    }
    let machine = s.settings.machines.get(alias);
    let same = machine.is_some() && machine == ask.settings.machines.get(alias);
    if !same || machines::link_key(s, alias) != ask.link {
        return Err(format!("machine {alias} changed while it was asked"));
    }
    Ok(())
}
/// Ends the question for who waits for it. Whether its answer gave or took a right.
fn settle(s: &mut Sessions, ask: &Ask, sent: Response) -> bool {
    let changed = take_in(s, ask, sent);
    let _ = ask.end.set(changed.clone().map(|_| ()));
    changed.unwrap_or(false)
}
/// Takes the answer in, if it still is the answer to the newest question of the same living run about the same link.
fn take_in(s: &mut Sessions, ask: &Ask, sent: Response) -> Result<bool, String> {
    let (lead, alias) = (&ask.lead, ask.alias.as_str());
    let sent = unchanged(s, ask).and(sent);
    let Some(question) = newest(s, &lead.id, alias).filter(|q| q.number == ask.number) else {
        return sent.map(|_| false); // who waited looks again
    };
    let mut rows = match sent {
        Ok(Reply::Snapshot { sessions, .. }) => machines::clean(alias, sessions),
        sent => {
            question.fail();
            return Err(sent
                .err()
                .unwrap_or(format!("machine {alias}: unexpected answer")));
        }
    };
    (question.running, question.open) = (false, false);
    rows.retain(|r| r.state != SessionState::Closed && r.parent.as_ref() == Some(&ask.name));
    let before = s.remote.children.len();
    s.remote.children.retain(|(machine, id), _| {
        machine != alias || !ask.had.contains(id) || rows.iter().any(|r| &r.id == id)
    });
    let mut changed = s.remote.children.len() != before;
    for row in rows {
        if !s.is_local(&row.id) && machines::holder(s, &row.id).is_none_or(|holder| holder == alias)
        {
            s.remote_child(alias, lead, &row, false);
            changed = true;
        }
    }
    if changed {
        s.changed();
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;
