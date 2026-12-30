//! `nunchiro skill`: lists/searches/reads skills from the read-through multi-file Skill Library,
//! serves built-in/overridden guides (`get`), proposes validated `SKILL.md` diffs (`propose`),
//! and restores saved skill backups (`undo`, owner-only).
//! `team` and `nunchiro` are built in only: no file replaces them. For `orchestration`, a file of the same name in
//! `<home>/skills/orchestration/` replaces the built-in one. That folder is the user's: `get` only reads it, and
//! only the listed names, never through a link, and never more than `MAX_BYTES`.
use nunchiro_core::api::{Reply, Request};
pub(crate) use nunchiro_core::library::role_skills::RoleSkillReq;
use nunchiro_core::library::{SkillEntry, SkillIndex, SkillRoots};
use std::{
    collections::HashSet,
    env, fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const BUILTINS: [&str; 4] = ["orchestration", "classic", "nunchiro", "team"];

const MAX_BYTES: u64 = 256 * 1024;
const MAX_PROPOSAL_BYTES: u64 = 64 * 1024;
const DEFAULT_FIND_LIMIT: usize = 20;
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
        Some("find") => find(home, &args[1..]),
        Some("get") => {
            print!("{}", get(home, args)?);
            Ok(())
        }
        Some("propose") => propose(home, &args[1..]),
        Some("undo") => undo(home, &args[1..]),
        _ => Err("usage: nunchiro skill list|find|get|propose|undo ...".into()),
    }
}

fn effective_project(project: Option<&Path>) -> Option<PathBuf> {
    project
        .map(Path::to_path_buf)
        .or_else(|| env::current_dir().ok())
}

fn scan_library(home: &Path, project: Option<&Path>) -> SkillIndex {
    let user_home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty() && p.is_absolute());
    let proj = effective_project(project);
    let roots = SkillRoots::for_paths(home, user_home.as_deref(), proj.as_deref());
    SkillIndex::scan(&roots)
}

enum ListedSkill<'a> {
    BuiltIn(&'static str),
    Bot(String),
    Managed { name: String, hash8: String },
    Library(&'a SkillEntry),
}

fn collect_listed_skills<'a>(home: &Path, index: &'a SkillIndex) -> Vec<ListedSkill<'a>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for builtin in BUILTINS {
        seen.insert(builtin.to_string());
        out.push(ListedSkill::BuiltIn(builtin));
    }
    if let Some(bot_id) = seat_bot_id(home) {
        for name in
            nunchiro_core::team::bot_skills::list_bot_skill_names(&home.join("team"), &bot_id)
        {
            if seen.insert(name.clone()) {
                out.push(ListedSkill::Bot(name));
            }
        }
    }
    for (name, hash8) in nunchiro_core::team::skills::active_stamps(home) {
        if seen.insert(name.clone()) {
            out.push(ListedSkill::Managed { name, hash8 });
        }
    }
    for entry in index.list() {
        if seen.insert(entry.name.clone()) {
            out.push(ListedSkill::Library(entry));
        }
    }
    out
}

fn listed_skill_to_json(item: &ListedSkill<'_>) -> serde_json::Value {
    match item {
        ListedSkill::BuiltIn(name) => serde_json::json!({
            "name": name,
            "source": "built-in",
        }),
        ListedSkill::Bot(name) => serde_json::json!({
            "name": name,
            "source": "bot",
        }),
        ListedSkill::Managed { name, hash8 } => serde_json::json!({
            "name": name,
            "source": "managed",
            "hash8": hash8,
        }),
        ListedSkill::Library(entry) => entry_to_json(entry),
    }
}

fn format_listed_skill_line(item: &ListedSkill<'_>) -> String {
    match item {
        ListedSkill::BuiltIn(name) => (*name).to_string(),
        ListedSkill::Bot(name) => format!("{name}\tbot"),
        ListedSkill::Managed { name, hash8 } => format!("{name}\tmanaged\t{hash8}"),
        ListedSkill::Library(entry) => format_entry_line(entry),
    }
}

fn entry_to_json(entry: &SkillEntry) -> serde_json::Value {
    serde_json::json!({
        "name": entry.name,
        "source": entry.source_origin.as_str(),
        "description": entry.description,
        "tags": entry.tags,
        "root_dir": entry.root_dir,
        "skill_md_path": entry.skill_md_path,
        "file_count": entry.file_count(),
        "extra_files": entry.extra_files.iter().map(|f| &f.rel_path).collect::<Vec<_>>(),
        "size_bytes": entry.size_bytes,
        "sha256": entry.sha256,
    })
}

fn format_entry_line(entry: &SkillEntry) -> String {
    let count = entry.file_count();
    let unit = if count == 1 { "file" } else { "files" };
    if entry.description.is_empty() {
        format!("{}\t{}\t{count} {unit}", entry.name, entry.source_origin)
    } else {
        format!(
            "{}\t{}\t{count} {unit}\t{}",
            entry.name, entry.source_origin, entry.description
        )
    }
}

