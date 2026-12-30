//! The local project plan. Keep each quoted word intact across the task request.
use nunchiro_core::api::{Reply, Request};
use nunchiro_core::loops::today;
use serde_json::Value;
use std::fmt::Write;
use std::path::Path;

pub(super) fn parse(args: &[String]) -> Result<(Request, bool), String> {
    let (mut project, mut json, mut accept) = (None, false, vec![]);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--project" if project.is_none() => {
                let dir = words
                    .next()
                    .filter(|dir| !dir.is_empty() && !dir.starts_with("--"))
                    .ok_or("missing project directory")?;
                project = Some(std::path::absolute(dir).map_err(|e| e.to_string())?);
            }
            "--json" if !json => json = true,
            "--project" | "--json" => return Err(format!("repeated option {word}")),
            "--" => accept.extend(words.by_ref().cloned()),
            _ => accept.push(word.clone()),
        }
    }
    if project.is_none() || (accept.len() < 2 && accept != ["show"]) {
        return Err(super::USAGE.into());
    }
    let request = Request::Task {
        operation: "road".into(),
        project,
        accept,
        id: None,
        text: String::new(),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    };
    Ok((request, json))
}

pub(super) fn run(home: &Path, args: &[String]) -> Result<(), String> {
    if std::env::var_os("NUNCHIRO_MACHINE").is_some() {
        return Err("task road is local only. Run it on the project machine.".into());
    }
    let (request, json) = parse(args)?;
    crate::ensure_core(home)?;
    let Reply::Text { text } = crate::call_local(home, request)? else {
        return Err("unexpected road reply".into());
    };
    let view = serde_json::from_str(&text).map_err(|e| format!("invalid road reply: {e}"))?;
    if json {
        println!("{text}");
    } else {
        print!("{}", render(&view));
    }
    Ok(())
}

fn card(out: &mut String, row: &Value) {
    if let Some(id) = row["id"].as_str() {
        let by = row["by"].as_str().unwrap_or("unplaced");
        let _ = writeln!(out, "  {id}  {by}");
        return;
    }
    let c = &row["card"];
    let state = match row["state"].as_str() {
        Some("unknown") | None => "not known",
        Some(s) => s,
    };
    let _ = write!(
        out,
        "  {}  {} ({state})",
        c["id"].as_str().unwrap_or_default(),
        c["title"].as_str().unwrap_or_default()
    );
    if let Some(at) = c["ended_at"].as_u64() {
        let _ = write!(out, " · closed {}", today(at));
    }
    if let Some(reason) = c["not_now"].as_str() {
        let _ = write!(out, " · Not now — {reason}");
    }
    if let Some(parent) = c["parent"].as_str() {
        let _ = write!(out, " · part of {parent}");
    }
    out.push('\n');
    if let Some(note) = c["note"].as_str() {
        for line in note.lines() {
            let _ = writeln!(out, "    {line}");
        }
    }
    if let Some(edges) = row["edges"].as_object() {
        for (id, source) in edges {
            let relation = if source["missing"] == true {
                "waits for missing task"
            } else if source["after"] == true && source["needs"] == true {
                "waits for (also advised)"
            } else if source["after"] == true {
                "waits for"
            } else if source["needs"] == true {
                "advised after"
            } else {
                continue;
            };
            let _ = writeln!(out, "    {relation} {id}");
        }
    }
}

fn task_detail(out: &mut String, detail: &Value) {
    let lines = ["goal", "now", "next"]
        .into_iter()
        .map(|k| (k, &detail["lines"][k]));
    let notes = detail["notes"].as_array().into_iter().flatten().map(|n| {
        let answer = n["by"] == "user" && n["role"] == "answer";
        (if answer { "answer" } else { "note" }, n)
    });
    for (label, line) in lines.chain(notes) {
        let Some(words) = line["text"].as_str() else {
            continue;
        };
        let author = line["name"].as_str().unwrap_or_default();
        let _ = write!(out, "  {label} by {author}");
        if label == "answer"
            && let Some(at) = line["at"].as_u64()
        {
            let _ = write!(out, " ({})", today(at));
        }
        if !line["outside"].is_null() {
            out.push_str(" (outside source)");
        }
        let _ = writeln!(out, " — {words}");
    }
    for link in detail["links"].as_array().into_iter().flatten() {
        if let Some(s) = link["path"].as_str().or_else(|| link["url"].as_str()) {
            let _ = writeln!(out, "  {s}");
        } else if let Some(repo) = link["repo"].as_str() {
            let _ = writeln!(out, "  {repo}#{}", link["number"]);
        }
    }
}

pub(super) fn render(view: &Value) -> String {
    let mut out = String::new();
    for field in ["conflict", "repair_error"] {
        if let Some(warning) = view[field].as_str() {
            let _ = writeln!(out, "Warning — {warning}");
        }
    }
    if let Some(counts) = view["counts"].as_object() {
        let summary = counts
            .iter()
            .map(|(k, n)| format!("{n} {k}"))
            .collect::<Vec<_>>();
        if !summary.is_empty() {
            let _ = writeln!(out, "{}", summary.join(" · "));
        }
    }
    if let Some(stages) = view["stages"].as_array() {
        if stages.is_empty() {
            out.push_str("No stages yet.\n");
        }
        for stage in stages {
            let _ = write!(out, "{}", stage["name"].as_str().unwrap_or_default());
            if let Some(kind) = stage["kind"].as_str() {
                let _ = write!(out, " [{kind}]");
            }
            if stage["done"] == true {
                out.push_str(" · Done");
            }
            if let Some(goal) = stage["goal"].as_str().filter(|s| !s.is_empty()) {
                let _ = write!(out, " — {goal}");
            }
            out.push('\n');
            for row in stage["cards"].as_array().into_iter().flatten() {
                card(&mut out, row);
            }
        }
    } else {
        let _ = writeln!(out, "{}", view["stage"].as_str().unwrap_or_default());
        card(&mut out, view);
        if let Some(detail) = view["detail"].as_str() {
            if view["card"]["note"].is_null() {
                let _ = writeln!(out, "  {detail}");
            }
        } else {
            task_detail(&mut out, &view["detail"]);
        }
    }
    out.retain(|c| c == '\n' || !c.is_control());
    out
}
