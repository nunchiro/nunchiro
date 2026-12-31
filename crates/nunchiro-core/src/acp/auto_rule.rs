//! The acts that need a card in Auto of an ACP agent: a push, a delete outside the usual, and a write outside the
//! session's folder. One decision for both ways an agent asks (`request`, `terminal`). A table of ordinary words, no
//! sandbox: what a script or a program does inside itself is not seen, nor `tar`, `dd`, `sed -i`, `curl -o`, `wget`.
//! A line that the reader of the outward check refuses is cut as text, without a look at quotes: it can ask too often.
use crate::api::CanonicalMode;
use crate::outward::{is_env_assignment, tokenize_statements};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Acquire};

const DEPTH: usize = 6;
// Lists of words, each between blanks (`one_of`).
const PATH_KEYS: &str = "path paths file files file_path filepath targetfile source destination from to target old_path new_path notebook_path";
const FOLDER_KEYS: &str = "cwd workdir working_directory workingdirectory";
/// Folders whose removal changes how git or an agent behaves. `queue::risk` keeps its own list: it also serves other agents.
const SETTINGS: &str = ".git .claude .codex .gemini .mcp.json";
const GIT_READS: &str = "status log diff show grep blame ls-files rev-parse";
/// Subcommands without one of the three acts. Any other word (an alias, a variable) is not known, so it asks.
const GIT_OTHERS: &str = "add am apply archive bisect branch cat-file check-ignore checkout cherry-pick commit config describe fetch for-each-ref format-patch fsck gc help init lfs ls-remote ls-tree merge merge-base mv notes pull rebase reflog remote reset restore revert rev-list shortlog sparse-checkout stash submodule switch symbolic-ref tag update-index version worktree";
const GIT_FLAGS: &str = "-p -P --paginate --no-pager --bare --no-replace-objects --no-lazy-fetch --no-optional-locks --no-advice --literal-pathspecs --glob-pathspecs --noglob-pathspecs --icase-pathspecs";
const GIT_VALUES: &str = "-C -c --git-dir --work-tree --namespace --exec-path --config-env";
const GIT_INFO: &str = "-v --version -h --help --html-path --man-path --info-path";
const GIT_FOLDERS: &str = "GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE";
/// Words that stand in front of a program.
const BEFORE: &str = "if then else elif do while until ! {";
/// Programs that start another one, each with its short options that take the next word; below the long ones.
const WRAPPERS: &str = "env:uCPS sudo:ugpCDRTUrth doas:uC xargs:adEIJLnPRSs nice:n nohup: time:of timeout:ks command: exec:a builtin:";
const WRAPPER_VALUES: &str = "--user --group --host --prompt --chdir --chroot --role --type --other-user --close-from --command-timeout --unset --signal --kill-after --adjustment --arg-file --delimiter --max-args --max-procs --max-chars --output --format";
const SHELLS: &str = "sh bash zsh dash eval";
const TABLE: &str =
    "cd pushd popd git find rm rmdir unlink shred trash mv cp ln install rsync mkdir touch tee";
fn one_of(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| w == word)
}

