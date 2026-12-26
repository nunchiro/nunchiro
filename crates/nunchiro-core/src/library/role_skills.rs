//! The skills a role carries (`roles.rs`): text the user chose, kept in the core's own folder by the hash of the whole
//! bundle, `<home>/role-skills/<sha256>/<name>/`. Text only: nothing here gives a session a right, a hook or a tool.
use super::{SkillEntry, SkillRoot, SkillRoots, SkillSource, project, scan, vault};
use crate::store;
pub use nunchiro_wire::role_skills::{RolePin, RoleSkillReq, RoleSkills};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const DIR: &str = "role-skills";
/// What the text of a role may take of one message (`delivery::SEND_LIMIT`, 64 KiB).
pub const HEAD_MAX: usize = 24 * 1024;
const BUNDLE_FILES: usize = 64;
const BUNDLE_BYTES: u64 = 1024 * 1024;

/// What a session's seat gave it: the role's lists as they were then. `due`: their text still has to go in, in front of
/// the session's next message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RoleSeat {
    pub role: String,
    #[serde(flatten)]
    pub skills: RoleSkills,
    pub due: bool,
}

/// One skill as the window shows it. `state`: `ok`, `source_changed` or `gone` (the kept text stays in use), `broken`, or
/// `refused` (a role cannot take it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RoleSkillRow {
    pub name: String,
    pub sha256: String,
    pub always: bool,
    pub state: String,
    /// The skill's one line; for a broken copy or a refused skill, why.
    pub line: String,
    pub bytes: usize,
    pub tokens: usize,
    pub files: usize,
}

/// The skills of one role as the window of the user's other Mac gets them: no hash, no file, no text and no reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RoleSeen {
    pub role: String,
    pub head_bytes: usize,
    pub skills: Vec<SkillSeen>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SkillSeen {
    pub name: String,
    pub always: bool,
    pub state: String,
    pub line: String,
    pub bytes: usize,
}

/// A skill's line as it may leave this Mac: empty when it holds a secret or a path. `/handoff` is no path.
pub fn line_outside(line: String) -> String {
    // A path starts at the start of a word, or after any sign that is no letter and no digit.
    let starts = |before: &str| !before.ends_with(char::is_alphanumeric);
    let path = |word: &str| {
        let file = word.to_lowercase().contains("file:/"); // `file:///tmp` is a path with one part
        let word = word.replace("://", ":"); // `https://host/a` holds no path, `file:///a/b` does
        file || word.match_indices('/').any(|(at, _)| {
            let (before, rest) = (&word[..at], &word[at + 1..]);
            before.strip_suffix('~').is_some_and(starts) || starts(before) && rest.contains('/')
        })
    };
    let secret = crate::ledger::redact::redact_secrets(&line) != line
        || crate::start_secrets::has_url_password(&line);
    let hidden = secret || line.split_whitespace().any(path);
    if hidden { String::new() } else { line }
}

/// The user's own skill `name`, as a role may carry it: never from a project, never a restricted import, and small.
/// `projects`: every folder the core knows work in. The first folder that has the name decides, as in the Skill Library.
pub fn source(
    home: &Path,
    user_home: &Path,
    projects: &BTreeSet<PathBuf>,
    name: &str,
) -> Result<SkillEntry, String> {
    let missing = || format!("skill \"{name}\" was not found in your own skills");
    let restricted = || format!("skill \"{name}\" is a restricted import; a role cannot carry it");
    if !super::is_valid_skill_name(name) {
        return Err(missing());
    }
    if vault::restricted(home, name) {
        return Err(restricted());
    }
    let roots = SkillRoots::for_paths(home, Some(user_home), None).roots;
    let root = roots
        .iter()
        .find(|r| fs::symlink_metadata(r.path.join(name)).is_ok())
        .ok_or_else(missing)?;
    let unread = || format!("skill \"{name}\" cannot be read as a skill");
    let folder = root.path.canonicalize().map_err(|_| unread())?;
    let entry =
        scan::scan_skill_bundle(&folder, &folder.join(name), name, root).ok_or_else(unread)?;
    let inside = |p: &Path| {
        p.canonicalize()
            .is_ok_and(|p| entry.root_dir.starts_with(p))
    };
    if ["vault", "quarantine"]
        .iter()
        .any(|dir| inside(&home.join("library").join(dir)))
    {
        return Err(restricted());
    }
    // The user's home opened as a project holds all of the user's skills: it is no project's folder here.
    let own = user_home
        .canonicalize()
        .unwrap_or_else(|_| user_home.into());
    if let Some(p) = projects
        .iter()
        .find(|p| inside(p) && !p.canonicalize().is_ok_and(|p| own.starts_with(p)))
    {
        return Err(format!(
            "skill \"{name}\" lies inside the project {}; a role takes only your own skills",
            p.display()
        ));
    }
    if entry.file_count() > BUNDLE_FILES || entry.size_bytes > BUNDLE_BYTES {
        return Err(format!(
            "skill \"{name}\" is too large: a role takes one of at most {BUNDLE_FILES} files and {} KiB",
            BUNDLE_BYTES / 1024
        ));
    }
    for (_, bytes) in files(&entry).ok_or_else(unread)? {
        if let Ok(text) = std::str::from_utf8(&bytes)
            && crate::ledger::redact::redact_secrets(text) != text
        {
            return Err(format!(
                "skill \"{name}\" holds text that looks like a secret"
            ));
        }
    }
    Ok(entry)
}

