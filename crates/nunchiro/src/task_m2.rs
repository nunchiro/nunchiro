//! M2 §3.7 CLI parsing and request construction for new Work Item subcommands and flags.
use nunchiro_core::api::{AgentKind, Request};
use nunchiro_core::ledger::{ItemParams, parse_link, parse_outcome, parse_ref_link, parse_wait_on};
use std::path::PathBuf;

/// Returns true if `op` is one of the new M2 §3.7 task operations parsed here.
pub fn is_m2_op(op: &str) -> bool {
    matches!(
        op,
        "settle"
            | "wait"
            | "resume"
            | "ask"
            | "answer"
            | "link"
            | "unlink"
            | "take"
            | "hand"
            | "profile"
            | "policy"
            | "review"
            | "prove"
            | "work"
            | "note"
            | "release"
            | "unrelease"
    )
}

#[derive(Default)]
struct M2Parsed {
    id: Option<String>,
    text: String,
    accept: Vec<String>,
    project: Option<PathBuf>,
    path: Option<PathBuf>,
    level: Option<nunchiro_core::team::Level>,
    effort: Option<String>,
    json: bool,
    params: ItemParams,
    plain: Vec<String>,
}

fn parse_m2_flags(op: &str, args: &[String]) -> Result<M2Parsed, String> {
    let mut out = M2Parsed::default();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut val = || words.next().cloned().ok_or("missing task option value");
        match word.as_str() {
            "--json" => out.json = true,
            "--project" => out.project = Some(PathBuf::from(val()?)),
            "--path" if op == "release" => {
                out.path = Some(std::path::absolute(val()?).map_err(|e| e.to_string())?)
            }
            "--role" if op == "release" => out.text = val()?,
            "--task" => out.id = Some(val()?),
            "--accept" => out.accept.push(val()?),
            "--outcome" => out.params.outcome = Some(parse_outcome(&val()?)?),
            "--note" => out.text = val()?,
            "--on" => {
                let raw = val()?;
                let now = nunchiro_core::queue::now_ms();
                out.params.wait_on = Some(parse_wait_on(&raw, now)?);
            }
            "--ask" => out.params.ask_id = Some(val()?),
            "--to" => out.params.to = Some(val()?),
            "--kind" => parse_review_kind(&val()?, &mut out.params)?,
            "--effort" => out.effort = Some(val()?),
            "--level" => {
                out.level = Some(
                    nunchiro_core::team::Level::parse(&val()?)
                        .ok_or("--level is light, standard or deep")?,
                );
            }
            "--request" => out.params.request_id = Some(val()?),
            "--goal" | "--now" | "--next" => *text_flag(&mut out.params, word) = Some(val()?),
            option if option.starts_with("--") => {
                return Err(format!("unknown task option {option}"));
            }
            w => out.plain.push(w.to_string()),
        }
    }
    Ok(out)
}

/// Parses one M2 §3.7 task subcommand into `(Request, json_flag)`.
pub fn parse_m2_task(args: &[String]) -> Result<(Request, bool), String> {
    let op = args.first().map(String::as_str).unwrap_or("");
    let mut p = parse_m2_flags(op, &args[1..])?;
    if !matches!(op, "settle" | "review") && p.params.request_id.is_some() {
        return Err(super::task::BAD_REQUEST.into());
    }
    let mut plain = std::mem::take(&mut p.plain).into_iter();
    match op {
        "settle" => {
            if let Some(first) = plain.next() {
                p.id = Some(first);
            }
            if p.params.outcome.is_none() {
                return Err("settle requires --outcome done|failed|blocked".into());
            }
        }
        "wait" => {
            p.id = plain.next().or(p.id);
            if p.params.wait_on.is_none() {
                return Err("wait requires --on pr:<n>|item:<id>|until:<time>|other".into());
            }
        }
        "resume" | "take" | "review" | "prove" => p.id = plain.next().or(p.id),
        "ask" | "work" | "note" => {
            p.id = plain.next().or(p.id);
            p.text = plain.next().unwrap_or(p.text);
        }
        "answer" => {
            p.id = plain.next().or(p.id);
            p.text = plain.next().unwrap_or(p.text);
            if p.params.ask_id.is_none() {
                return Err("answer requires --ask <ask-id>".into());
            }
        }
        "link" => {
            p.id = plain.next().or(p.id);
            let spec = plain
                .next()
                .ok_or("link requires pr:<owner/repo#n>|file:<path>|url:<url>")?;
            p.params.link = Some(parse_link(&spec)?);
        }
        "unlink" => {
            p.id = plain.next().or(p.id);
            let raw = plain
                .next()
                .ok_or("unlink requires a 1-based link number")?;
            let idx: usize = raw
                .parse()
                .ok()
                .filter(|&n| n >= 1)
                .ok_or("unlink requires a 1-based link number")?;
            p.params.link_index = Some(idx);
        }
        "hand" => {
            p.id = plain.next().or(p.id);
            if p.params.to.is_none() {
                return Err("hand requires --to <seat>|<teammate>|new".into());
            }
        }
        "release" | "unrelease" => parse_ready(op, &mut p, &mut plain)?,
        "profile" | "policy" => p.text = place_word(op, plain.next())?,
        _ => return Err("unknown task operation".into()),
    }
    if plain.next().is_some() {
        return Err(format!(
            "too many words; quote the text\n{}",
            super::task::USAGE
        ));
    }
    Ok((
        Request::Task {
            operation: op.to_string(),
            id: p.id,
            text: p.text,
            accept: p.accept,
            project: p.project,
            path: p.path,
            session: None,
            cites: None,
            all: false,
            level: p.level,
            who: None,
            due: None,
            effort: p.effort,
            package: None,
            why: None,
            explain: None,
            account: None,
            after: vec![],
            item: Some(Box::new(p.params)),
        },
        p.json,
    ))
}

