//! A task as plain lines, for a lead's brief and the CLI.
use super::*;

/// A task in a few plain lines, for a lead's brief and the CLI; `whole` (`task show`) gives a review note all its
/// lines, a list its first.
pub fn lines(v: &View, whole: bool) -> String {
    let t = &v.task;
    let mut out = format!("{} [{}", t.id, v.state);
    if v.stale {
        out += ", changed after the review";
    }
    out += &format!("] {}\n", t.title);
    for a in &t.accept {
        out += &format!("  accept: {a}\n");
    }
    for b in &v.blockers {
        out += &format!("  waits for {} \"{}\" ({})\n", b.id, b.title, b.stage);
    }
    if let Some(s) = &v.stuck {
        out += &format!("  asks: {s}\n");
    }
    if let Some(e) = &v.early {
        out += &format!("  {e}\n");
    }
    match v.waiters {
        0 => {}
        1 => out += "  1 task waits for this\n",
        n => out += &format!("  {n} tasks wait for this\n"),
    }
    for w in &t.worktrees {
        out += &format!("  worktree: {}\n", w.display());
    }
    for s in &t.seats {
        let live = if v.live.contains(&s.session) {
            "running"
        } else {
            "ended"
        };
        // Ticket 1081: a running seat's last activity, as the Team view shows it.
        let ago = match v.seen.get(&s.session) {
            Some(at) if v.live.contains(&s.session) => {
                match crate::queue::now_ms().saturating_sub(*at) / 60_000 {
                    0 => ", active now".to_string(),
                    m => format!(", active {m} min ago"),
                }
            }
            _ => String::new(),
        };
        // Ticket 1120: the account the seat runs on, when it is not the default one.
        let on = v
            .accounts
            .get(&s.session)
            .map_or(String::new(), |a| format!(", on {a}"));
        out += &format!(
            "  seat: {} · {} ({}, {live}{ago}{on})\n",
            s.role, s.name, s.session
        );
    }
    for n in &t.told {
        out += &format!("  the user told {}: \"{}\"\n", n.name, n.text);
    }
    for a in &v.asks {
        out += &format!("  open question: {a}\n");
    }
    for f in v.floor.iter().chain(&v.off_row) {
        out += &format!("  note: {f}\n");
    }
    // Ticket 1081: what the core's auto-advance saw.
    for s in &t.advance.stalled {
        out += &format!("  stalled: {} ({})\n", s.name, s.why);
    }
    match v.waits.as_deref() {
        Some("review") => out += "  waits: its report for a review\n",
        Some("merge") => out += "  waits: the merge\n",
        _ => {}
    }
    if let Some(r) = &t.review {
        append_review_line(&mut out, &t.id, r, whole);
    }
    for l in &t.learned {
        out += &format!("  lesson proposed by {}: {}\n", l.name, l.text);
    }
    if v.state == "merge" {
        out += match t.merge.as_ref().and_then(|m| m.into.as_deref()) {
            Some(_) => "  merged without a card under your rules (test command passed)\n",
            None => "  the user said yes to merging these files\n",
        };
    }
    if let Some(mark) = &t.departure {
        let (id, seq, reason) = (&t.id, t.seq, close::blocker_summary(mark));
        out += &format!("  {reason}. Owner: nunchiro task done {id} --confirm-moved {seq}\n");
    }
    if let Some(warn) = &v.close_warning {
        out += &format!("  confirm: {warn}\n");
    }
    if whole {
        append_card(&mut out, v);
        if let Some(o) = &t.ordered {
            out += &format!("  order set by {}\n", o.by);
        }
        if let Some(p) = &v.package {
            out += &package::lines(p, &t.id);
        }
        append_item_lines(&mut out, t, v.open_work.as_deref().unwrap_or_default());
        for line in v.stop_point.iter().flat_map(|text| text.lines()) {
            out += &format!("    {line}\n");
        }
    }
    out
}