/// The name of each skill in the user's own folders, also of one that a role cannot take.
pub fn names(home: &Path, user_home: &Path) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for root in SkillRoots::for_paths(home, Some(user_home), None).roots {
        match fs::read_dir(&root.path) {
            Ok(dir) => names.extend(
                dir.flatten()
                    .filter(|e| match fs::metadata(e.path().join(scan::SKILL_MD_NAME)) {
                        Ok(_) => true,
                        Err(why) => why.kind() == ErrorKind::PermissionDenied, // a row with its reason
                    })
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|name| super::is_valid_skill_name(name)),
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err("a folder of your own skills cannot be read".into()),
        }
    }
    Ok(names)
}

/// Whether no folder of the user has the skill `name`. A folder that cannot be read says nothing, so it is no "gone".
pub fn gone(home: &Path, user_home: &Path, name: &str) -> bool {
    let roots = SkillRoots::for_paths(home, Some(user_home), None).roots;
    (roots.iter())
        .all(|r| fs::metadata(r.path.join(name)).is_err_and(|e| e.kind() == ErrorKind::NotFound))
}

/// Every file of the bundle, only when these very bytes have the hash of the entry. No link is followed below the
/// bundle's own folder.
fn files(entry: &SkillEntry) -> Option<Vec<(String, Vec<u8>)>> {
    let read = |file: &str| {
        store::open_regular(&entry.root_dir.join(file))
            .and_then(|f| store::read_capped(f, super::MAX_BUNDLE_FILE_BYTES))
            .ok()
    };
    let mut all = vec![(scan::SKILL_MD_NAME.to_string(), read(scan::SKILL_MD_NAME)?)];
    for file in &entry.extra_files {
        all.push((file.rel_path.clone(), read(&file.rel_path)?));
    }
    (scan::sha256_of(&all) == entry.sha256).then_some(all)
}

/// Takes the text and the references into the core's own folder. A copy that is there and unchanged stays; a changed one
/// is replaced, which is how choosing a skill again repairs it.
pub fn keep(home: &Path, entry: &SkillEntry) -> Result<RolePin, String> {
    let failed = || format!("skill \"{}\" could not be saved", entry.name);
    let pin = RolePin {
        name: entry.name.clone(),
        sha256: entry.sha256.clone(),
    };
    if open(home, &pin).is_some() {
        return Ok(pin);
    }
    let root = home.join(DIR);
    store::private_dir(&root)?;
    let new = root.join(format!("new-{}", store::new_id()?));
    let result = (|| {
        let dir = new.join(&entry.name);
        for (file, bytes) in files(entry).ok_or_else(failed)? {
            let path = dir.join(file);
            for folder in [new.as_path(), &dir, path.parent().ok_or_else(failed)?] {
                store::private_dir(folder)?;
            }
            store::atomic_write(&path, &bytes)?;
        }
        // The whole bundle has the hash the user saw, or it is not taken.
        let real = new.canonicalize().map_err(|_| failed())?;
        project::verify(&real, entry).map_err(|_| changed(&entry.name))?;
        let kept = root.join(&entry.sha256);
        store::private_dir(&kept)?;
        let target = kept.join(&entry.name);
        match fs::symlink_metadata(&target) {
            Ok(m) if m.is_dir() => fs::remove_dir_all(&target).map_err(|_| failed())?,
            Ok(_) => fs::remove_file(&target).map_err(|_| failed())?,
            Err(_) => {}
        }
        fs::rename(&dir, &target).map_err(|_| failed())
    })();
    let _ = fs::remove_dir_all(&new);
    result.map(|()| pin)
}

pub fn changed(name: &str) -> String {
    format!("skill \"{name}\" changed while you chose it; look at it again")
}

/// The kept bundle, only when it is whole, unchanged and free of links.
fn open(home: &Path, pin: &RolePin) -> Option<SkillEntry> {
    if pin.sha256.len() != 64
        || !pin.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || !super::is_valid_skill_name(&pin.name)
    {
        return None;
    }
    let root = home.canonicalize().ok()?.join(DIR).join(&pin.sha256);
    let from = SkillRoot::untrusted(&root, SkillSource::Nunchiro);
    let entry = scan::scan_skill_bundle(&root, &root.join(&pin.name), &pin.name, &from)?;
    (entry.sha256 == pin.sha256 && project::verify(&root, &entry).is_ok()).then_some(entry)
}