fn parse_ready(
    op: &str,
    p: &mut M2Parsed,
    plain: &mut impl Iterator<Item = String>,
) -> Result<(), String> {
    p.id = Some(
        plain
            .next()
            .or_else(|| p.id.take())
            .ok_or_else(|| format!("{op} requires a task id"))?,
    );
    if op == "unrelease" && (p.path.is_some() || !p.text.is_empty()) {
        return Err("unrelease takes only <id> [--project DIR] [--json]".into());
    }
    Ok(())
}

/// The one word of `task profile interactive` and `task policy list`.
fn place_word(op: &str, word: Option<String>) -> Result<String, String> {
    if op == "profile" {
        return word.ok_or_else(|| {
            "profile takes interactive: nunchiro task profile interactive --project DIR".into()
        });
    }
    word.filter(|w| w == "list")
        .ok_or_else(|| "policy takes list: nunchiro task policy list [--project DIR]".into())
}

fn parse_review_kind(raw: &str, params: &mut ItemParams) -> Result<(), String> {
    let raw = raw.trim();
    if let Some(name) = raw.strip_prefix("acp:") {
        if name.trim().is_empty() {
            return Err("--kind acp:<name> requires an agent name".into());
        }
        params.kind = Some(AgentKind::Acp);
        params.acp_agent = Some(name.trim().to_string());
        return Ok(());
    }
    params.kind = Some(match raw {
        "claude" => AgentKind::Claude,
        "codex" => AgentKind::Codex,
        _ => return Err("--kind must be claude, codex, or acp:<name>".into()),
    });
    Ok(())
}

/// Parses `--receipt "<sha> · <command> · <result>"` for `task done|drop` (§3.7).
pub fn parse_receipt_flag(text: &str) -> Result<nunchiro_core::board::Receipt, String> {
    let parts: Vec<&str> = text.split(" · ").map(str::trim).collect();
    match parts.as_slice() {
        [sha, command, result]
            if !sha.is_empty() && !command.is_empty() && !result.is_empty() =>
        {
            let r = nunchiro_core::board::Receipt {
                sha: (*sha).into(),
                command: (*command).into(),
                result: (*result).into(),
            };
            nunchiro_core::board::rights::check_receipt(&r)?;
            Ok(r)
        }
        _ => Err(
            "--receipt expects \"<sha> · <command> · <result>\" (three non-empty parts separated by \" · \")"
                .into(),
        ),
    }
}

/// Where the value of a flag goes that the core takes as it is.
pub fn text_flag<'a>(params: &'a mut ItemParams, flag: &str) -> &'a mut Option<String> {
    match flag {
        "--parent" => &mut params.parent,
        "--ref" => &mut params.reference,
        "--request" => &mut params.request_id,
        "--work" => &mut params.work,
        "--goal" => &mut params.goal,
        "--now" => &mut params.now,
        _ => &mut params.next,
    }
}