fn seat(home: &Path) -> Result<Option<nunchiro_core::api::Session>, String> {
    if home.join("core.sock").exists()
        && let Ok(Reply::Agent { session }) = super::call_local(
            home,
            Request::Session(nunchiro_core::api::SessionReq::AgentGet { id: "self".into() }),
        )
    {
        return Ok(Some(session));
    }
    if env::var_os("NUNCHIRO_SESSION").is_some() || env::var_os("NUNCHIRO_TOKEN").is_some() {
        return Err("skill_scope_invalid: cannot identify the session".into());
    }
    Ok(None)
}

fn seat_bot_id(home: &Path) -> Option<String> {
    seat(home).ok()??.teammate
}

fn list(home: &Path, args: &[String]) -> Result<(), String> {
    let usage = "usage: nunchiro skill list [--project DIR] [--json]";
    let mut project: Option<PathBuf> = None;
    let mut json = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--project" => project = Some(PathBuf::from(it.next().ok_or(usage)?)),
            "--json" => json = true,
            _ => return Err(usage.into()),
        }
    }
    let index = scan_library(home, project.as_deref());
    let listed = collect_listed_skills(home, &index);
    if json {
        let skills: Vec<serde_json::Value> = listed.iter().map(listed_skill_to_json).collect();
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({ "skills": skills }))
                .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    for item in &listed {
        println!("{}", format_listed_skill_line(item));
    }
    Ok(())
}