/// What the thread that reads the agent knows of its mode, between two passes of the core.
pub(super) struct Gate {
    /// The mode allows no file and no terminal now.
    pub(super) blocked: AtomicBool,
    /// The choice is Auto: a command of the core's terminal needs a card for the three acts.
    pub(super) auto: AtomicBool,
}
impl Gate {
    pub(super) fn new() -> Self {
        let (blocked, auto) = (AtomicBool::new(true), AtomicBool::new(false));
        Self { blocked, auto }
    }
}
impl super::Acp {
    /// Records whether Auto applies to this chat, independent of outside content stopping automatic answers.
    pub(crate) fn set_auto_rule(&mut self, on: bool) {
        self.modes.auto_rule = on;
    }
    fn full_access_now(&self) -> bool {
        self.spawned_with_skip
            || self.modes.now() == Some(CanonicalMode::FullAccess) && !self.mode_unmet()
    }
    /// The user's choice is Auto, or the core answers for this agent.
    pub(super) fn in_auto(&self) -> bool {
        !self.full_access_now() && (self.modes.answers || self.core_auto())
    }
    /// Whether the core's own terminal checks the three acts (keeps Auto across an outside mark).
    pub(super) fn terminal_in_auto(&self) -> bool {
        !self.full_access_now()
            && (self.modes.answers
                || self.modes.auto_rule && self.strict_allows_auto()
                || self.core_auto())
    }
    /// In Auto: the path or command that keeps a request from the core's own yes.
    pub(super) fn auto_hit(&self, method: &str, ask: &Value, kind: Option<&str>) -> Option<String> {
        match method {
            "terminal/create" if self.terminal_in_auto() => terminal(ask, self.client.root()),
            "session/request_permission" if self.in_auto() => {
                request(&ask["toolCall"], kind, self.client.root())
            }
            _ => None,
        }
    }
}
impl super::client::Reader {
    /// The core's terminal starts this command only after a card.
    pub(super) fn terminal_asks(&self, params: &Value) -> bool {
        crate::outward::acp_kind(params, self.home_lock).is_some()
            || self.gate.auto.load(Acquire) && terminal(params, &self.root).is_some()
    }
}
/// The text of the card with what decided, when it does not say it yet.
pub(super) fn shown(text: String, hit: Option<&str>) -> String {
    let hit = hit.map(super::flatten_card_segment);
    let new = hit.filter(|hit| !text.contains(hit.as_str()));
    new.map_or(text.clone(), |hit| format!("{text} — {hit}"))
}

/// The path or command of `session/request_permission` that needs a card, or none. `kind`: the call's, also from an earlier update.
pub(super) fn request(call: &Value, kind: Option<&str>, root: &Path) -> Option<String> {
    let raw = &call["rawInput"];
    let title = call["title"].as_str().unwrap_or_default();
    let changes = matches!(kind, Some("edit" | "delete" | "move"));
    let unclear = matches!(kind, None | Some("other"));
    let (mut runs, mut bad) = (vec![], false);
    super::collect_raw_commands(raw, 8, &mut runs, &mut bad);
    runs.retain(|words| !words.concat().trim().is_empty());
    let named = |key: &str| !raw[key].is_null();
    let program = "command cmd program executable".split(' ').any(named);
    bad |= raw.is_array() || raw["args"].get(0).is_some() && !program; // not clear what runs
    // A title is a text for people: it never stands for a command that is missing.
    bad |= runs.is_empty() && matches!(kind, None | Some("execute"));
    let titled = runs.is_empty() && unclear;
    runs.extend(titled.then(|| vec![title.into()]));
    let mut named = vec![];
    fields("", raw, DEPTH, &mut named);
    let place = Place::new(root);
    let folders = named.iter().filter(|(key, _)| one_of(FOLDER_KEYS, key));
    let start = Some(place.root.clone());
    let at = folders.fold(start, |at, (_, to)| place.go(&at, to));
    if changes || unclear {
        fields("", &call["locations"], DEPTH, &mut named);
    } else {
        named.clear();
    }
    let content = call["content"].as_array().into_iter().flatten();
    (content.filter(|c| c["type"] == "diff")).for_each(|c| fields("", c, DEPTH, &mut named));
    named.retain(|(key, _)| one_of(PATH_KEYS, key));
    if bad || changes && named.is_empty() {
        return Some(title.into());
    }
    let hit = |(_, p): &(String, String)| match kind {
        Some("edit") => place.outside_path(p, place.literal(&at, p)),
        _ => place.keeps(&at, p),
    };
    let run = |words: &Vec<String>| place.run(words, &mut at.clone());
    (named.iter().find_map(hit)).or_else(|| runs.iter().find_map(run))
}