/// Validates `--ref` early on `task new` and gives the `ItemParams` when any additive flag
/// (`text_flag`, `--receipt`) was passed.
pub fn new_item_params(
    operation: &str,
    mut params: ItemParams,
    receipt: Option<String>,
) -> Result<Option<Box<ItemParams>>, String> {
    if operation == "new" {
        params.work.get_or_insert_default();
    } else if params.work.is_some() {
        return Err(
            "--work goes with task new; `nunchiro task work <id> <kind>` changes a task".into(),
        );
    }
    if !matches!(operation, "new" | "staff") && params.request_id.is_some() {
        return Err(super::task::BAD_REQUEST.into());
    }
    if !matches!(operation, "done" | "drop") && receipt.is_some() {
        return Err("--receipt is only supported on task done and task drop".into());
    }
    if let Some(r) = params.reference.as_deref() {
        let _ = parse_ref_link(r)?;
    }
    params.receipt = receipt.as_deref().map(parse_receipt_flag).transpose()?;
    let given = params != ItemParams::default();
    Ok(given.then(|| Box::new(params)))
}

/// Prints a `Reply` for an M2 task op (handles `Started` for `task review`, `Tasks`, `Text`, or `--json`).
pub fn print_m2_reply(reply: nunchiro_core::api::Reply, json: bool) -> Result<(), String> {
    use nunchiro_core::api::Reply;
    if json {
        println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    match reply {
        Reply::Started { session, .. } => {
            println!("started {} ({})", session.label, session.id);
        }
        Reply::Text { text } => println!("{text}"),
        Reply::Tasks { tasks, place } => {
            print!(
                "{}",
                super::task::format_tasks_reply(&tasks, place.as_ref(), None, false, false, true)
            );
        }
        other => {
            println!(
                "{}",
                serde_json::to_string(&other).map_err(|e| e.to_string())?
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "task_review_tests.rs"]
mod review_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use nunchiro_core::ledger::{Link, SignalOutcome, WaitOn};

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| (*x).into()).collect()
    }

    #[test]
    fn parses_m2_task_subcommands() {
        let (req, json) = parse_m2_task(&args(&[
            "settle",
            "t3",
            "--outcome",
            "done",
            "--note",
            "ok",
            "--json",
        ]))
        .unwrap();
        assert!(json);
        let Request::Task {
            operation,
            id,
            text,
            item: Some(p),
            ..
        } = req
        else {
            panic!("expected task");
        };
        assert_eq!(
            (operation.as_str(), id.as_deref(), text.as_str()),
            ("settle", Some("t3"), "ok")
        );
        assert_eq!(p.outcome, Some(SignalOutcome::Done));

        let (req, _) = parse_m2_task(&args(&[
            "review",
            "t3",
            "--kind",
            "acp:gemini",
            "--level",
            "deep",
        ]))
        .unwrap();
        let Request::Task {
            level,
            item: Some(p),
            ..
        } = req
        else {
            panic!("expected task");
        };
        assert_eq!(p.kind, Some(AgentKind::Acp));
        assert_eq!(p.acp_agent.as_deref(), Some("gemini"));
        assert_eq!(level, Some(nunchiro_core::team::Level::Deep));

        let (req, _) =
            parse_m2_task(&args(&["wait", "t3", "--on", "pr:12", "--note", "CI"])).unwrap();
        let Request::Task { item: Some(p), .. } = req else {
            panic!("expected task");
        };
        assert_eq!(p.wait_on, Some(WaitOn::Pr(12)));

        let (req, _) = parse_m2_task(&args(&["link", "t3", "file:README.md"])).unwrap();
        let Request::Task { item: Some(p), .. } = req else {
            panic!("expected task");
        };
        assert_eq!(
            p.link,
            Some(Link::File {
                path: "README.md".into()
            })
        );

        assert!(parse_m2_task(&args(&["answer", "t3", "yes"])).is_err());
        assert!(parse_m2_task(&args(&["hand", "t3"])).is_err());
        assert!(parse_m2_task(&args(&["unlink", "t3", "0"])).is_err());
        assert!(
            parse_m2_task(&args(&[
                "wait",
                "t3",
                "--on",
                "other",
                "--note",
                "ci",
                "--request",
                "r1",
            ]))
            .is_err()
        );
        let (req, _) = parse_m2_task(&args(&[
            "settle",
            "t3",
            "--outcome",
            "done",
            "--request",
            "r1",
        ]))
        .unwrap();
        let Request::Task { item: Some(p), .. } = req else {
            panic!("expected task");
        };
        assert_eq!(p.request_id.as_deref(), Some("r1"));
    }
}
