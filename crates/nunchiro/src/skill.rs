//! V2.5-31 (needs 145): `nunchiro skill get <name> [--file <f>] [--full]` prints a guide compiled into this binary:
//! `orchestration`, `nunchiro` (the files the short nunchiro skill sends an agent to when a task needs them) or `team`
//! (the files a teammate's short brief sends it to).
//! `team` and `nunchiro` are built in only: no file replaces them. For `orchestration`, a file of the same name in
//! `<home>/skills/orchestration/` replaces the built-in one. That folder is the user's: this command only reads it, and
//! only the listed names, never through a link, and never more than `MAX_BYTES`.
use std::{fs, io::Read, path::Path};

const MAX_BYTES: u64 = 256 * 1024;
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
const NUNCHIRO: [(&str, &str); 5] = [
    ("dialogs.md", include_str!("../guides/nunchiro/dialogs.md")),
    ("workers.md", include_str!("../guides/nunchiro/workers.md")),
    ("widgets.md", include_str!("../guides/nunchiro/widgets.md")),
    ("browser.md", include_str!("../guides/nunchiro/browser.md")),
    ("run.md", include_str!("../guides/nunchiro/run.md")),
];
/// What a teammate's short brief sends it to (`team::brief_text`); the first is the default.
const TEAM: [(&str, &str); 3] = [
    ("member.md", include_str!("../guides/team/member.md")),
    ("lead.md", include_str!("../guides/team/lead.md")),
    ("home.md", include_str!("../guides/team/home.md")),
];

pub(crate) fn run(skills: &Path, args: &[String]) -> Result<(), String> {
    print!("{}", get(skills, args)?);
    Ok(())
}

fn get(skills: &Path, args: &[String]) -> Result<String, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage =
        "usage: nunchiro skill get orchestration|classic|nunchiro|team [--file NAME] [--full]";
    let (name, rest) = match args.as_slice() {
        ["get", name, rest @ ..] => (*name, rest),
        _ => return Err(usage.into()),
    };
    let files = match name {
        "orchestration" => &ORCHESTRATION[..],
        "classic" => &CLASSIC[..],
        "nunchiro" => &NUNCHIRO[..],
        "team" => &TEAM[..],
        _ => return Err(format!("unknown skill: {name}")),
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