/// The same for `terminal/create`, which starts one program with its arguments, no shell.
pub(super) fn terminal(params: &Value, root: &Path) -> Option<String> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = |key: &str| params[key].as_array().cloned().unwrap_or_default();
    let set = |e: &Value| format!("{}={}", text(&e["name"]), text(&e["value"]));
    let mut words: Vec<_> = list("env").iter().map(set).collect();
    words.push(text(&params["command"]));
    words.extend(list("args").iter().map(text));
    let place = Place::new(root);
    let start = Some(place.root.clone());
    let mut at = place.go(&start, params["cwd"].as_str().unwrap_or("."));
    place.command(&words, &mut at, DEPTH)
}

/// Each text of a request with the name of its field in small letters; a list has the name of its field.
fn fields(key: &str, v: &Value, depth: usize, found: &mut Vec<(String, String)>) {
    match v {
        Value::String(text) => found.push((key.to_ascii_lowercase(), text.clone())),
        Value::Array(list) if depth > 0 => {
            (list.iter()).for_each(|v| fields(key, v, depth - 1, found));
        }
        Value::Object(map) if depth > 0 => {
            (map.iter()).for_each(|(k, v)| fields(k, v, depth - 1, found));
        }
        _ => {}
    }
}

/// The program of the table that some words start, behind each wrapper. No name: what runs cannot be read.
#[derive(Default)]
struct Run {
    name: String,
    args: Vec<String>,
    env: Vec<String>,
    /// A wrapper changes the folder first.
    moved: bool,
}
impl Run {
    /// `exact`: a wrapper skips its own options and values. Else any word of the table behind it counts: a quote can cut a value.
    fn of(words: &[String], exact: bool) -> Option<Run> {
        let (mut env, mut loose, mut moved, mut more) = (vec![], false, false, false);
        let mut n = 0;
        while let Some(word) = words.get(n) {
            n += 1;
            let name = word.rsplit('/').next().unwrap_or_default();
            let takes = |w: &'static str| w.strip_prefix(name)?.strip_prefix(':');
            let wrapper = WRAPPERS.split(' ').find_map(takes);
            if is_env_assignment(word) {
                env.push(word.clone());
                loose = !exact;
            } else if let Some(takes) = wrapper {
                loose = !exact;
                more |= name == "xargs";
                let looks = |w: &String| w.starts_with('-') && w.contains(['v', 'V']);
                if name == "command" && words.get(n).is_some_and(looks) {
                    return None;
                }
                while let Some(word) = words.get(n).filter(|w| exact && w.starts_with('-')) {
                    n += 1;
                    let short = word.find(|c: char| takes.contains(c) && !word.starts_with("--"));
                    let short = short.map_or("", |i| &word[i..]);
                    if name == "env" && (word.starts_with("--s") || short.starts_with('S')) {
                        return Some(Run::default());
                    }
                    moved |= word.contains("--ch") || short.starts_with(['C', 'D', 'R']);
                    n += usize::from(one_of(WRAPPER_VALUES, word) || short.len() == 1);
                }
                n += usize::from(exact && name == "timeout");
            } else if one_of(TABLE, name) || one_of(SHELLS, name) {
                let mut args = words[n..].to_vec();
                // What xargs adds is not known here.
                args.extend(more.then(|| "$@".to_string()));
                return Some(Run {
                    name: name.into(),
                    args,
                    env,
                    moved,
                });
            } else if !loose && !one_of(BEFORE, word) {
                return None;
            }
        }
        None
    }
    /// The words that are no options.
    fn free(&self) -> Vec<String> {
        let end = self.args.iter().position(|w| w == "--");
        let (before, after) = self.args.split_at(end.unwrap_or(self.args.len()));
        let plain = before.iter().filter(|w| !w.starts_with('-') || *w == "-");
        plain.chain(after.iter().skip(1)).cloned().collect()
    }
    /// The words after `sh -c` or `eval`.
    fn script(&self) -> &[String] {
        let c = |w: &String| w.starts_with('-') && !w.starts_with("--") && w.contains('c');
        let dash = |w: &&String| w.starts_with('-');
        match self.args.iter().position(c) {
            _ if self.name == "eval" => &self.args,
            Some(n) => &self.args[n + self.args[n..].iter().take_while(dash).count()..],
            None => &[],
        }
    }
    /// The commands that `find` starts for what it finds.
    fn found(&self) -> impl Iterator<Item = &[String]> {
        let runs = |w: &str| matches!(w, "-exec" | "-execdir" | "-ok" | "-okdir");
        let at = self.args.iter().enumerate().filter(move |(_, w)| runs(w));
        at.map(|(n, _)| &self.args[n + 1..])
    }
}

