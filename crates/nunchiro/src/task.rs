//! Ticket 990 slice g: `nunchiro task`, the job ledger from a session or the owner's shell.
use super::task_m2::{new_item_params, text_flag};
use nunchiro_core::api::*;
use std::path::{Path, PathBuf};
mod road;

pub const USAGE: &str = "nunchiro task new \"<outcome>\" [--accept \"<condition>\"]... [--after <id>]... [--parent <id>] [--ref <path|url>] [--request <id>] [--work <kind>] [--goal|--now|--next \"<text>\"]... [--project DIR] (--work: the kind of work; an agent must name it, except under a parent that has one)\n\
nunchiro task work <id> <kind> (the coordinator or the user: changes the kind of work of an open task)\n\
nunchiro task after <id> <id>... | --none (the lead or the user: the tasks of this place it waits for, set as a whole; --none clears them)\n\
nunchiro task list [--all] [--project DIR] | show <id>\n\
nunchiro task road --project DIR [--json] [--] COMMAND (local only. Use -- before the command for literal option names.)\n\
  The project Lead can use show without an ID and move cards you have neither placed nor put in Not now. Only you can make other edits.\n\
  show [ID] (After merging, put the PR number in a task note and close the task by hand. Until then it counts as open.)\n\
  stage add NAME [--kind later|safety] | stage rename NAME NEW | stage goal NAME TEXT | stage move NAME --before OTHER|--end | stage delete NAME\n\
  idea add TITLE [STAGE] | idea edit ID TITLE | idea note ID TEXT | idea delete ID\n\
  link TASK [STAGE] | unlink ID | move ID STAGE --before OTHER|--end | defer ID REASON | resume ID\n\
  needs ID OTHER...|--none (advice only. Use task after for real waits. Additions without a stage go to Later.)\n\
  Results come from live tasks, then task-archive.jsonl. Missing results show as not known. Only live tasks supply waits.\n\
  Nunchiro keeps damaged files aside and uses the previous copy automatically if needed. Earlier placements may return.\n\
nunchiro task list --all-places [--all] (the Home lead only: every place's tasks, read only)\n\
nunchiro task digest [--json] (the Home lead and the user: each project's lead, open tasks and what waits for the user)\n\
nunchiro task goal \"<goal>\" --project DIR (the Home lead only: asks the user on a card to give that project's lead the goal)\n\
nunchiro task loops [--json] (the Home lead and the user: the open loops kept by Nunchiro, promises and waiting-for)\n\
nunchiro task promise|waiting \"<what>\" --who \"<name>\" [--due YYYY-MM-DD] (the Home lead: asks the user on a card to keep it; the user's own shell keeps it at once)\n\
nunchiro task loop-close <id> [\"<why>\"] (the Home lead: asks the user on a card to close it; the user's own shell closes it at once)\n\
nunchiro task attach <id> --path <worktree> | assign <id> <session>\n\
nunchiro task release <id> [--role <name>] [--path <worktree>] [--project DIR] (the coordinator or the user: marks an open task ready for a free builder)\n\
nunchiro task unrelease <id> [--project DIR] (the coordinator or the user: pulls a ready task back)\n\
nunchiro task staff <id> <role> [--request <id>] [--path <worktree>] [--prompt \"<first words>\"] [--level light|standard|deep] [--effort <effort>] [--account <label>] (starts a seat of that role; --account: the lead's own account or the place's)\n\
nunchiro task settle [<id>] --outcome done|failed|blocked [--note \"<one line>\"] [--request <id>] (records an explicit outcome signal on the item)\n\
nunchiro task review <id> [--request <id>] [--kind claude|codex|acp:<name>] [--level light|standard|deep] [--note \"<author claim>\"] (starts an independent core-briefed read-only review seat)\n\
nunchiro task wait <id> --on pr:<n>|item:<id>|until:<time>|other --note \"<1..200 chars>\" [--goal|--now|--next \"<text>\"]... (marks the item waiting on an external event)\n\
nunchiro task note <id> \"<what was chosen, and why>\" (adds a note to the card, at most 10; the user, the Lead and the seats of the task)\n\
nunchiro task resume <id> (clears the open wait on the item)\n\
nunchiro task ask <id> \"<question>\" [--accept \"<option>\"]... (raises an owner decision question on the item)\n\
nunchiro task answer <id> --ask <ask-id> \"<answer>\" (the user's alone: answers the current open ask on the item)\n\
nunchiro task link <id> pr:<owner/repo#n>|file:<path>|url:<url> (attaches a deduplicated link to the item, up to 64)\n\
nunchiro task unlink <id> <n> (removes the nth link from the item)\n\
nunchiro task take <id> (the user's alone: takes workspace custody of the item)\n\
nunchiro task hand <id> --to <seat>|<teammate>|new (the user's alone: hands workspace custody to an agent)\n\
nunchiro task profile interactive --project DIR (the user's alone: clears an old work mode of the project; work modes are gone)\n\
nunchiro task policy list [--project DIR] (the user's alone: each project's refusal time and proof rule in force)\n\
nunchiro task prove <id> (runs the place judge in the sandbox at the current revision and stores a core proof receipt)\n\
nunchiro task pass [\"<note>\"] [--task <id>] | changes \"<what to change>\" [--task <id>]\n\
nunchiro task learn \"<a lesson in one line>\" [--evidence \"<what shows it>\" [--happened \"<the proof: what failed, what was seen>\" --if-kept \"<what then can change>\" --if-not \"<what then can happen>\"]] [--cites <file>] [--task <id>] (--happened, --if-kept and --if-not explain it to the user in plain words: all three or none, at most 160 characters each; say \"can\" where the effect is not sure; the same session can add them later with the same command, until the user has answered)\n\
nunchiro task lessons [--project DIR] (the lessons that wait for the user: who proposed each, on which task)\n\
nunchiro task way auto|always|manual --project DIR (owner only; also accepts team, strict and solo)\n\
nunchiro task ask-merge <id> (checks the review policy for the current commits)\n\
nunchiro task done <id> [--confirm-moved <version>] [--receipt \"<sha> · <command> · <result>\"] | drop <id> [--receipt \"<sha> · <command> · <result>\"]\n\
nunchiro task package <id> quote \"<words, exactly>\" --who \"<who said it>\" --when \"<when>\" [--image <attached image>]... | unquote <n> | background \"<your text>\" | see \"<what the user will see>\" | shown <n> | approve <n> | link <path or URL> --kind mockup|doc|code|url [--approved] | unlink <n> (the lead or the user: the task's work package; a quote is never edited, only removed and added)\n\
nunchiro task seats ask|edits|auto --project DIR (the user's choice for a place: what its seats may do without asking; auto never reaches full access; new places start at auto)\n\
nunchiro task auto on|off --project DIR (the user's choice for a place: the core nudges stalled seats and wakes the lead)\n\
nunchiro task account <label>|own --project DIR (the user's choice for a place: the agent account its seats start on, staffed and auto-started alike; own is the lead's own)\n\
nunchiro task merge-ask on|off --project DIR (the user's choice for a place: a merge card before task work merges into the coordinator's working branch; off by default; the default branch follows main-ask)\n\
nunchiro task default-branch <name>|\"\" --project DIR (the user's alone: the project's default branch, which follows main-ask; until it is named every branch does; an agent is refused)\n\
nunchiro task default-machine <alias>|this-mac|\"\" --project DIR (the user's alone: default target environment for workers in this project; an agent is refused)\n\
nunchiro task main-ask on|off | merge-rule default|every|never | coordinator <session id>|\"\" | judge \"<command>\"|\"\"|default | proof claim|core | review-paths \"<path>, one a line\" | unattended card|act | small-fixes on|off | reviewer-family on|off | heavy auto|one --project DIR (the user's rules for a place; an agent is refused. In Settings > Projects, on the project's page: main-ask and merge-rule are under Worktrees, the others under Lead and rules; coordinator is in a session's menu, and proof is only here)\n\
nunchiro task decide \"<the decision>\" --who \"<the user's words, exactly as the user sent them to you>\" (the coordinator: one line in the project notes' decisions; the core records the source)\n\
nunchiro task roadmap \"1. <milestone> · <status>\n2. ...\" (legacy, only when the Board has no road; use task road)\n\
nunchiro task design-ask \"<one question>\" --accept \"<option>\"... (the coordinator, while the user designs first: one question at a time on a card; the answer comes back and goes to the decisions)\n\
nunchiro task design-approve | just-do-it --project DIR (the user's alone: approve the direction, or drop design first; seats may start again)\n\
nunchiro task direction \"<goal>\" [--accept \"<what done means>\"]... [--due HH:MM] (the coordinator, before an unattended goal run: the user's card, or the run's report under act-then-report; no seat starts before the user's Start)\n\
nunchiro task goal-done (the coordinator: ends the goal run; the core runs the judge first and refuses while it fails)\n\
nunchiro task direction-start <id> --project DIR | direction-drop --project DIR (the user: starts the waiting direction `task list --json` shows, as it is, or drops the direction)\n\
nunchiro note list\n\
nunchiro role list\n\
(add --json for the record as JSON)";