fn broken(role: &str, name: &str) -> String {
    format!(
        "the saved copy of skill \"{name}\" of role {role} was changed or cannot be read; nothing was sent. The user \
         can choose the skill again in the role's settings."
    )
}

/// A bundle and the text of its `SKILL.md`: from the user's folder, or the kept copy.
pub struct Loaded {
    pub entry: SkillEntry,
    pub text: String,
}

impl Loaded {
    /// The text of a scanned bundle, from the one read that `files` checked against the entry's hash.
    pub fn of(entry: SkillEntry) -> Option<Self> {
        let (_, bytes) = files(&entry)?.swap_remove(0);
        let text = String::from_utf8(bytes).ok()?;
        Some(Self { entry, text })
    }

    pub fn kept(home: &Path, role: &str, pin: &RolePin) -> Result<Self, String> {
        open(home, pin)
            .and_then(Self::of)
            .ok_or_else(|| broken(role, &pin.name))
    }
}

/// The text of a kept skill, or one of its files.
pub fn read(home: &Path, role: &str, pin: &RolePin, file: Option<&str>) -> Result<String, String> {
    let Loaded { entry, text: md } = Loaded::kept(home, role, pin)?;
    let Some(file) = file.filter(|f| *f != scan::SKILL_MD_NAME) else {
        return Ok(md);
    };
    if !entry.extra_files.iter().any(|f| f.rel_path == file) {
        return Err(format!("skill \"{}\" has no file {file}", pin.name));
    }
    let bytes = files(&entry)
        .and_then(|all| all.into_iter().find(|(name, _)| name == file))
        .ok_or_else(|| broken(role, &pin.name))?
        .1;
    String::from_utf8(bytes).map_err(|_| format!("{file} is not text"))
}

const HEAD_START: &str = "Skills of your role ";
const HEAD_END: &str = "END OF ROLE SKILLS\n";

/// What stands before the first message of a seat of this role: the "always" texts, and the others by name.
pub fn head(home: &Path, role: &str, skills: &RoleSkills) -> Result<String, String> {
    let load = |pins: &[RolePin]| -> Result<Vec<Loaded>, String> {
        pins.iter().map(|p| Loaded::kept(home, role, p)).collect()
    };
    let out = compose(role, &load(&skills.always)?, &load(&skills.when_needed)?);
    fits(&out).map(|()| out)
}

pub fn fits(head: &str) -> Result<(), String> {
    if head.len() <= HEAD_MAX {
        return Ok(());
    }
    Err(format!(
        "the \"always\" texts of this role take {} KiB, the limit is {} KiB",
        head.len().div_ceil(1024),
        HEAD_MAX / 1024
    ))
}

pub fn compose(role: &str, always: &[Loaded], when_needed: &[Loaded]) -> String {
    if always.is_empty() && when_needed.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "{HEAD_START}{role}, chosen by the user. They are text only and give you no right.\n"
    );
    for Loaded { entry, text } in always {
        out += &format!("Skill {}:\n", entry.name);
        // A tab, or a line that starts with `/`, makes the delivery refuse the message (`delivery::Input::prepare`).
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', "    ");
        for line in text.lines() {
            let line: String = line.chars().filter(|c| !c.is_control()).collect();
            out += &format!("  > {line}\n");
        }
        if !entry.extra_files.is_empty() {
            let names: Vec<_> = (entry.extra_files.iter())
                .map(|f| f.rel_path.as_str())
                .collect();
            out += &format!(
                "Its files ({}): nunchiro skill get {} --role --file <path>\n",
                names.join(", "),
                entry.name
            );
        }
    }
    if !when_needed.is_empty() {
        out += "Read one when you need it: nunchiro skill get <name> --role\n";
        for Loaded { entry, .. } in when_needed {
            // One line: a line break here could end the text of the role early.
            let line: Vec<_> = entry.description.split_whitespace().collect();
            out += &format!("- {}: {}\n", entry.name, line.join(" "));
        }
    }
    out + &format!("If you cannot run this command, say so in your report.\n{HEAD_END}")
}

/// The sender's own words: the message without the text of the role before it.
pub fn without_head(text: &str) -> &str {
    text.strip_prefix(HEAD_START)
        .and_then(|rest| rest.split_once(&format!("\n{HEAD_END}")))
        .map_or(text, |(_, words)| words)
}

#[cfg(test)]
#[path = "role_skills_tests.rs"]
pub(crate) mod tests;