type At = Option<PathBuf>;
struct Place {
    root: PathBuf,
}
impl Place {
    fn new(root: &Path) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.into());
        Self { root }
    }
    /// `path` read from `at` part by part, each link followed before a `..` after it. None when it is not written out, a
    /// link leads nowhere, or a `..` leaves a folder that is not there (a `cd` to it fails).
    fn go(&self, at: &At, path: &str) -> At {
        if path.contains('[') {
            return None;
        }
        self.literal(at, path)
    }
    /// Brackets in an edit path are literal, even when a shell would expand them.
    fn literal(&self, at: &At, path: &str) -> At {
        let built = |c: char| matches!(c, '*' | '?' | '{' | '$' | '`');
        if path.is_empty() || path == "-" || path.starts_with('~') || path.contains(built) {
            return None;
        }
        let mut now = match Path::new(path).is_absolute() {
            true => PathBuf::from("/"),
            false => at.clone()?,
        };
        for part in Path::new(path).components() {
            match part {
                Component::ParentDir if !now.is_dir() => return None,
                Component::ParentDir => {
                    now.pop();
                }
                Component::CurDir => {}
                part => {
                    now.push(part);
                    if now.is_symlink() {
                        now = now.canonicalize().ok()?;
                    }
                }
            }
        }
        Some(now)
    }
    fn holds(&self, at: &At) -> bool {
        let inside = |at: &PathBuf| at.starts_with(&self.root);
        !crate::queue::risk::broad(&self.root) && at.as_ref().is_some_and(inside)
    }
    /// The path itself when a write to it leaves the folder.
    fn outside(&self, at: &At, path: &str) -> Option<String> {
        self.outside_path(path, self.go(at, path))
    }
    fn outside_path(&self, path: &str, to: At) -> Option<String> {
        let nowhere = one_of("/dev/null /dev/stdout /dev/stderr /dev/tty", path);
        let shown = || to.as_ref().map_or(path.into(), |p| p.display().to_string());
        (!nowhere && !self.holds(&to)).then(shown)
    }
    /// The same for a delete, which also spares the whole folder and the settings of git and of agents.
    fn keeps(&self, at: &At, path: &str) -> Option<String> {
        self.outside(at, path).or_else(|| {
            let real = self.go(at, path)?;
            let within = real.strip_prefix(&self.root).ok()?;
            let settings = |c: Component| {
                let name = c.as_os_str().to_string_lossy().to_ascii_lowercase();
                one_of(SETTINGS, &name)
            };
            (within.as_os_str().is_empty() || within.components().any(settings))
                .then(|| real.display().to_string())
        })
    }
    /// A command of a request: one text is a shell line, more are a program with its arguments.
    fn run(&self, words: &[String], at: &mut At) -> Option<String> {
        if let [line] = words {
            return self.line(line, at, DEPTH);
        }
        let first = words.first()?;
        // Some agents put the first arguments beside the program. Signs of a shell there cannot be read with a list behind.
        if first.contains(|c: char| "$`;&|<>()'\"\\\n".contains(c)) {
            return Some(words.join(" "));
        }
        let start = first.split_whitespace().map(String::from);
        let words: Vec<_> = start.chain(words[1..].iter().cloned()).collect();
        self.command(&words, at, DEPTH)
    }
    /// A shell line.
    fn line(&self, text: &str, at: &mut At, depth: usize) -> Option<String> {
        if depth == 0 {
            return Some(text.into());
        }
        let text = without_quiet_redirects(text);
        let Some((statements, _)) = tokenize_statements(&text) else {
            return self.rough(&text, at);
        };
        for pipeline in statements {
            for words in &pipeline {
                if let Some(hit) = self.command(words, at, depth) {
                    return Some(hit);
                }
                // In a pipe the folder changes for that program alone.
                if pipeline.len() > 1 && words.first().is_some_and(|w| w == "cd") {
                    *at = None;
                }
            }
        }
        None
    }
    fn command(&self, words: &[String], at: &mut At, depth: usize) -> Option<String> {
        let run = Run::of(words, true)?;
        let shown = || Some(words.join(" "));
        if depth == 0 || run.name.is_empty() {
            return shown();
        }
        let mut there = at.clone().filter(|_| !run.moved);
        let free = run.free();
        let write = |w: &String| self.outside(&there, w);
        let delete = |w: &String| self.keeps(&there, w);
        // The target folder is part of the option.
        let joined = |w: &String| {
            let short = w.starts_with('-') && !w.starts_with("--");
            w.starts_with("--t") || short && w.split_once('t').is_some_and(|(_, to)| !to.is_empty())
        };
        match run.name.as_str() {
            "cd" | "pushd" | "popd" => {
                *at = free.first().and_then(|to| self.go(at, to));
                None
            }
            "rm" | "rmdir" | "unlink" | "shred" | "trash" => free.iter().find_map(delete),
            "mkdir" | "touch" | "tee" => free.iter().find_map(write),
            "cp" | "ln" | "install" | "mv" if run.args.iter().any(joined) => shown(),
            "cp" | "ln" | "install" => free[target(&run, free.len())..].iter().find_map(write),
            "mv" => {
                let to = target(&run, free.len());
                let from = if to == 0 { &free[..] } else { &free[..to] };
                (from.iter().find_map(delete)).or_else(|| free[to..].iter().find_map(write))
            }
            "rsync" => {
                let more = |w: &String| {
                    w.starts_with("--del") || w.starts_with("--remove") || w.contains(':')
                };
                (run.args.iter().any(more).then(shown).flatten())
                    .or_else(|| free.iter().find_map(write))
            }
            "find" if run.args.iter().any(|w| w == "-delete") => shown(),
            "find" => (run.found()).find_map(|w| self.command(w, &mut None, depth - 1)),
            "git" => self.git(&run, &there, true).then(shown).flatten(),
            "eval" => self.line(&run.script().join(" "), at, depth - 1),
            _ => (run.script().first()).and_then(|text| self.line(text, &mut there, depth - 1)),
        }
    }
    /// A line that cannot be read exactly: each piece with a word of the table in front, or a redirect out, needs a card.
    fn rough(&self, text: &str, at: &mut At) -> Option<String> {
        let text = text.replace("\\\n", " ");
        for piece in text.split([';', '&', '|', '(', ')', '`', '\n', '\r']) {
            let bare = |w: &str| w.replace(['"', '\'', '\\'], "");
            let words: Vec<_> = piece.split_whitespace().map(bare).collect();
            let out = |to: &str| {
                let to = to.trim_start_matches(['>', '!']).trim_start();
                let to = to.split([' ', '\t', '<', '>']).next().unwrap_or_default();
                // A quote that is open here hides the rest of the path.
                let open = ['"', '\''].iter().any(|q| to.matches(*q).count() % 2 == 1);
                open || to.contains("..") || self.outside(at, &bare(to)).is_some()
            };
            if self.names(&words, at) || piece.match_indices('>').any(|(n, _)| out(&piece[n..])) {
                return Some(piece.trim().into());
            }
            if let Some(run) = Run::of(&words, false).filter(|r| one_of("cd pushd popd", &r.name)) {
                // A bracket ends the change: once outside, it stays outside.
                let from = at.take();
                *at = (run.free().first())
                    .and_then(|to| self.go(&from, to).filter(|_| self.holds(&from)));
            }
        }
        None
    }
    /// Whether the words start a program of the table, also after `sh -c` anywhere.
    fn names(&self, words: &[String], at: &At) -> bool {
        let shell = |w: &String| one_of(SHELLS, w.rsplit('/').next().unwrap_or_default());
        let script = (words.iter().position(shell)).and_then(|n| Run::of(&words[n..], false));
        if script.is_some_and(|run| self.names(run.script(), at)) {
            return true;
        }
        Run::of(words, false).is_some_and(|run| match run.name.as_str() {
            "cd" | "pushd" | "popd" => false,
            "git" => self.git(&run, at, false),
            "find" if run.args.iter().any(|w| w == "-delete") => true,
            "find" => run.found().any(|w| self.names(w, at)),
            name => !one_of(SHELLS, name),
        })
    }
    /// `exact`: the words are read as a shell reads them, so a path in them can be judged.
    fn git(&self, run: &Run, at: &At, exact: bool) -> bool {
        let (mut at, mut away, mut n) = (at.clone(), false, 0);
        while let Some(word) = run.args.get(n).filter(|w| w.starts_with('-')) {
            n += 1;
            let (key, mut value) = match word.strip_prefix("-C") {
                Some(folder) => ("-C", folder),
                None => word.split_once('=').unwrap_or((word, "")),
            };
            if key == word && one_of(GIT_VALUES, key) {
                value = run.args.get(n).map_or("", String::as_str);
                n += 1;
            }
            match key {
                "-C" => at = self.go(&at, value),
                "--git-dir" | "--work-tree" => away |= self.outside(&at, value).is_some(),
                _ if one_of(GIT_INFO, key) => return false,
                _ if one_of(GIT_VALUES, key) || one_of(GIT_FLAGS, key) => {}
                _ => return true,
            }
        }
        away |= !self.holds(&at);
        for (name, value) in run.env.iter().filter_map(|set| set.split_once('=')) {
            away |= one_of(GIT_FOLDERS, name) && self.outside(&at, value).is_some();
        }
        let rest = run.args.get(n..).unwrap_or_default();
        let has = |x: &str| rest.iter().any(|w| w == x);
        let names = rest.iter().skip(1).filter(|w| !w.starts_with('-'));
        let deletes = |skip: usize| {
            !exact || (names.clone().skip(skip)).any(|w| self.keeps(&at, w).is_some())
        };
        let writes = !exact || (names.clone().skip(1)).any(|w| self.outside(&at, w).is_some());
        let next = rest.get(1).map_or("", String::as_str);
        match rest.first().map_or("", String::as_str) {
            "push" | "send-pack" => true,
            "" => !exact, // a backquote can hide the word
            "lfs" if next == "push" => true,
            sub if one_of(GIT_READS, sub) => false,
            _ if away => true,
            "clean" => !(exact && (has("-n") || has("--dry-run"))),
            "rm" => !has("--cached") && deletes(0),
            "worktree" if next == "remove" => deletes(1),
            "worktree" if matches!(next, "add" | "move") => writes,
            "clone" => writes,
            sub => !one_of(GIT_OTHERS, sub),
        }
    }
}
/// The first word that can be the target of `cp`, `mv`, `ln` or `install`: the last, or each when the options leave that open.
fn target(run: &Run, free: usize) -> usize {
    let near = run.args.len().saturating_sub(2);
    let option = |w: &String| w.starts_with('-');
    let folder = |w: &String| {
        let long = w.starts_with("--");
        long && (w[2..].starts_with(['t', 'd'])) || !long && option(w) && w.contains(['t', 'd'])
    };
    let open = run.args[near..].iter().any(option) || run.args.iter().any(folder);
    if open { 0 } else { free.saturating_sub(1) }
}
/// `text` without the redirects that write nothing: to `/dev/null`, `&1` and `&2`.
fn without_quiet_redirects(text: &str) -> String {
    let mut text = format!("{text} ");
    for op in [" 1>>", " 1>", " 2>>", " 2>", "&>>", "&>", ">>", ">"] {
        for to in ["/dev/null", " /dev/null", "&1", "&2"] {
            for end in [' ', '\n', ';', '|', '&', ')'] {
                text = text.replace(&format!("{op}{to}{end}"), &format!(" {end}"));
            }
        }
    }
    text
}

#[cfg(test)]
#[path = "auto_rule_tests.rs"]
mod tests;