/// The task operations whose first plain word is their text.
const TEXT_OPS: &[&str] = &[
    "new",
    "pass",
    "changes",
    "learn",
    "way",
    "grant",
    "auto",
    "account",
    "merge-ask",
    "goal",
    "promise",
    "waiting",
    "main-ask",
    "merge-rule",
    "default-branch",
    "default-machine",
    "coordinator",
    "judge",
    "proof",
    "review-paths",
    "unattended",
    "small-fixes",
    "reviewer-family",
    "turn-budget",
    "context-handover",
    "run-budget",
    "day-budget",
    "decide",
    "roadmap",
    "design-ask",
    "design-approve",
    "just-do-it",
    "direction",
    "heavy",
];
/// Rules that are gone: accepted and ignored, so an old script still runs.
const REMOVED: [&str; 4] = [
    "run-budget",
    "day-budget",
    "turn-budget",
    "context-handover",
];
pub const BAD_REQUEST: &str =
    "--request is only supported on task new, task settle, task staff, task review and task next";
const UNEXPLAINED: &str = "Stored. The user will see no explanation. Until the user has answered, run the same command again from this session with --happened, --if-kept and --if-not, in plain words for a reader who does not know the code. They need --evidence too. --happened states the concrete proof: what failed, what was seen. The other two say \"can\" where the effect is not sure.";
pub const LEAD: &str = "nunchiro lead explain --role NAME --task ID [--simulate] [--json]\nnunchiro lead propose-style <balanced|save|one-plan|all-plans|quality-boost> --why <reason>";
pub fn dispatch(home: &Path, args: &[String]) -> Result<(), String> {
    if args[0] == "task" && args.get(1).is_some_and(|s| s == "road") {
        return road::run(home, &args[2..]);
    }
    if args[0] == "task" {
        return run(home, &args[1..]);
    }
    if args.get(1).is_some_and(|a| a == "propose-style") {
        let [value, flag, why] = &args[2..] else {
            return Err(LEAD.into());
        };
        if flag != "--why" {
            return Err(LEAD.into());
        }
        let proposal =
            serde_json::from_value(serde_json::json!({"key":"team.style","value":value,"why":why}))
                .map_err(|_| LEAD)?;
        super::ensure_core(home)?;
        let reply = super::call(
            home,
            Request::Approval(ApprovalReq::ConfigPropose { proposal }),
        )?;
        if let Reply::Text { text } = reply {
            println!("{text}");
            return Ok(());
        }
        return Err(LEAD.into());
    }
    if args.get(1).is_none_or(|a| a != "explain") {
        return Err(LEAD.into());
    }
    let mut it = args[2..].iter();
    let (mut role, mut task, mut json) = (None, None, false);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--role" if role.is_none() => role = it.next(),
            "--simulate" => {} // Explain always runs without taking a lease.
            "--task" if task.is_none() => task = it.next(),
            "--json" => json = true,
            _ => return Err(LEAD.into()),
        }
    }
    let mut translated = vec![
        "explain".to_string(),
        task.ok_or(LEAD)?.clone(),
        role.ok_or(LEAD)?.clone(),
    ];
    if json {
        translated.push("--json".into());
    }
    run(home, &translated)
}
pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    if let Some(first) = args.first()
        && super::task_m2::is_m2_op(first)
    {
        let (req, json) = super::task_m2::parse_m2_task(args)?;
        super::ensure_core(home)?;
        let reply = super::call(home, req)?;
        return super::task_m2::print_m2_reply(reply, json);
    }
    // `ask-merge` only files a card for the user. It is not called `merge`: a real Claude lead in auto mode had
    // `nunchiro task merge` refused by its permission classifier as a destructive action. The old word still works.
    let mut operation = match args.first().ok_or(USAGE)?.as_str() {
        "ask-merge" => "merge".to_string(),
        "seats" => "grant".to_string(), // ORCH-2: `task seats ask|edits|auto`; the older word still works
        other => other.to_string(),
    };
    let (mut id, mut text, mut accept, mut project, mut path, mut session) =
        (None, String::new(), vec![], None, None, None);
    let (mut cites, mut evidence, learn) = (None, None, operation == "learn");
    let (mut prompt, mut level, mut effort) = (None, None, None);
    let (mut who, mut due, mut account) = (None, None, None); // tickets 1003, 1120
    let (mut after, mut none, mut explain) = (vec![], false, None::<Box<Explain>>);
    let (mut params, mut receipt) = (nunchiro_core::ledger::ItemParams::default(), None);
    // Ticket 1095: `task package`.
    let (mut when, mut images, mut kind, mut approved) = (None, vec![], None, false);
    let (mut all, mut json, mut places, mut plain) = (false, false, false, vec![]);
    let mut words = args[1..].iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().cloned().ok_or("missing task option value");
        match word.as_str() {
            "--all" => all = true,
            "--all-places" => places = true,
            "--json" => json = true,
            "--accept" => accept.push(value()?),
            "--after" => after.push(value()?),
            "--parent" | "--ref" | "--request" | "--work" | "--goal" | "--now" | "--next" => {
                *text_flag(&mut params, word) = Some(value()?)
            }
            "--confirm-moved" if operation == "done" => {
                let seq = value()?;
                text = format!("confirm-moved:{seq}");
            }
            "--receipt" => receipt = Some(value()?),
            "--none" => none = true,
            "--task" => id = Some(value()?),
            "--cites" => cites = Some(value()?),
            "--evidence" => evidence = Some(value()?),
            "--happened" if learn => explain.get_or_insert_default().happened = value()?,
            "--if-kept" if learn => explain.get_or_insert_default().keep = value()?,
            "--if-not" if learn => explain.get_or_insert_default().leave = value()?,
            "--prompt" => prompt = Some(value()?),
            "--who" => who = Some(value()?),
            "--due" => due = Some(value()?),
            "--account" => account = Some(value()?),
            "--when" => when = Some(value()?),
            "--kind" => kind = Some(value()?),
            "--approved" => approved = true,
            "--image" => images.push(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            "--effort" => effort = Some(value()?), // ticket 1054; the core checks it against the agent's list
            // Ticket 993 rule 9: the level a staffed seat opens at.
            "--level" => {
                level = Some(
                    nunchiro_core::team::Level::parse(&value()?)
                        .ok_or("--level is light, standard or deep")?,
                )
            }
            "--project" => project = Some(PathBuf::from(value()?)),
            // The core runs in another folder: a relative path is the caller's, so it is made absolute here.
            "--path" => path = Some(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            option if option.starts_with("--") => {
                return Err(format!("unknown task option {option}"));
            }
            word => plain.push(word.to_string()),
        }
    }
    let mut plain = plain.into_iter();
    match operation.as_str() {
        op if TEXT_OPS.contains(&op) => text = plain.next().unwrap_or_default(),
        // The user's Start names the draft it read (`task list --json` shows its `at`).
        "direction-start" => id = plain.next().or(id),
        "goal-done" | "direction-drop" => {}
        "show" | "attach" | "done" | "drop" | "merge" => id = plain.next().or(id),
        "assign" => {
            id = plain.next().or(id);
            session = plain.next();
        }
        "staff" | "explain" | "loop-close" => {
            id = plain.next().or(id);
            text = plain.next().unwrap_or_default();
        }
        // Set as a whole: a bare `task after <id>` names nothing, so it clears nothing by a slip.
        "after" => {
            id = plain.next().or(id);
            after.extend(plain.by_ref());
            if after.is_empty() == !none {
                return Err(USAGE.into());
            }
        }
        "list" | "lessons" | "digest" | "loops" => {}
        "package" => {
            id = plain.next().or(id);
            let part = plain.next().unwrap_or_default();
            if !nunchiro_core::ledger::package::PARTS.contains(&part.as_str()) {
                return Err(USAGE.into());
            }
            operation = format!("package-{part}");
            text = plain.next().unwrap_or_default();
        }
        _ => return Err(USAGE.into()),
    }
    let package = operation
        .starts_with("package-")
        .then(|| nunchiro_core::ledger::package::Fill {
            who: who.take(),
            when,
            images,
            kind,
            approved,
        });
    let operation = if places && operation == "list" {
        "list-all".to_string()
    } else {
        operation
    };
    if plain.next().is_some() {
        return Err(format!("too many words; quote the text\n{USAGE}"));
    }
    if REMOVED.contains(&operation.as_str()) {
        eprintln!("{operation} was removed and is ignored.");
        return Ok(());
    }
    let list = matches!(operation.as_str(), "list" | "list-all");
    let goal = operation == "goal";
    let show = operation == "show" || package.is_some();
    let unexplained = learn && explain.is_none() && std::env::var_os("NUNCHIRO_TOKEN").is_some();
    let item = new_item_params(&operation, params, receipt)?;
    super::ensure_core(home)?;
    let reply = super::call(
        home,
        Request::Task {
            operation,
            id,
            text,
            accept,
            project,
            path,
            session,
            cites,
            all,
            level,
            who,
            due,
            effort,
            package,
            why: evidence,
            explain,
            account,
            after,
            item,
        },
    )?;
    // Only to a session: no other caller can add them later. Not on stdout: with `--json` that is the record alone.
    unexplained.then(|| eprintln!("{UNEXPLAINED}"));
    print_task_reply(home, reply, prompt, list, places, show, goal, json)
}

