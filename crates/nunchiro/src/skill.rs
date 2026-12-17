//! `nunchiro skill`: reads built-in/overridden guides (`get`), proposes validated `SKILL.md` diffs (`propose`),
//! and restores saved skill backups (`undo`, owner-only).
//! `team` and `nunchiro` are built in only: no file replaces them. For `orchestration`, a file of the same name in
//! `<home>/skills/orchestration/` replaces the built-in one. That folder is the user's: `get` only reads it, and
//! only the listed names, never through a link, and never more than `MAX_BYTES`.
use nunchiro_core::api::{Reply, Request};
use std::{fs, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

const MAX_BYTES: u64 = 256 * 1024;
const MAX_PROPOSAL_BYTES: u64 = 64 * 1024;
const ORCHESTRATION: [(&str, &str); 2] = [
    ("guide.md", include_str!("../guides/orchestration/guide.md")),
    (
        "review.md",
        include_str!("../guides/orchestration/review.md"),
    ),
];
/// Optional legacy templates moved out of the default orchestration set in M2 Phase 4.
const CLASSIC: [(&str, &str); 3] = [
    ("levels.md", include_str!("../guides/classic/levels.md")),
    (
        "brief-template.md",
        include_str!("../guides/classic/brief-template.md"),
    ),
    (
        "report-template.md",
        include_str!("../guides/classic/report-template.md"),
    ),
];
/// The nunchiro skill's reference files (plugin/skills/nunchiro/SKILL.md, "More, on demand"); the first is the default.
const NUNCHIRO: [(&str, &str); 6] = [
    ("dialogs.md", include_str!("../guides/nunchiro/dialogs.md")),
    ("workers.md", include_str!("../guides/nunchiro/workers.md")),
    ("widgets.md", include_str!("../guides/nunchiro/widgets.md")),
    ("browser.md", include_str!("../guides/nunchiro/browser.md")),
    ("hands.md", include_str!("../guides/nunchiro/hands.md")),
    ("run.md", include_str!("../guides/nunchiro/run.md")),
];
/// What a teammate's short brief sends it to (`team::brief_text`); the first is the default.
const TEAM: [(&str, &str); 4] = [
    ("member.md", include_str!("../guides/team/member.md")),
    ("lead.md", include_str!("../guides/team/lead.md")),
    ("home.md", include_str!("../guides/team/home.md")),
    ("designer.md", include_str!("../guides/team/designer.md")),
];

pub(crate) fn run(home: &Path, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => list(home, &args[1..]),
        Some("get") => {
            print!("{}", get(home, args)?);
            Ok(())
        }
        Some("propose") => propose(home, &args[1..]),
        Some("undo") => undo(home, &args[1..]),
        _ => Err("usage: nunchiro skill list|get|propose|undo ...".into()),
    }
}

fn seat_bot_id(home: &Path) -> Option<String> {
    if !home.join("core.sock").exists() {
        return None;
    }
    match super::call_local(
        home,
        Request::Session(nunchiro_core::api::SessionReq::AgentGet { id: "self".into() }),
    )
    .ok()?
    {
        Reply::Agent { session } => session.teammate,
        _ => None,
    }
}

fn list(home: &Path, args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err("usage: nunchiro skill list".into());
    }
    for builtin in ["orchestration", "classic", "nunchiro", "team"] {
        println!("{builtin}");
    }
    if let Some(bot_id) = seat_bot_id(home) {
        for name in
            nunchiro_core::team::bot_skills::list_bot_skill_names(&home.join("team"), &bot_id)
        {
            println!("{name}\tbot");
        }
    }
    for (name, h8) in nunchiro_core::team::skills::active_stamps(home) {
        println!("{name}\tmanaged\t{h8}");
    }
    Ok(())
}