fn find(home: &Path, args: &[String]) -> Result<(), String> {
    let usage = "usage: nunchiro skill find <query> [--project DIR] [--limit N] [--json]";
    let mut query_parts: Vec<String> = Vec::new();
    let mut project: Option<PathBuf> = None;
    let mut limit = DEFAULT_FIND_LIMIT;
    let mut json = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--project" => project = Some(PathBuf::from(it.next().ok_or(usage)?)),
            "--limit" => {
                let raw = it.next().ok_or(usage)?;
                limit = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --limit: {raw}"))?;
            }
            "--json" => json = true,
            s if !s.starts_with("--") => query_parts.push(s.to_string()),
            _ => return Err(usage.into()),
        }
    }
    let query = query_parts.join(" ");
    if query.trim().is_empty() {
        return Err(usage.into());
    }
    let index = scan_library(home, project.as_deref());
    let matches = index.find(&query, limit);
    if json {
        let skills: Vec<serde_json::Value> = matches.into_iter().map(entry_to_json).collect();
        println!(
            "{}",
            serde_json::to_string(&serde_json::json!({ "query": query, "skills": skills }))
                .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if matches.is_empty() {
        println!("No matching skills.");
        return Ok(());
    }
    for entry in matches {
        println!("{}", format_entry_line(entry));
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

struct GetFlags {
    role: bool,
    file: Option<String>,
    full: bool,
    project: Option<PathBuf>,
    json: bool,
}

fn parse_get_flags(rest: &[&str], usage: &str) -> Result<GetFlags, String> {
    let mut flags = GetFlags {
        role: false,
        file: None,
        full: false,
        project: None,
        json: false,
    };
    let mut it = rest.iter().copied();
    while let Some(arg) = it.next() {
        match arg {
            "--file" => flags.file = Some(it.next().ok_or(usage)?.to_string()),
            "--role" => flags.role = true,
            "--full" => flags.full = true,
            "--project" => flags.project = Some(PathBuf::from(it.next().ok_or(usage)?)),
            "--json" => flags.json = true,
            _ => return Err(usage.into()),
        }
    }
    if flags.full && flags.file.is_some()
        || flags.role && (flags.full || flags.json || flags.project.is_some())
    {
        return Err(usage.into());
    }
    Ok(flags)
}

fn builtin_files(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match name {
        "orchestration" => Some(&ORCHESTRATION[..]),
        "classic" => Some(&CLASSIC[..]),
        "nunchiro" => Some(&NUNCHIRO[..]),
        "team" => Some(&TEAM[..]),
        _ => None,
    }
}

fn get(home: &Path, args: &[String]) -> Result<String, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage =
        "usage: nunchiro skill get <name> [--role] [--file NAME] [--full] [--project DIR] [--json]";
    let (name, rest) = match args.as_slice() {
        ["get", name, rest @ ..] => (*name, rest),
        _ => return Err(usage.into()),
    };
    let flags = parse_get_flags(rest, usage)?;
    if flags.role {
        let (name, file) = (name.to_string(), flags.file);
        return match super::call_role_skill(home, RoleSkillReq::RoleSkillRead { name, file })? {
            Reply::Text { text } => Ok(text),
            _ => Err("invalid skill reply".into()),
        };
    }
    if let Some(files) = builtin_files(name) {
        return get_builtin(home, name, files, &flags);
    }
    let session = seat(home)?;
    if let Some(s) = &session
        && let Some(scope) = &s.skill_seat
    {
        use nunchiro_core::library::project;
        let denied = "skill_scope_invalid: skill not approved for this session";
        let hash = scope.pins.get(name).ok_or(denied)?;
        let index = project::index(&project::seat(home, &s.id).join("skills"));
        let entry = index
            .get(name)
            .filter(|e| &e.sha256 == hash)
            .ok_or("skill_scope_invalid: private skill missing or changed")?;
        if flags.file.as_ref().is_some_and(|file| {
            file != "SKILL.md" && !entry.extra_files.iter().any(|f| &f.rel_path == file)
        }) {
            return Err("skill_scope_invalid: file not listed for this skill".into());
        }
        return get_indexed(&index, name, &flags);
    }
    if let Some(bot_id) = session.and_then(|s| s.teammate)
        && let Some((_, text)) =
            nunchiro_core::team::bot_skills::load_bot_skills(&home.join("team"), &bot_id)
                .into_iter()
                .find(|(skill_name, _)| skill_name == name)
    {
        return format_single_skill_get(name, "bot", text, None, &flags);
    }
    if nunchiro_core::team::skills::check_name(name).is_ok()
        && let Some(text) = nunchiro_core::team::skills::read_live(home, name)?
    {
        let h8 = nunchiro_core::team::skills::hash8(&text);
        return format_single_skill_get(name, "managed", text, Some(h8), &flags);
    }
    get_library(home, name, &flags)
}

fn get_builtin(
    home: &Path,
    name: &str,
    files: &[(&str, &str)],
    flags: &GetFlags,
) -> Result<String, String> {
    // Only `orchestration` and `classic` hold guides/templates the user edits. A seat follows the others as its brief,
    // so a file another session could plant never replaces them.
    let dir = (env::var_os("NUNCHIRO_SESSION").is_none()
        && env::var_os("NUNCHIRO_TOKEN").is_none()
        && matches!(name, "orchestration" | "classic"))
    .then(|| home.join("skills").join(name));
    let dir = dir.as_deref();
    let (selected_file, content) = if flags.full {
        let mut out = String::new();
        for (f, _) in files {
            out.push_str(&format!("<!-- file: {f} -->\n"));
            out.push_str(&file(dir, files, f)?);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        (None, out)
    } else {
        let target = flags.file.as_deref().unwrap_or(files[0].0);
        (Some(target), file(dir, files, target)?)
    };
    if !flags.json {
        return Ok(content);
    }
    let file_names: Vec<&str> = files.iter().map(|(f, _)| *f).collect();
    let mut payload = serde_json::json!({
        "name": name,
        "source": "built-in",
        "files": file_names,
        "content": content,
    });
    if let Some(f) = selected_file {
        payload["file"] = serde_json::Value::String(f.to_string());
    }
    serde_json::to_string(&payload)
        .map(|s| format!("{s}\n"))
        .map_err(|e| e.to_string())
}

fn format_single_skill_get(
    name: &str,
    source: &str,
    content: String,
    hash8: Option<String>,
    flags: &GetFlags,
) -> Result<String, String> {
    if flags.file.is_some() {
        return Err(format!("skill {name} ({source}) does not support --file"));
    }
    if flags.full {
        return Err(format!("skill {name} ({source}) does not support --full"));
    }
    if !flags.json {
        return Ok(content);
    }
    let mut payload = serde_json::json!({
        "name": name,
        "source": source,
        "content": content,
    });
    if let Some(h8) = hash8 {
        payload["hash8"] = serde_json::Value::String(h8);
    }
    serde_json::to_string(&payload)
        .map(|s| format!("{s}\n"))
        .map_err(|e| e.to_string())
}

fn get_library(home: &Path, name: &str, flags: &GetFlags) -> Result<String, String> {
    if flags.full {
        return Err(format!("skill {name} does not support --full"));
    }
    let index = scan_library(home, flags.project.as_deref());
    get_indexed(&index, name, flags)
}
fn get_indexed(index: &SkillIndex, name: &str, flags: &GetFlags) -> Result<String, String> {
    let Some(entry) = index.get(name) else {
        return Err(format!("unknown skill: {name}"));
    };
    if let Some(rel_path) = &flags.file {
        let content = index.read_bundle_file(name, rel_path)?;
        if flags.json {
            let payload = serde_json::json!({
                "name": entry.name,
                "source": entry.source_origin.as_str(),
                "root_dir": entry.root_dir,
                "file": rel_path,
                "content": content,
            });
            return serde_json::to_string(&payload)
                .map(|s| format!("{s}\n"))
                .map_err(|e| e.to_string());
        }
        return Ok(content);
    }
    let content = index.read_skill_md(name)?;
    if flags.json {
        let mut payload = entry_to_json(entry);
        payload["content"] = serde_json::Value::String(content);
        return serde_json::to_string(&payload)
            .map(|s| format!("{s}\n"))
            .map_err(|e| e.to_string());
    }
    Ok(format_library_skill_text(entry, &content))
}

fn format_library_skill_text(entry: &SkillEntry, content: &str) -> String {
    let mut out = content.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\n---\n");
    out.push_str(&format!("bundle_dir: {}\n", entry.root_dir.display()));
    out.push_str(&format!("source: {}\n", entry.source_origin));
    if !entry.extra_files.is_empty() {
        out.push_str("files:\n");
        for f in &entry.extra_files {
            out.push_str(&format!("- {}\n", f.rel_path));
        }
    }
    out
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