fn print_staff_reply(home: &Path, staff: Reply, prompt: Option<String>) -> Result<(), String> {
    let prompted = prompt.is_some();
    let (task, session, why) =
        nunchiro_core::ledger::seat_up(staff, prompt, &mut |r| super::call(home, r)).map_err(
            |e| {
                // Ticket 1120: a lead that names another account before the user set it for the place.
                if nunchiro_core::api::CoreRefusalCode::parse(&e)
                    == Some(nunchiro_core::api::CoreRefusalCode::OwnAccountOnly)
                {
                    format!("{e}; ask the user to set the place's account with `nunchiro task account <label> --project DIR`")
                } else {
                    e
                }
            },
        )?;
    // Ticket 994: the model and effort the seat's level resolved to, as the agent names them.
    let pair = nunchiro_core::team::pick_words(
        session.kind,
        session.model.as_deref(),
        session.effort.as_deref(),
    );
    // Ticket 1120: and the account, when it is not the default one.
    let on = session
        .account
        .as_deref()
        .map_or(String::new(), |a| format!(" · {a}"));
    println!(
        "started {} ({}) on task {task}, on {pair}{on}",
        session.label, session.id
    );
    // Ticket 1055: the level it opened at is not the asked one (Worker models, its builder's level).
    if let Some(why) = why {
        println!("{why}");
    }
    if let Some(next) = crate::next_hint::next_hint(
        std::env::var_os("NUNCHIRO_TOKEN").is_some(),
        crate::next_hint::caller_kind(home, session.parent.as_deref()),
        &session,
        prompted,
    ) {
        println!("next: {next}");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn print_task_reply(
    home: &Path,
    reply: Reply,
    prompt: Option<String>,
    list: bool,
    places: bool,
    show: bool,
    goal: bool,
    json: bool,
) -> Result<(), String> {
    // Slice i: the core says what to start for the seat; the start, the seat on a task with no worktree and the first
    // prompt are this caller's own requests, so every start check holds.
    if matches!(reply, Reply::Staff { .. }) {
        return print_staff_reply(home, reply, prompt);
    }
    match reply {
        Reply::StaffExplanation { explanation } => {
            if json {
                println!("{explanation}");
            } else {
                println!("{}", explanation["line"].as_str().unwrap_or_default());
                for key in ["pace", "boost", "off_row"] {
                    if let Some(line) = explanation[key].as_str().filter(|s| !s.is_empty()) {
                        println!("{line}");
                    }
                }
                for field in ["ranked", "rejected"] {
                    for row in explanation[field].as_array().into_iter().flatten() {
                        println!("{field} {row}");
                    }
                }
            }
        }
        Reply::Text { text } if !json => println!("{text}"),
        // Ticket 1003: the counts first (the core's, for a brief), then one line per open loop.
        Reply::Loops {
            loops,
            counts,
            today,
        } if !json => {
            println!(
                "Open loops on {today}: {} overdue · {} waiting · {} promised",
                counts.overdue, counts.waiting, counts.promises
            );
            for row in &loops {
                let late = if nunchiro_core::loops::overdue(row, &today) {
                    " · overdue"
                } else {
                    ""
                };
                println!(
                    "{}: {}{late} · from {}",
                    row.id,
                    nunchiro_core::loops::words(row),
                    row.source
                );
            }
        }
        Reply::Digest {
            projects,
            failed_runs,
            outbox,
            loops,
            loop_cards,
        } if !json => print_digest(&projects, &failed_runs, outbox, &loops, loop_cards),
        Reply::Tasks { .. } if goal && !json => {
            println!("Asked the user on a card. The answer comes as a line in your room.");
        }
        Reply::Tasks { tasks, place } if !json => {
            let fleet = if place.is_some() {
                match super::call_local(home, Request::Machine(MachineReq::MachineList)) {
                    Ok(Reply::Machines {
                        machines,
                        local,
                        health,
                        ..
                    }) => Some(FleetSummary {
                        machines,
                        local,
                        health,
                    }),
                    _ => None,
                }
            } else {
                None
            };
            print!(
                "{}",
                format_tasks_reply(&tasks, place.as_ref(), fleet.as_ref(), list, places, show)
            );
        }
        reply => println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}

fn print_digest(
    projects: &[nunchiro_core::ledger::DigestRow],
    failed_runs: &[nunchiro_core::ledger::FailedRun],
    outbox: usize,
    loops: &nunchiro_core::loops::Counts,
    loop_cards: usize,
) {
    if projects.is_empty() {
        println!("No project.");
    }
    let needs =
        projects.iter().map(|p| p.needs).sum::<usize>() + failed_runs.len() + outbox + loop_cards;
    if !projects.is_empty() || !failed_runs.is_empty() || outbox + loop_cards > 0 {
        println!("{needs} need the user");
    }
    if outbox > 0 {
        println!("Outbox: {outbox} waiting");
    }
    if !loops.is_zero() {
        println!(
            "Open loops: {} overdue · {} waiting · {} promised",
            loops.overdue, loops.waiting, loops.promises
        );
    }
    for run in failed_runs {
        println!("Scheduled run failed: {} ({})", run.line, run.reason);
    }
    for p in projects {
        let lead = match (&p.lead, p.lead_state.as_deref()) {
            (Some(_), Some("failed")) => "a lead (failed)",
            (Some(_), _) => "a lead",
            (None, _) => "no leader",
        };
        println!(
            "{}: {lead} · {} open tasks · {} waiting for the user · {} working{}",
            p.project.display(),
            p.open,
            p.needs,
            p.working,
            if p.line.is_empty() {
                String::new()
            } else {
                format!(" · last: {}", p.line)
            }
        );
    }
}

pub(crate) struct FleetSummary {
    pub machines: Vec<nunchiro_core::machines::Status>,
    pub local: Option<nunchiro_core::machines::meta::LocalMachine>,
    pub health: Option<nunchiro_core::machines::health::Snapshot>,
}

fn format_fleet_lines(place: &nunchiro_core::ledger::Place, fleet: &FleetSummary) -> String {
    if !fleet
        .machines
        .iter()
        .any(|m| m.access != nunchiro_core::machines::LinkAccess::ReadOnly)
    {
        return String::new();
    }
    let default_target = place.default_machine.as_deref().unwrap_or("this Mac");
    let mut parts = Vec::new();
    if let Some(local) = &fleet.local {
        let cap = local
            .max_workers
            .or_else(|| fleet.health.as_ref().map(|h| h.capacity.suggested))
            .map_or_else(|| "?".into(), |c| c.to_string());
        let name = fleet
            .health
            .as_ref()
            .map(|h| h.machine.name.as_str())
            .filter(|n| !n.is_empty() && *n != "unknown")
            .unwrap_or(local.label.as_str());
        parts.push(format!(
            "{name} [home] {}/{cap} ready",
            local.active_workers
        ));
    }
    for m in &fleet.machines {
        if m.access == nunchiro_core::machines::LinkAccess::ReadOnly {
            parts.push(format!("{} read only", m.machine));
            continue;
        }
        let entry = match m.status.as_str() {
            "reachable" => {
                let active = m.active_workers.unwrap_or(0);
                let cap = m
                    .max_workers
                    .or_else(|| m.health.as_ref().map(|h| h.capacity.suggested))
                    .map_or_else(|| "?".into(), |c| c.to_string());
                let batt = m
                    .health
                    .as_ref()
                    .and_then(|h| h.health.power.as_ref())
                    .filter(|p| p.source == "battery")
                    .and_then(|p| p.pct)
                    .map(|pct| format!(", on battery {pct}%"))
                    .unwrap_or_default();
                format!("{} {active}/{cap} ready{batt}", m.machine)
            }
            "version_mismatch" => format!("{} update needed", m.machine),
            "unknown" => format!("{} standby", m.machine),
            _ => format!("{} offline", m.machine),
        };
        parts.push(entry);
    }
    format!(
        "Machines (new workers: {default_target}): {}\nStart elsewhere with --machine <name>. Role notes: nunchiro machine list.\n",
        parts.join(" · ")
    )
}

pub(crate) fn format_tasks_reply(
    tasks: &[nunchiro_core::ledger::View],
    place: Option<&nunchiro_core::ledger::Place>,
    fleet: Option<&FleetSummary>,
    list: bool,
    places: bool,
    show: bool,
) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    if let Some(place) = place {
        let seats = match place.seats.as_str() {
            "edits" => "may edit files without asking; commands ask the user",
            "auto" => "run in auto mode (never full access); outward actions ask the user",
            _ => "ask the user before each edit and command",
        };
        // Ticket 1081: whether the core nudges stalled seats and tells the lead what waits.
        let auto = if place.auto { "on" } else { "off" };
        // Ticket 1120: the account the place's seats start on, only when the user set one (the default line stays
        // as it was before 1120).
        let account = place.account.as_deref().map_or(String::new(), |a| {
            format!(" Seats start on the account {a}.")
        });
        let _ = writeln!(
            out,
            "Merge gate here: {}. Seats here {seats}. Watch: {auto}. One writer per task.{account}",
            place.way
        );
        if let Some(fleet) = fleet {
            out.push_str(&format_fleet_lines(place, fleet));
        }
    }
    if tasks.is_empty() && list {
        let _ = writeln!(out, "No open task.");
    }
    let mut at = None;
    for task in tasks {
        // Every place's list (`--all-places`): each place's tasks under its folder.
        if places && at != Some(&task.task.place) {
            at = Some(&task.task.place);
            let _ = writeln!(out, "{}:", task.task.place.display());
        }
        out.push_str(&nunchiro_core::ledger::lines(task, show));
    }
    out
}

#[cfg(test)]
#[path = "task_tests.rs"]
mod tests;
