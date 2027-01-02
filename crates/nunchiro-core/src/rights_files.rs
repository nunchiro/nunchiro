//! The files of the Nunchiro home that hold rights: which file a path names, and the hook that looks at every edit of
//! them (`nunchiro hook rights`). The hook and the core both ask here, each with its own home.
pub mod change;

use serde_json::Value;
use std::{
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};

/// Every file with rights directly under the home; `folders/<id>.json` is one too.
const FILES: [&str; 11] = [
    "settings.json",
    "approvals.json",
    "team/bots.json",
    "team/team.json",
    "ledger.json",
    "machine-meta.v1.json",
    "machine-meta.v2.json",
    "hands-apps.json",
    "sessions.json",
    "browser-devices.json",
    TOKENS,
];
/// The task database by how its names begin, first what holds its content: the file with its log, its lock, its copies and those that were kept, the files
/// that say whether it counts, and what keeps an older app out.
pub(crate) const DATABASE: [&str; 3] = ["nunchiro.db", "store.", "core.v2."];
const COPIES: &str = "nunchiro.db.copies/";
/// The copies of other Macs: in it a folder for each, with its own `COPIES`.
const FROM: &str = "nunchiro.db.from/";
/// Every folder that holds copies, or folders with copies.
fn copies(home: &Path) -> Vec<String> {
    let mut all = vec![COPIES.to_string(), FROM.to_string()];
    for source in fs::read_dir(home.join(FROM))
        .into_iter()
        .flatten()
        .flatten()
    {
        let source = format!("{FROM}{}/", source.file_name().to_string_lossy());
        all.extend([format!("{source}{COPIES}"), source]);
    }
    all
}
/// Never on a card: its whole content is secret.
pub const TOKENS: &str = "tokens.json";
/// The tools of Claude that write a file.
pub const CLAUDE_MATCHER: &str = "Edit|MultiEdit|Write|NotebookEdit";
/// The mark of its card (`Decision::outward`). No `outward::Kind`: the classes of shell and MCP calls do not know it.
pub const MARK: &str = "rights";

/// The path that a call of an edit tool names: its own words, and the place where Claude's tool looks. Each tool reads one
/// key only. It takes the spaces around the words away and knows `~`; other words start in the folder of the call.
pub fn place(call: &Value) -> Option<(&str, PathBuf)> {
    let key = match call["tool_name"].as_str()? {
        "NotebookEdit" => "notebook_path",
        _ => "file_path",
    };
    let words = call["tool_input"][key].as_str()?;
    let name = words.trim();
    let place = match (name.strip_prefix("~/"), env::var_os("HOME")) {
        (Some(rest), Some(user)) => PathBuf::from(user).join(rest),
        _ => Path::new(call["cwd"].as_str().unwrap_or_default()).join(name),
    };
    Some((words, place))
}
/// The full path of the file with rights that `path` names, whatever road it takes: a link, `..`, a hard link or other
/// letters. A file that is not there yet counts by its place. The agent's tool can take `..` out of the words before
/// it opens the file, so both readings of the path are looked at.
pub fn find(home: &Path, path: &Path) -> Option<PathBuf> {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => _ = plain.pop(),
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    let home = home.canonicalize().ok()?;
    at(&home, path).or_else(|| at(&home, &plain))
}
fn at(home: &Path, path: &Path) -> Option<PathBuf> {
    let Some(id) = identity(path) else {
        // A write through a link to a file that is not there makes that file.
        let to = fs::read_link(path).ok();
        let to = to.and_then(|to| Some(path.parent()?.join(to)));
        return new_file(home, to.as_deref().unwrap_or(path));
    };
    let folder = fs::read_dir(home.join("folders")).into_iter().flatten();
    let folder = folder.filter_map(|e| Some(e.ok()?.path()));
    let folder = folder.filter(|p| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    });
    let list = |folder: PathBuf| fs::read_dir(folder).into_iter().flatten().flatten();
    let database = list(home.into()).filter(|e| {
        let name = e.file_name().to_string_lossy().to_lowercase();
        DATABASE.iter().any(|start| name.starts_with(start))
    });
    let copies = copies(home).into_iter().flat_map(|f| list(home.join(f)));
    let database = database.chain(copies).map(|e| e.path());
    let mut all = FILES
        .iter()
        .map(|f| home.join(f))
        .chain(folder)
        .chain(database);
    let file = all.find(|f| identity(f) == Some(id))?;
    Some(file.canonicalize().unwrap_or(file))
}
/// Device and inode of the file behind `path`.
fn identity(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}
/// No file is there: the nearest folder that is, and the rest of the name without regard to case.
fn new_file(home: &Path, path: &Path) -> Option<PathBuf> {
    let mut above = path.ancestors().skip(1);
    let (folder, id) = above.find_map(|p| Some((p, identity(p)?)))?;
    let rest = path.strip_prefix(folder).ok()?.to_str()?.to_lowercase();
    // The whole name: what stands above the folder that is there, and the rest.
    let mut all = copies(home);
    all.extend(["", "team/", "folders/"].map(String::from));
    let whole = all.iter().find(|f| identity(&home.join(f)) == Some(id))?;
    let whole = format!("{whole}{rest}");
    let one = whole
        .strip_prefix("folders/")
        .and_then(|f| f.strip_suffix(".json"));
    let database = DATABASE.iter().any(|start| whole.starts_with(start));
    (database || FILES.contains(&&*whole) || one.is_some_and(|f| !f.contains('/')))
        .then(|| home.join(whole))
}

/// The entry that every Claude session has under `PreToolUse`. It has no `if`, so it sees each edit, and a run of it
/// that fails stops the edit.
pub(crate) fn claude_hook(exe: &str) -> serde_json::Value {
    serde_json::json!({"matcher": CLAUDE_MATCHER, "hooks": [{
        "type": "command",
        "command": format!("{exe} hook rights"),
        "timeout": crate::queue::HOLD_HOOK_TIMEOUT_SECS,
        "onFailure": "block",
    }]})
}