fn append_review_line(out: &mut String, id: &str, r: &Review, whole: bool) {
    let verdict = if r.pass { "pass" } else { "changes asked" };
    let mut parts = r.note.lines();
    let note = match parts.next() {
        None => String::new(),
        Some(first) if whole => {
            let rest: String = parts.map(|l| format!("\n    {l}")).collect();
            format!(": {first}{rest}")
        }
        Some(first) if parts.next().is_some() => {
            format!(": {first} (more: nunchiro task show {id})")
        }
        Some(first) => format!(": {first}"),
    };
    *out += &format!("  review by {}: {verdict}{note}\n", r.name);
}

/// What the card says. An agent reads this too, so each text of a person or an agent stands inside a fence.
fn append_card(out: &mut String, v: &View) {
    if let (Some(who), Some(why)) = (&v.waits_for, &v.why) {
        // The words of a wait are those of a session; every other reason is the core's own.
        let why = match &v.task.wait {
            Some(w) if why.ends_with(&w.note) => format!("<<<{}>>>", review::fence_text(why)),
            _ => review::fence_text(why),
        };
        *out += &format!("  waits for: {who} ({why})\n");
    }
    let lines = &v.task.lines;
    let said = [
        ("goal", &lines.goal),
        ("now", &lines.now),
        ("next", &lines.next),
    ];
    let said = said
        .into_iter()
        .filter_map(|(word, l)| Some((word, l.as_ref()?)));
    let notes = v.task.notes.iter().filter(|n| !n.is_answer());
    let answers = v.task.notes.iter().filter(|n| n.is_answer());
    for (word, l) in said
        .chain(answers.map(|n| ("answer", n)))
        .chain(notes.map(|n| ("note", n)))
    {
        let ago = crate::queue::now_ms().saturating_sub(l.at) / 60_000;
        let (name, text) = (review::fence_text(&l.name), review::fence_text(&l.text));
        let read = (l.outside).map_or(String::new(), |s| format!(", after reading: {}", s.words()));
        let when = if l.is_answer() {
            crate::loops::today(l.at)
        } else {
            format!("{}, {ago} min ago", l.role)
        };
        *out += &format!("  {word} by {name} ({when}{read}): <<<{text}>>>\n");
    }
}

fn append_item_lines(out: &mut String, t: &Task, open_work: &[close::OpenWork]) {
    if let Some(parent) = &t.parent {
        *out += &format!("  parent: {parent}\n");
    }
    if let Some(work) = &t.work {
        let by = if work.by_owner {
            " (named by the user)"
        } else {
            ""
        };
        *out += &format!("  kind of work: {}{by}\n", work.row);
    }
    if t.custody.holder == CustodyHolder::Owner {
        *out += "  custody: owner\n";
    }
    if let Some(sig) = &t.signal {
        let word = match sig.outcome {
            SignalOutcome::Done => "done",
            SignalOutcome::Failed => "failed",
            SignalOutcome::Blocked => "blocked",
        };
        let suffix = if sig.note.is_empty() {
            String::new()
        } else {
            format!(" · <<<{}>>>", review::fence_text(&sig.note))
        };
        *out += &format!("  signal: {word} by {}{suffix}\n", sig.by);
    }
    if let Some(w) = &t.wait {
        *out += &format!("  waiting: <<<{}>>>\n", review::fence_text(&w.note));
    }
    if let Some(a) = &t.ask {
        *out += &format!("  ask ({}): {}\n", a.id, a.text);
    }
    if let Some(r) = &t.receipt {
        let by = match r.by {
            ReceiptBy::Core => "core",
            ReceiptBy::Seat => "seat",
        };
        *out += &format!(
            "  receipt ({by}): {} · {} · {}\n",
            r.sha, r.command, r.result
        );
    }
    if !open_work.is_empty() {
        let list: Vec<String> = open_work.iter().map(close::blocker_summary).collect();
        *out += &format!("  open work: {}\n", list.join("; "));
    }
    for (i, link) in t.links.iter().enumerate() {
        let label = match link {
            Link::Pr { repo, number, .. } => format!("pr:{repo}#{number}"),
            Link::File { path } => format!("file:{}", path.display()),
            Link::Url { url } => url.clone(),
        };
        // NIT-3: a hand-edited or older ledger may hold control or hidden characters; the terminal gets neither.
        let label: String = label
            .chars()
            .map(|c| {
                if c.is_control() || crate::board::rights::hidden(c) {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        *out += &format!("  link {}: {label}\n", i + 1);
    }
}