fn propose(home: &Path, args: &[String]) -> Result<(), String> {
    let usage = "usage: nunchiro skill propose <name> --file <SKILL.md> [--item <id>]";
    let (mut name, mut file_path, mut item) = (None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--file" => file_path = Some(it.next().ok_or(usage)?.clone()),
            "--item" => item = Some(it.next().ok_or(usage)?.clone()),
            s if !s.starts_with("--") && name.is_none() => name = Some(s.to_string()),
            _ => return Err(usage.into()),
        }
    }
    let (Some(name), Some(file_path)) = (name, file_path) else {
        return Err(usage.into());
    };
    let path = Path::new(&file_path);
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err(format!(
                "{file_path}: not a regular file (links are refused)"
            ));
        }
        res => res.map_err(|e| format!("{file_path}: {e}"))?,
    };
    let meta = file.metadata().map_err(|e| format!("{file_path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!(
            "{file_path}: not a regular file (links are refused)"
        ));
    }
    let mut content = String::new();
    file.take(MAX_PROPOSAL_BYTES + 1)
        .read_to_string(&mut content)
        .map_err(|e| format!("{file_path}: {e}"))?;
    if content.len() as u64 > MAX_PROPOSAL_BYTES {
        return Err(format!("skill {name}: SKILL.md is over 64 KB"));
    }
    super::ensure_core(home)?;
    match super::call(
        home,
        Request::SkillPropose {
            name,
            content,
            item,
        },
    )? {
        Reply::Text { text } => println!("{text}"),
        reply => println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}

fn undo(home: &Path, args: &[String]) -> Result<(), String> {
    let usage = "usage: nunchiro skill undo <name>";
    let [name] = args else {
        return Err(usage.into());
    };
    if name.starts_with('-') {
        return Err(usage.into());
    }
    super::ensure_core(home)?;
    match super::call(home, Request::SkillUndo { name: name.clone() })? {
        Reply::Text { text } => println!("{text}"),
        reply => println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}

fn get(home: &Path, args: &[String]) -> Result<String, String> {
    let skills = home.join("skills");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage = "usage: nunchiro skill get <name> [--file NAME] [--full]";
    let (name, rest) = match args.as_slice() {
        ["get", name, rest @ ..] => (*name, rest),
        _ => return Err(usage.into()),
    };
    let files = match name {
        "orchestration" => &ORCHESTRATION[..],
        "classic" => &CLASSIC[..],
        "nunchiro" => &NUNCHIRO[..],
        "team" => &TEAM[..],
        _ => {
            if !rest.is_empty() {
                return Err(usage.into());
            }
            if let Some(bot_id) = seat_bot_id(home)
                && let Some(text) = nunchiro_core::team::bot_skills::load_bot_skill(
                    &home.join("team"),
                    &bot_id,
                    name,
                )
            {
                return Ok(text);
            }
            if nunchiro_core::team::skills::check_name(name).is_ok()
                && let Some(text) = nunchiro_core::team::skills::read_live(home, name)?
            {
                return Ok(text);
            }
            return Err(format!("unknown skill: {name}"));
        }
    };
    // Only `orchestration` and `classic` hold guides/templates the user edits. A seat follows the others as its brief,
    // so a file another session could plant never replaces them.
    let dir = matches!(name, "orchestration" | "classic").then(|| skills.join(name));
    let dir = dir.as_deref();
    match rest {
        [] => file(dir, files, files[0].0),
        ["--file", f] => file(dir, files, f),
        ["--full"] => {
            let mut out = String::new();
            for (f, _) in files {
                out.push_str(&format!("<!-- file: {f} -->\n"));
                out.push_str(&file(dir, files, f)?);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Ok(out)
        }
        _ => Err(usage.into()),
    }
}

/// The user's copy of `name` when one is there, else the built-in; `name` must be one of the listed files.
fn file(dir: Option<&Path>, files: &[(&str, &str)], name: &str) -> Result<String, String> {
    let builtin = files
        .iter()
        .find(|(f, _)| *f == name)
        .map(|(_, body)| *body)
        .ok_or_else(|| format!("unknown file: {name}"))?;
    let Some(dir) = dir else {
        return Ok(builtin.into());
    };
    // The folders on the way must be real folders too, so a linked `skills/` or `skills/<name>/` cannot redirect reads.
    for folder in [dir.parent().unwrap_or(dir), dir] {
        match fs::symlink_metadata(folder) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(builtin.into()),
            _ => {
                return Err(format!(
                    "{}: not a folder (links are refused)",
                    folder.display()
                ));
            }
        }
    }
    let path = dir.join(name);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(builtin.into()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !meta.file_type().is_file() {
        return Err(format!(
            "{}: not a regular file (links are refused)",
            path.display()
        ));
    }
    let mut text = String::new();
    fs::File::open(&path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if text.len() as u64 > MAX_BYTES {
        return Err(format!("{}: larger than 256 KiB", path.display()));
    }
    Ok(text)
}
