//! Plugins: one folder `$NUNCHIRO_HOME/plugins/<id>/` with a `plugin.toml` that adds panels, commands and settings
//! (docs/plugins.md). A plugin is one approval subject, `plugin:<id>`: the whole folder is hashed and approved once
//! through the widget permission sheet, and any change asks again. Each panel and command is a part,
//! `plugin__<id>__<part>`, whose proof carries a widget manifest built from that part and checked by the very rules a
//! `widget.toml` takes, so a part runs in the same sandbox as a script widget and a web panel is served as a web
//! widget. A plugin is off after it is made or copied in; on and approved, its parts run. Owner and window only.
use crate::api::{ChatReq, MachineReq, SessionReq};
use crate::{
    api::{Reply, Request, Response},
    approval, widgets,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// The approval name prefix of a plugin; `plugin:<id>` is the plugin, `plugin__<id>__<part>` one panel or command.
pub const PREFIX: &str = "plugin:";
pub const FOLDER: &str = "plugins";
pub const MANIFEST: &str = "plugin.toml";
/// Where `plugin.toml` points editors for completion and checks (taplo's `#:schema` line).
pub const SCHEMA_URL: &str =
    "https://raw.githubusercontent.com/nunchiro/nunchiro/main/docs/api/plugin.schema.json";
const STORE: &str = "plugins.json";
const MAX_BYTES: usize = 64 * 1024;
const MAX_PARTS: usize = 32;
const MAX_SKILLS: usize = 16;

/// `plugin.toml`. Unknown keys refuse the whole file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    /// The folder's name: a-z, 0-9, - and _ (up to 64).
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub about: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The Nunchiro versions the plugin is made for, as written; shown, not enforced yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nunchiro: Option<String>,
    /// Panels in the Widget library: a script that prints text or JSON, or a web page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panel: Vec<Panel>,
    /// Rows in the command palette.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<Command>,
    /// Values the user sets on the Plugins page; every run gets them as `settings`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setting: Vec<Setting>,
    /// Checks that may refuse a new session or replace a message an agent, a schedule or a token sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gate: Vec<Gate>,
    /// Keyboard shortcuts for its commands (`Meta+Shift+KeyH`: the window's own key names). A key the window or the
    /// user already holds stays theirs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keybinding: Vec<Keybinding>,
    /// Short items in the status bar; pressing one runs its command.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status: Vec<StatusItem>,
    /// Skills for new Claude sessions: each names `skills/<name>/`, whose SKILL.md alone reaches them (`skills.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill: Vec<Skill>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Skill {
    /// The folder under `skills/` and the `name` in its SKILL.md.
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Keybinding {
    /// One of this plugin's commands.
    pub command: String,
    pub key: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StatusItem {
    pub name: String,
    /// At most 24 characters.
    pub text: String,
    /// One of this plugin's commands, run when the item is pressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}
/// Shortcuts and status items a plugin may add, at most.
const MAX_KEYS: usize = 16;
const MAX_STATUS: usize = 2;
/// A shortcut as the window names keys: modifiers (Meta among them, so a typed key or a terminal's control key is
/// never taken), then one key code.
fn valid_key(key: &str) -> bool {
    let mut parts: Vec<&str> = key.split('+').collect();
    let Some(code) = parts.pop() else {
        return false;
    };
    const MODS: [&str; 4] = ["Control", "Alt", "Shift", "Meta"];
    // Meta always: without it a plugin could take Ctrl+C, Ctrl+D or Ctrl+Z from every terminal and agent, or a
    // character Alt types on some layouts.
    let mods_ok = parts.iter().all(|m| MODS.contains(m))
        && parts.iter().collect::<BTreeSet<_>>().len() == parts.len()
        && parts.contains(&"Meta");
    let one = |p: &str, rest: &str| {
        code.strip_prefix(p)
            .is_some_and(|c| c.len() == 1 && rest.contains(c))
    };
    let named = [
        "Comma",
        "Period",
        "Slash",
        "Semicolon",
        "Quote",
        "BracketLeft",
        "BracketRight",
        "Backslash",
        "Minus",
        "Equal",
        "Backquote",
        "Enter",
        "Space",
        "ArrowUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
    ];
    let function = code
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n));
    mods_ok
        && (one("Key", "ABCDEFGHIJKLMNOPQRSTUVWXYZ")
            || one("Digit", "0123456789")
            || named.contains(&code)
            || function)
}
/// A check run before an action: it answers `{"allow": true}`, `{"allow": false, "reason": "..."}` or, before a
/// message, `{"allow": true, "text": "..."}` to replace it. It can do nothing else.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub on: GateOn,
    /// argv, run from the plugin folder; 5 seconds at most.
    pub command: Vec<String>,
    /// What no answer, a crash or bad JSON means.
    #[serde(default)]
    pub on_error: OnError,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum GateOn {
    /// A new agent session is about to start (not a plain terminal, not a resumed conversation).
    #[serde(rename = "session.start.before")]
    SessionStart,
    /// A message an agent, a schedule or a token sends is about to be delivered; never what the owner types.
    #[serde(rename = "prompt.send.before")]
    PromptSend,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    #[default]
    Refuse,
    Allow,
}
/// A widget manifest inside the plugin (the fields of `widget.toml`), named so its plugin can hold several.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `script` or `web`.
    pub kind: String,
    /// A script panel's argv, run from the plugin folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// A web panel's HTML file in the plugin folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// argv, run from the plugin folder; never a shell string.
    pub command: Vec<String>,
    #[serde(default)]
    pub show: Show,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
}
/// Where a command's output goes: a note, a panel, or the focused agent's composer as a draft (never sent by itself).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    Note,
    Panel,
    Send,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The values of a `choice` setting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    Text,
    Number,
    Bool,
    /// `HH:MM`, 24-hour.
    Time,
    Choice,
}

/// A plugin id: a widget name with no `__` (it separates id and part) and no `_` at the end (`plugin__x___c` would
/// read as plugin `x`, part `_c`).
pub(crate) fn valid_id(id: &str) -> bool {
    approval::valid_name(id) && !id.contains("__") && !id.ends_with('_')
}
/// The widget name of one part, `plugin__<id>__<part>`: plain widget-name characters, so a panel is placed, framed
/// and stored in a layout like any widget (`widget:<name>`).
pub const PART_PREFIX: &str = "plugin__";
pub fn part_name(id: &str, part: &str) -> String {
    format!("{PART_PREFIX}{id}__{part}")
}
/// `plugin:<id>` (the plugin, as it is approved) or `plugin__<id>__<part>` (one part) split into id and part; `None`
/// for every other name.
pub(crate) fn split(name: &str) -> Option<(&str, Option<&str>)> {
    if let Some(id) = name.strip_prefix(PREFIX) {
        return (!id.contains('/')).then_some((id, None));
    }
    let (id, part) = name.strip_prefix(PART_PREFIX)?.split_once("__")?;
    Some((id, Some(part)))
}
fn shown(text: &str) -> bool {
    text.chars().all(crate::delivery::shown)
}

pub fn parse(text: &str, id: &str) -> Result<Plugin, String> {
    if text.len() > MAX_BYTES {
        return Err("plugin.toml is too large".into());
    }
    let p: Plugin =
        toml::from_str(text).map_err(|e| format!("invalid plugin.toml: {}", e.message()))?;
    if p.id != id {
        return Err(format!(
            "plugin.toml id {:?} is not its folder's name {id:?}",
            p.id
        ));
    }
    // `__` separates the id from a part in a part's widget name.
    if !valid_id(&p.id) {
        return Err(
            "invalid plugin id: use a-z, 0-9, - and _ (up to 64, not starting with - or _)".into(),
        );
    }
    for (field, text) in [("name", &p.name), ("version", &p.version)] {
        if text.trim().is_empty() {
            return Err(format!("plugin.toml needs a {field}"));
        }
    }
    let words = [&p.name, &p.version, &p.about]
        .into_iter()
        .chain(p.author.iter())
        .chain(p.panel.iter().filter_map(|x| x.title.as_ref()))
        .chain(p.command.iter().filter_map(|x| x.title.as_ref()))
        .chain(p.gate.iter().filter_map(|x| x.title.as_ref()))
        .chain(p.setting.iter().map(|s| &s.label));
    if words.into_iter().any(|t| !shown(t)) {
        return Err("plugin.toml text has a hidden, control or bidi character".into());
    }
    let parts: Vec<&str> = p
        .panel
        .iter()
        .map(|x| x.name.as_str())
        .chain(p.command.iter().map(|x| x.name.as_str()))
        .chain(p.gate.iter().map(|x| x.name.as_str()))
        .collect();
    if parts.len() > MAX_PARTS {
        return Err(format!(
            "a plugin has at most {MAX_PARTS} panels and commands"
        ));
    }
    let mut seen = BTreeSet::new();
    for name in &parts {
        if !approval::valid_name(name)
            || name.contains("__")
            || !approval::valid_name(&part_name(&p.id, name))
        {
            return Err(format!(
                "invalid part name {name:?}: use a-z, 0-9, - and _ (no __; id and name together up to 54)"
            ));
        }
        if !seen.insert(*name) {
            return Err(format!("two panels or commands are named {name:?}"));
        }
        part_manifest(&p, name)?;
    }
    let has_command = |c: &str| p.command.iter().any(|x| x.name == c);
    if p.keybinding.len() > MAX_KEYS || p.status.len() > MAX_STATUS {
        return Err(format!(
            "a plugin has at most {MAX_KEYS} shortcuts and {MAX_STATUS} status items"
        ));
    }
    let mut chords = BTreeSet::new();
    for k in &p.keybinding {
        if !has_command(&k.command) {
            return Err(format!("shortcut {}: no command {:?}", k.key, k.command));
        }
        if !valid_key(&k.key) || !chords.insert(k.key.as_str()) {
            return Err(format!(
                "shortcut {:?} is invalid or repeated: use modifiers with Meta among them, then one key, as Meta+Shift+KeyH",
                k.key
            ));
        }
    }
    let mut items = BTreeSet::new();
    for s in &p.status {
        if !approval::valid_name(&s.name) || !items.insert(s.name.as_str()) {
            return Err(format!("status item {:?} is invalid or repeated", s.name));
        }
        if s.text.is_empty() || s.text.chars().count() > 24 || !shown(&s.text) {
            return Err(format!(
                "status item {}: its text is 1 to 24 plain characters",
                s.name
            ));
        }
        if let Some(c) = &s.command
            && !has_command(c)
        {
            return Err(format!("status item {}: no command {c:?}", s.name));
        }
    }
    let mut skills = BTreeSet::new();
    for s in &p.skill {
        if !approval::valid_name(&s.name)
            || !skills.insert(s.name.as_str())
            || skills.len() > MAX_SKILLS
        {
            return Err(format!(
                "skill {:?} is invalid or repeated, or past {MAX_SKILLS} skills",
                s.name
            ));
        }
    }
    let mut keys = BTreeSet::new();
    for s in &p.setting {
        if !approval::valid_name(&s.key) || !keys.insert(s.key.as_str()) {
            return Err(format!("setting key {:?} is invalid or repeated", s.key));
        }
        if s.kind == SettingKind::Choice && s.choices.is_empty() {
            return Err(format!("choice setting {} needs choices", s.key));
        }
        if let Some(d) = &s.default {
            value(s, d).map_err(|e| format!("setting {} default: {e}", s.key))?;
        }
    }
    Ok(p)
}

/// A setting value checked against its type.
fn value(s: &Setting, v: &Value) -> Result<(), String> {
    let ok = match s.kind {
        SettingKind::Text => v.as_str().is_some_and(|t| t.len() <= 1000 && shown(t)),
        SettingKind::Number => v.is_number(),
        SettingKind::Bool => v.is_boolean(),
        SettingKind::Time => v.as_str().is_some_and(|t| {
            let b = t.as_bytes();
            b.len() == 5
                && b[2] == b':'
                && t[..2].parse::<u8>().is_ok_and(|h| h < 24)
                && t[3..].parse::<u8>().is_ok_and(|m| m < 60)
        }),
        SettingKind::Choice => v.as_str().is_some_and(|t| s.choices.iter().any(|c| c == t)),
    };
    ok.then_some(())
        .ok_or_else(|| format!("not a {:?} value", s.kind).to_lowercase())
}

/// The widget manifest of one part, built as a `widget.toml` and parsed by its rules (folder-only paths, argv only,
/// hosts, read paths, hidden characters).
pub(crate) fn part_manifest(p: &Plugin, part: &str) -> Result<approval::Manifest, String> {
    let mut t = toml::Table::new();
    t.insert("version".into(), 1.into());
    t.insert(
        "permissions".into(),
        toml::Value::Array(vec!["read".into()]),
    );
    if let Some(a) = &p.author {
        t.insert("author".into(), a.clone().into());
    }
    let strings = |v: &[String]| toml::Value::Array(v.iter().map(|s| s.clone().into()).collect());
    if let Some(x) = p.panel.iter().find(|x| x.name == part) {
        t.insert("kind".into(), x.kind.clone().into());
        if let Some(c) = &x.command {
            t.insert("command".into(), strings(c));
        }
        if let Some(e) = &x.entry {
            t.insert("entry".into(), e.clone().into());
        }
        if let Some(i) = x.interval_secs {
            t.insert("interval".into(), (i.min(i64::MAX as u64) as i64).into());
        }
        t.insert("network".into(), strings(&x.network));
        if !x.read.is_empty() {
            t.insert("read".into(), strings(&x.read));
        }
    } else if let Some((command, network, read)) = p
        .command
        .iter()
        .find(|x| x.name == part)
        .map(|x| (&x.command, &x.network, &x.read))
        .or_else(|| {
            p.gate
                .iter()
                .find(|x| x.name == part)
                .map(|x| (&x.command, &x.network, &x.read))
        })
    {
        // A command and a check are both a script run on request.
        t.insert("kind".into(), "script".into());
        t.insert("command".into(), strings(command));
        t.insert("network".into(), strings(network));
        if !read.is_empty() {
            t.insert("read".into(), strings(read));
        }
    } else {
        return Err(format!(
            "plugin {} has no panel, command or check {part}",
            p.id
        ));
    }
    let text = toml::to_string(&t).map_err(|e| e.to_string())?;
    approval::parse_manifest(&text)
        .map_err(|e| format!("{part}: {}", e.replace("widget folder", "plugin folder")))
}

/// One part as the permission sheet lists it: what it is and exactly what it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Part {
    pub name: String,
    pub title: String,
    /// `panel`, `command` or `check`.
    pub kind: String,
    /// The argv, or a web panel's entry file as its one word.
    pub runs: Vec<String>,
    /// The hosts it may reach and the folders it may read beyond its project, as the runner gets them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<String>,
    /// A panel's seconds between runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_secs: Option<u64>,
    /// A command whose output goes into the focused agent's message box (`show = "send"`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writes_draft: bool,
    /// A check: before what it runs (it can stop a new session, or read and replace every message agents, schedules
    /// and tokens send) and what no answer within 5 s means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_on: Option<GateOn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_error: Option<OnError>,
}
/// A plugin with a check keeps the rule from before access: any change asks again, because a check reads (and can
/// replace) every message agents, schedules and tokens send, so a changed script must not run unreviewed.
pub(crate) fn hash_only(p: &Plugin) -> bool {
    !p.gate.is_empty() || !p.skill.is_empty()
}
/// What a plugin can reach, one line each, as its approval records it: its author, every part with its command line
/// (and a panel's interval), and each host, folder, message box, action and failure rule a part has. A change that
/// adds a line asks for approval again and the sheet lists it; a change to its scripts or texts alone stays approved
/// (Orca re-asks only for added access: docs/plugins.md), unless the plugin has a check (`hash_only`).
pub(crate) fn access(p: &Plugin) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for part in parts(p) {
        let at = format!("{} {}", part.kind, part.name);
        out.extend(part.network.iter().map(|h| format!("{at} reaches {h}")));
        out.extend(part.read.iter().map(|r| format!("{at} reads {r}")));
        if part.writes_draft {
            out.insert(format!("{at} writes into the message box"));
        }
        let word = |v: serde_json::Value| v.as_str().unwrap_or_default().to_string();
        if let Some(on) = part.check_on {
            out.insert(format!(
                "{at} runs on {}",
                word(serde_json::to_value(on).unwrap_or_default())
            ));
        }
        if let Some(e) = part.on_error {
            out.insert(format!(
                "{at} when it fails {}",
                word(serde_json::to_value(e).unwrap_or_default())
            ));
        }
        if let Some(secs) = part.interval_secs {
            out.insert(format!("{at} runs every {secs} s"));
        }
        out.insert(format!("{at} runs {:?}", part.runs));
        out.insert(at);
    }
    for panel in &p.panel {
        out.insert(format!("panel {} is a {} panel", panel.name, panel.kind));
    }
    for k in &p.keybinding {
        out.insert(format!("command {} on key {}", k.command, k.key));
    }
    for item in &p.status {
        out.insert(format!("status item {}", item.name));
        out.insert(format!("status item {} shows {:?}", item.name, item.text));
        if let Some(c) = &item.command {
            out.insert(format!("status item {} runs command {c}", item.name));
        }
    }
    for s in &p.skill {
        out.insert(format!("skill {} instructs Claude sessions", s.name));
    }
    if let Some(a) = &p.author {
        out.insert(format!("author {a}"));
    }
    out
}
pub(crate) fn parts(p: &Plugin) -> Vec<Part> {
    let part = |name: &String,
                title: &Option<String>,
                kind: &str,
                runs: Vec<String>,
                writes_draft: bool| {
        let m = part_manifest(p, name).ok();
        Part {
            name: name.clone(),
            title: title.clone().unwrap_or_else(|| name.clone()),
            kind: kind.into(),
            runs,
            network: m.as_ref().map(|m| m.network.clone()).unwrap_or_default(),
            read: m.as_ref().map(|m| m.read.clone()).unwrap_or_default(),
            interval_secs: m.and_then(|m| m.interval_secs),
            writes_draft,
            check_on: None,
            on_error: None,
        }
    };
    let panels = p.panel.iter().map(|x| {
        let runs = x
            .command
            .clone()
            .unwrap_or_else(|| x.entry.iter().cloned().collect());
        part(&x.name, &x.title, "panel", runs, false)
    });
    let commands = p.command.iter().map(|x| {
        part(
            &x.name,
            &x.title,
            "command",
            x.command.clone(),
            x.show == Show::Send,
        )
    });
    let gates = p.gate.iter().map(|x| Part {
        check_on: Some(x.on),
        on_error: Some(x.on_error),
        ..part(&x.name, &x.title, "check", x.command.clone(), false)
    });
    panels.chain(commands).chain(gates).collect()
}

/// What the permission sheet shows for the whole plugin: every host and read path any part may use.
pub(crate) fn summary(p: &Plugin) -> approval::Manifest {
    let mut network = vec![];
    let mut read = vec![];
    for m in p
        .panel
        .iter()
        .map(|x| &x.name)
        .chain(p.command.iter().map(|x| &x.name))
        .chain(p.gate.iter().map(|x| &x.name))
    {
        if let Ok(m) = part_manifest(p, m) {
            network.extend(m.network);
            read.extend(m.read);
        }
    }
    network.sort();
    network.dedup();
    read.sort();
    read.dedup();
    approval::Manifest {
        kind: "plugin".into(),
        author: p
            .author
            .clone()
            .filter(|a| !a.trim().is_empty())
            .unwrap_or_else(|| "unknown".into()),
        command: vec![],
        entry: String::new(),
        interval_secs: None,
        permissions: vec![approval::Level::Read],
        network,
        act: None,
        read,
        page: None,
    }
}

/// `plugins.json`: which plugins are on and their setting values. Written by the core alone; turning a plugin on
/// still needs its approval to run anything, so this file is not a trust boundary.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    on: BTreeSet<String>,
    #[serde(default)]
    settings: BTreeMap<String, BTreeMap<String, Value>>,
    /// The plugins installed from a catalogue: the commit and the catalogue's origin, for its kill list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    installed: BTreeMap<String, Installed>,
    /// Plugins that were on when their catalogue's kill list turned them off: a check of theirs that fails closed
    /// keeps refusing.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    turned_off: BTreeSet<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Installed {
    pub commit: String,
    pub origin: String,
}
/// Records where an install from a catalogue came from (`plugins_online.rs`), for its kill list.
pub(crate) fn record_install(home: &Path, id: &str, at: Installed) -> Result<(), String> {
    change(home, |store| {
        store.installed.insert(id.into(), at);
    })
}
/// Every catalogue a plugin was installed from, with the plugins and commits from it.
pub(crate) fn installed(home: &Path) -> BTreeMap<String, Installed> {
    load(home).installed
}
/// Why the catalogue it came from blocks this plugin (its kill list); `None` when it is not on the list.
pub(crate) fn blocked(home: &Path, id: &str) -> Option<String> {
    let at = load(home).installed.remove(id)?;
    crate::plugins_online::killed(home, &at.origin, id, &at.commit)
}
fn load(home: &Path) -> Store {
    fs::read(home.join(STORE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
/// One change of plugins.json at a time: two switches at once never lose one.
fn change<T>(home: &Path, f: impl FnOnce(&mut Store) -> T) -> Result<T, String> {
    static STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = STORE_LOCK.lock().map_err(|_| "plugins unavailable")?;
    let mut store = load(home);
    let out = f(&mut store);
    save(home, &store)?;
    Ok(out)
}
fn save(home: &Path, store: &Store) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    crate::store::atomic_write(&home.join(STORE), &bytes)
}
/// Switches off a plugin its catalogue's kill list names, remembering that it was on.
pub(crate) fn turn_off_blocked(home: &Path, id: &str) -> Result<(), String> {
    change(home, |store| {
        if store.on.remove(id) {
            store.turned_off.insert(id.into());
        }
    })
}
/// Switches a plugin off (an install from the catalogue).
pub(crate) fn turn_off(home: &Path, id: &str) -> Result<(), String> {
    change(home, |store| {
        store.on.remove(id);
    })
}
/// A part's plugin is on (the switch on the Plugins page); its approval is checked separately.
pub(crate) fn on(home: &Path, name: &str) -> Result<(), String> {
    crate::plugins_online::refresh_if_stale(home);
    match split(name) {
        Some((id, _)) if !load(home).on.contains(id) => Err(format!("plugin {id} is off")),
        Some((id, _)) => match blocked(home, id) {
            Some(why) => Err(format!("plugin {id} is blocked by its catalogue: {why}")),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}
/// The values a run gets: the stored ones, else the defaults.
fn values(home: &Path, p: &Plugin) -> BTreeMap<String, Value> {
    let stored = load(home).settings.remove(&p.id).unwrap_or_default();
    p.setting
        .iter()
        .filter_map(|s| {
            let v = stored
                .get(&s.key)
                .filter(|v| value(s, v).is_ok())
                .or(s.default.as_ref());
            v.map(|v| (s.key.clone(), v.clone()))
        })
        .collect()
}
/// The JSON a part reads from `$NUNCHIRO_CONTEXT`: the widget context plus which part runs and the settings.
pub(crate) fn input(
    home: &Path,
    proof: &approval::Proof,
    context: &widgets::Context,
    extra: Option<&Value>,
) -> Result<Vec<u8>, String> {
    let (id, part) = split(proof.name()).ok_or("not a plugin part")?;
    let p = approved(proof).ok_or("missing plugin.toml")?;
    let mut v = serde_json::to_value(context).map_err(|e| e.to_string())?;
    let event = if p.panel.iter().any(|x| Some(x.name.as_str()) == part) {
        "panel"
    } else {
        "command"
    };
    v["event"] = event.into();
    v["plugin"] = id.into();
    v["part"] = part.unwrap_or_default().into();
    v["settings"] = serde_json::to_value(values(home, &p)).map_err(|e| e.to_string())?;
    // A check's event (`session.start.before`, `prompt.send.before`) and what it is about.
    for (k, x) in extra.and_then(Value::as_object).into_iter().flatten() {
        v[k] = x.clone();
    }
    serde_json::to_vec(&v).map_err(|e| e.to_string())
}

/// The manifest a proof carries: the bytes the approval hashed, never a second read of the folder.
fn approved(proof: &approval::Proof) -> Option<Plugin> {
    let (id, _) = split(proof.name())?;
    let text = proof.files().iter().find(|f| f.path() == MANIFEST)?.bytes();
    parse(&String::from_utf8_lossy(text), id).ok()
}

fn dir(home: &Path) -> PathBuf {
    home.join(FOLDER)
}
fn read(home: &Path, id: &str) -> Result<Plugin, String> {
    if !approval::valid_name(id) {
        return Err("invalid plugin id".into());
    }
    let path = dir(home).join(id).join(MANIFEST);
    let text = fs::read_to_string(&path).map_err(|e| format!("plugin {id}: {e}"))?;
    parse(&text, id)
}
/// The plugin ids on disk, sorted; none when the folder is a link.
pub fn ids(home: &Path) -> Vec<String> {
    let dir = dir(home);
    if dir
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return vec![];
    }
    let mut ids: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    ids.sort();
    ids
}

/// One row of the Plugins page.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Listed {
    pub id: String,
    pub on: bool,
    /// Absent when the folder or its manifest cannot be read (`error` says why).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<approval::State>,
    /// Changed since its approval but asking for nothing new (`approval::View::updated`): still approved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub updated: bool,
    /// Why the catalogue it came from blocks it (its kill list): it is off and cannot be turned on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<Plugin>,
    /// The current value of each setting (stored, else the default).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The setting that is off and stops this plugin's parts (`script_widgets` or `web_widgets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    /// Its checks that got no time in an action's budget since the core started (the action went by `on_error`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped: u64,
}
fn is_zero(n: &u64) -> bool {
    *n == 0
}
pub fn list(home: &Path, script_on: bool, web_on: bool) -> Vec<Listed> {
    crate::plugins_online::refresh_if_stale(home);
    let store = load(home);
    ids(home)
        .into_iter()
        .map(|id| {
            let why = blocked(home, &id);
            let on = store.on.contains(&id) && why.is_none(); // a blocked plugin runs nothing
            let name = format!("{PREFIX}{id}");
            let parsed = approval::status(home, &name)
                .and_then(|v| Ok((v.state, v.updated, parse(&v.manifest_text, &id)?)));
            match parsed {
                Ok((state, updated, p)) => {
                    let scripts =
                        p.command.len() + p.panel.iter().filter(|x| x.kind == "script").count();
                    let needs = if scripts > 0 && !script_on {
                        Some("script_widgets".into())
                    } else if p.panel.iter().any(|x| x.kind == "web") && !web_on {
                        Some("web_widgets".into())
                    } else {
                        None
                    };
                    let skipped = skipped()
                        .lock()
                        .ok()
                        .and_then(|n| n.get(&(home.to_path_buf(), id.clone())).copied())
                        .unwrap_or(0);
                    Listed {
                        values: values(home, &p),
                        id,
                        on,
                        state: Some(state),
                        updated,
                        blocked: why.clone(),
                        plugin: Some(p),
                        error: None,
                        needs,
                        skipped,
                    }
                }
                Err(e) => Listed {
                    id,
                    on,
                    state: None,
                    updated: false,
                    blocked: why.clone(),
                    plugin: None,
                    values: BTreeMap::new(),
                    error: Some(e),
                    needs: None,
                    skipped: 0,
                },
            }
        })
        .collect()
}

/// The panels of plugins that are on, as Widget library rows (`plugin__<id>__<panel>`).
pub(crate) fn panels(home: &Path) -> Vec<widgets::Listed> {
    let store = load(home);
    let mut rows = vec![];
    for id in ids(home).into_iter().filter(|id| store.on.contains(id)) {
        let name = format!("{PREFIX}{id}");
        let Ok(view) = approval::status(home, &name) else {
            continue;
        };
        let Ok(p) = parse(&view.manifest_text, &id) else {
            continue;
        };
        for x in &p.panel {
            rows.push(widgets::Listed {
                name: part_name(&id, &x.name),
                state: Some(view.state),
                kind: Some(x.kind.clone()),
                author: Some(view.manifest.author.clone()),
                interval_secs: x.interval_secs,
                error: None,
                act: None,
                title: Some(x.title.clone().unwrap_or_else(|| x.name.clone())),
                plugin: Some(p.name.clone()),
            });
        }
    }
    rows
}

/// Command runs by (home, part name): `None` while it runs, then its result until the window reads it.
type Runs = BTreeMap<(PathBuf, String), Option<widgets::Run>>;
fn runs() -> &'static std::sync::Mutex<Runs> {
    static RUNS: std::sync::OnceLock<std::sync::Mutex<Runs>> = std::sync::OnceLock::new();
    RUNS.get_or_init(Default::default)
}

/// A draft for the composer is checked as a widget's act text is (no hidden, bidi or control character, no line
/// that starts a slash or shell command), line by line, and capped; otherwise the run says why and gives no text.
const MAX_DRAFT: usize = 4000;
fn drafted(mut run: widgets::Run, show: Show) -> widgets::Run {
    if show != Show::Send {
        return run;
    }
    let text = match &run.output {
        Some(widgets::Output::Text { text } | widgets::Output::Json { text }) => {
            text.trim_end().to_string()
        }
        None => return run,
    };
    let checked = if text.chars().count() > MAX_DRAFT {
        Err(format!(
            "output over {MAX_DRAFT} characters; nothing put in the message box"
        ))
    } else {
        crate::widgets::act::check_visible(&text).and_then(|()| {
            text.lines()
                .filter(|l| !l.trim().is_empty())
                .try_for_each(crate::widgets::web::check_text)
        })
    };
    if let Err(e) = checked {
        run.output = None;
        run.error = Some(
            e.replace("act text", "output")
                .replace("nothing sent", "nothing put in the message box"),
        );
    }
    run
}

/// What the window and the CLI ask of plugins (owner and window only).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    List,
    /// Turns a plugin on or off; on runs nothing until it is approved.
    Set {
        id: String,
        on: bool,
    },
    /// Sets one setting; a value of the wrong type is refused.
    Setting {
        id: String,
        key: String,
        value: Value,
    },
    /// Runs one command now for the project of `session` (none = no project).
    Run {
        id: String,
        command: String,
        #[serde(default)]
        session: Option<String>,
        /// Asks for the result of the run started before (the answer to the first ask said `running`).
        #[serde(default)]
        poll: bool,
    },
    /// Moves the folder to `plugins/.removed/`, so a removal can be undone by moving it back.
    Remove {
        id: String,
    },
    /// The catalogue's plugins (`plugins_online.rs`); the network, so off every lock.
    Catalog,
    /// Installs or updates a plugin from the catalogue: off and not approved until the owner reviews it.
    Install {
        id: String,
    },
}

/// Dispatch for `Request::Plugin` (server.rs and http/answer.rs, after their owner checks); runs after the lock.
pub(crate) fn handle(
    home: &Path,
    mut sessions: std::sync::MutexGuard<'_, crate::sessions::Sessions>,
    request: Request,
) -> Response {
    let Request::Plugin { action } = request else {
        return Err("not a plugin request".into());
    };
    let (script_on, web_on) = (sessions.script_widgets(), sessions.web_widgets());
    let all = match &action {
        Action::Run { .. } => match sessions.handle(Request::Session(SessionReq::Snapshot))? {
            Reply::Snapshot { sessions, .. } => sessions,
            _ => return Err("unexpected snapshot reply".into()),
        },
        _ => vec![],
    };
    drop(sessions);
    let listed = |home: &Path| {
        Ok(Reply::Plugins {
            plugins: list(home, script_on, web_on),
        })
    };
    match action {
        Action::List => listed(home),
        Action::Catalog => crate::plugins_online::Catalog::new(home)
            .entries()
            .map(|catalog| Reply::PluginCatalog { catalog }),
        Action::Install { id } => {
            crate::plugins_online::Catalog::new(home).install(&id)?;
            listed(home)
        }
        Action::Set { id, on } => {
            read(home, &id)?;
            if on && let Some(why) = blocked(home, &id) {
                return Err(format!("plugin {id} is blocked by its catalogue: {why}"));
            }
            let off = !on;
            // Saved first, so no new run starts between the stop and the switch.
            change(home, |store| {
                store.turned_off.remove(&id);
                if on {
                    store.on.insert(id.clone());
                } else {
                    store.on.remove(&id);
                }
            })?;
            if off {
                crate::sandbox::stop_subjects(home, &part_name(&id, "")); // a part still running stops now
            }
            listed(home)
        }
        Action::Setting { id, key, value: v } => {
            let p = read(home, &id)?;
            let s = p
                .setting
                .iter()
                .find(|s| s.key == key)
                .ok_or_else(|| format!("plugin {id} has no setting {key}"))?;
            value(s, &v)?;
            change(home, |store| {
                store.settings.entry(id).or_default().insert(key, v);
            })?;
            listed(home)
        }
        Action::Run {
            id,
            command,
            session,
            poll,
        } => {
            let p = read(home, &id)?;
            let c = p
                .command
                .iter()
                .find(|c| c.name == command)
                .ok_or_else(|| format!("plugin {id} has no command {command}"))?;
            let name = part_name(&id, &command);
            // Where the output goes, as the approved manifest says (a later edit asks again before it counts).
            let show = approval::check(home, &name)
                .ok()
                .and_then(|proof| approved(&proof))
                .and_then(|p| p.command.into_iter().find(|c| c.name == command))
                .map_or(c.show, |c| c.show);
            let key = (home.to_path_buf(), name.clone());
            let pending = |name: &str| widgets::Run {
                name: name.into(),
                project: None,
                ran_at_ms: 0,
                interval_secs: 0,
                running: true,
                output: None,
                error: None,
            };
            {
                let mut runs = runs().lock().map_err(|_| "plugin runs unavailable")?;
                match (poll, runs.get(&key)) {
                    (_, Some(None)) => {
                        return Ok(Reply::PluginRun {
                            run: pending(&name),
                            show,
                        });
                    }
                    (true, Some(Some(_))) => {
                        let run = runs.remove(&key).flatten().expect("a finished run");
                        return Ok(Reply::PluginRun { run, show });
                    }
                    (true, None) => return Err(format!("no run of {command} to read")),
                    (false, _) => {
                        runs.insert(key.clone(), None);
                    }
                }
            }
            // The window serves its frames one at a time: answer within ANSWER, and let a longer run finish in the
            // background for the window's next ask (`poll`), as `widget_run` does.
            let config = widgets::Config::core(script_on)?;
            let project = widgets::project(&all, session.as_deref())?;
            let (send, receive) = std::sync::mpsc::channel();
            let (home_, name_, context) =
                (home.to_path_buf(), name.clone(), widgets::context(&all));
            std::thread::spawn(move || {
                let run = widgets::run_now(&home_, &config, &name_, project, &context)
                    .map(|run| drafted(run, show))
                    .unwrap_or_else(|e| widgets::Run {
                        error: Some(e),
                        running: false,
                        ..pending(&name_)
                    });
                if let Ok(mut runs) = runs().lock() {
                    runs.insert((home_, name_), Some(run.clone()));
                }
                let _ = send.send(());
            });
            match receive.recv_timeout(std::time::Duration::from_millis(250)) {
                Ok(()) => {
                    let run = runs()
                        .lock()
                        .map_err(|_| "plugin runs unavailable")?
                        .remove(&key)
                        .flatten()
                        .ok_or("the run was read twice")?;
                    Ok(Reply::PluginRun { run, show })
                }
                Err(_) => Ok(Reply::PluginRun {
                    run: pending(&name),
                    show,
                }),
            }
        }
        Action::Remove { id } => {
            if !approval::valid_name(&id) {
                return Err("invalid plugin id".into());
            }
            set_aside(home, &id)?;
            change(home, |store| {
                store.on.remove(&id);
                store.settings.remove(&id);
                store.installed.remove(&id);
                store.turned_off.remove(&id);
            })?;
            // Its approval goes with it: the same folder moved back asks again.
            approval::forget_plugin(home, &id)?;
            listed(home)
        }
    }
}

/// Moves `plugins/<id>` to `plugins/.removed/` (moving it back undoes it) and stops its runs: Remove, and an
/// update from the catalogue before the new folder goes in.
pub(crate) fn set_aside(home: &Path, id: &str) -> Result<(), String> {
    let from = dir(home).join(id);
    if !from.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(format!("no plugin {id}"));
    }
    let removed = dir(home).join(".removed");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&removed)
        .map_err(|e| e.to_string())?;
    // Two set aside in one millisecond (an update right after another) get their own names.
    let at = crate::queue::now_ms();
    let to = (0..)
        .map(|n| match n {
            0 => removed.join(format!("{id}-{at}")),
            n => removed.join(format!("{id}-{at}-{n}")),
        })
        .find(|p| p.symlink_metadata().is_err())
        .unwrap_or_default();
    fs::rename(&from, to).map_err(|e| e.to_string())?;
    crate::sandbox::stop_subjects(home, &part_name(id, ""));
    // Its parts' caches go with it (an update starts clean, as when they sat in its folder).
    let cache = home.join(crate::sandbox::CACHES).join("plugins").join(id);
    if !crate::sandbox::linked(home, &cache) {
        let _ = fs::remove_dir_all(cache);
    }
    Ok(())
}

/// One part's result in `plugin check`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tried {
    pub part: String,
    /// What the part printed, or why it did not run.
    pub result: Result<String, String>,
}
/// `nunchiro plugin check <id>`: the manifest by the core's rules, then each script part once in the widget sandbox
/// on the sample input (no sessions, the current settings), before and without any approval, so with no network and
/// no declared reads, and only while script widgets are on. A web panel is only
/// checked (its entry is in the folder). Runs nothing in a session and changes no approval.
pub fn trial(home: &Path, id: &str) -> Result<(Plugin, Vec<Tried>), String> {
    let p = read(home, id)?;
    let enabled = script_widgets(home);
    let config = widgets::Config::core(enabled)?;
    let mut tried = vec![];
    for (part, script) in p
        .panel
        .iter()
        .map(|x| (&x.name, x.kind == "script"))
        .chain(p.command.iter().map(|x| (&x.name, true)))
        .chain(p.gate.iter().map(|x| (&x.name, true)))
    {
        let gate = p.gate.iter().find(|g| &g.name == part);
        let name = part_name(id, part);
        let result = match approval::trial(home, &name) {
            Err(e) => Err(e),
            Ok(proof) if !script => proof
                .files()
                .iter()
                .any(|f| f.path() == proof.manifest().entry)
                .then(|| format!("web page {}", proof.manifest().entry))
                .ok_or_else(|| format!("entry {} is missing", proof.manifest().entry)),
            // No boundary (PATH is searched either way), but the sandbox's python3 is a stub that fails there.
            Ok(proof) if script && proof.argv().first().is_some_and(|a| !a.contains('/')) => {
                Err(format!(
                    "program {:?} is a bare name; write its full path, as /bin/sh or /opt/homebrew/bin/{0} (the sandbox's {0} may be a stub that fails)",
                    proof.argv()[0]
                ))
            }
            Ok(_) if !enabled => {
                Ok("checked, not run: script widgets are off (Settings > Layout)".into())
            }
            Ok(proof) => {
                let sample = gate.map(|g| sample_event(g.on));
                widgets::execute(
                    home,
                    &config,
                    &proof,
                    None,
                    &widgets::Context::default(),
                    sample.as_ref(),
                    None,
                )
                .map(|o| match o {
                    widgets::Output::Text { text } | widgets::Output::Json { text } => text,
                })
                .and_then(|text| match gate {
                    None => Ok(text),
                    // A check must answer in the one shape the core reads.
                    Some(_) => match answer(&text) {
                        Some(Answer { allow: true, .. }) => Ok("allowed the sample".into()),
                        Some(Answer { reason, .. }) => Ok(format!(
                            "refused the sample: {}",
                            reason.unwrap_or_default()
                        )),
                        None => Err(format!(
                            "answered {:?}, not {{\"allow\": true|false, \"reason\": \"...\"}}",
                            text.trim()
                        )),
                    },
                })
            }
        };
        tried.push(Tried {
            part: part.clone(),
            result,
        });
    }
    Ok((p, tried))
}

/// The input `plugin check` gives a check: a made-up start or message, so it runs nothing real.
fn sample_event(on: GateOn) -> Value {
    match on {
        GateOn::SessionStart => {
            serde_json::json!({"event": "session.start.before", "asker": "agent",
            "start": {"kind": "claude", "project": "/tmp/sample-project", "worktree": false, "label": "sample"}})
        }
        GateOn::PromptSend => serde_json::json!({"event": "prompt.send.before", "asker": "agent",
            "to": "sample", "text": "A sample message."}),
    }
}

/// A check's answer, read from what it printed.
#[derive(Debug, Deserialize)]
struct Answer {
    allow: bool,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    text: Option<String>,
}
fn answer(printed: &str) -> Option<Answer> {
    serde_json::from_str(printed.trim()).ok()
}

/// Who asks for a start or a send, as a check reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Asker {
    Owner,
    Agent,
    Schedule,
    Token,
    Trigger,
}
/// A replaced message is cut to this many bytes.
const MAX_TEXT: usize = 16 * 1024;

/// Runs the checks for `on` of every plugin that is on and approved as it is now: plugins in id order, checks in
/// manifest order; the first refusal ends it. `Ok(Some(text))` replaces a message. No plugin on with such a check
/// spawns nothing. A check needs the `script_widgets` setting, as every script part does.
fn gates(
    home: &Path,
    on: GateOn,
    event: Value,
) -> Result<Option<(String, String)>, (String, String)> {
    let store = load(home);
    let enabled = script_widgets(home);
    // A check its catalogue blocks is never run; one that fails closed (`on_error = "refuse"`) keeps failing closed,
    // so a blocked guard never lets through what it stopped.
    if enabled {
        for id in ids(home) {
            // Only a check that was deciding: approved, and on when its catalogue blocked it.
            let was_deciding = (store.on.contains(&id) || store.turned_off.contains(&id))
                && approval::check(home, &format!("{PREFIX}{id}")).is_ok();
            let Some(why) = blocked(home, &id).filter(|_| was_deciding) else {
                continue;
            };
            if let Ok(p) = read(home, &id)
                && p.gate
                    .iter()
                    .any(|g| g.on == on && g.on_error == OnError::Refuse)
            {
                return Err((p.name, format!("blocked by its catalogue: {why}")));
            }
        }
    }
    if store.on.is_empty() {
        return Ok(None);
    }
    // Script parts are off: no check runs, as no panel or command does (the Plugins page says so).
    let Ok(config) = widgets::Config::core(enabled) else {
        return Ok(None);
    };
    if !enabled {
        return Ok(None);
    }
    let mut event = event;
    let mut replaced: Option<(String, String)> = None;
    // All checks of one action together get `BUDGET`; one past it refuses, as a check that does not answer.
    let deadline = std::time::Instant::now() + BUDGET;
    for id in ids(home)
        .into_iter()
        .filter(|id| store.on.contains(id) && blocked(home, id).is_none())
    {
        let Ok(p) = read(home, &id) else { continue };
        let mine: Vec<&Gate> = p.gate.iter().filter(|g| g.on == on).collect();
        if mine.is_empty() || approval::check(home, &format!("{PREFIX}{id}")).is_err() {
            continue; // off, not approved or changed: runs nothing, so it decides nothing
        }
        for g in mine {
            let name = part_name(&id, &g.name);
            // One run of a check at a time: a second action waits for its turn, never shares its input, and never
            // past the action's budget. Each run gets at most what is left of it; a check that gets no time counts
            // as one that did not answer (`on_error`), so nothing is delivered after the caller was answered.
            let turn = turn(home, &name);
            let got = loop {
                match turn.try_lock() {
                    Ok(g) => break Some(g),
                    Err(std::sync::TryLockError::Poisoned(e)) => break Some(e.into_inner()),
                    Err(std::sync::TryLockError::WouldBlock)
                        if std::time::Instant::now() >= deadline =>
                    {
                        break None;
                    }
                    Err(std::sync::TryLockError::WouldBlock) => {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                }
            };
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let no_time = got.is_none() || left.is_zero();
            if no_time {
                // The action goes by `on_error` unchecked: said in the log and counted on the Plugins page.
                eprintln!(
                    "plugin {}: check {} skipped: no time left in the action's budget",
                    p.name, g.name
                );
                if let Ok(mut n) = skipped().lock() {
                    *n.entry((home.to_path_buf(), id.clone())).or_default() += 1;
                }
            }
            let ran = match got.filter(|_| !left.is_zero()) {
                None => GateRun::Ran(None),
                Some(_turn) => run_gate(home, &id, &name, &config, left, &event),
            };
            let ran = match ran {
                GateRun::Skip => continue,
                GateRun::Blocked(why) if g.on_error == OnError::Refuse => {
                    return Err((p.name, format!("blocked by its catalogue: {why}")));
                }
                GateRun::Blocked(_) => continue,
                GateRun::Ran(answer) => answer,
            };
            match ran {
                Some(Answer {
                    allow: false,
                    reason,
                    ..
                }) => {
                    let reason = reason
                        .filter(|r| !r.trim().is_empty() && shown(r))
                        .unwrap_or_else(|| "no reason given".into());
                    return Err((
                        p.name,
                        reason.lines().next().unwrap_or_default().to_string(),
                    ));
                }
                Some(Answer {
                    text: Some(text), ..
                }) if on == GateOn::PromptSend => {
                    let mut text = text;
                    if text.len() > MAX_TEXT {
                        let mut end = MAX_TEXT;
                        while !text.is_char_boundary(end) {
                            end -= 1;
                        }
                        text.truncate(end);
                    }
                    event["text"] = text.clone().into();
                    replaced = Some((p.name.clone(), text));
                }
                Some(_) => {}
                None if g.on_error == OnError::Allow => {}
                None => return Err((p.name, "its check did not answer".into())),
            }
        }
    }
    Ok(replaced)
}

enum GateRun {
    Skip,
    Blocked(String),
    Ran(Option<Answer>),
}
/// Runs one gate after acquiring its `turn` lock: captures the stop epoch before re-checking on/blocked/approval
/// so a plugin turned off, removed, or kill-listed while waiting never spawns.
fn run_gate(
    home: &Path,
    id: &str,
    name: &str,
    config: &widgets::Config,
    left: std::time::Duration,
    event: &Value,
) -> GateRun {
    let start_epoch = crate::sandbox::subject_epoch(home, name);
    if let Some(why) = blocked(home, id) {
        return GateRun::Blocked(why);
    }
    if !load(home).on.contains(id) {
        return GateRun::Skip;
    }
    let Ok(proof) = approval::check(home, name) else {
        return GateRun::Skip;
    };
    let config = widgets::Config {
        timeout: config.timeout.min(left),
        ..config.clone()
    };
    match widgets::execute(
        home,
        &config,
        &proof,
        None,
        &widgets::Context::default(),
        Some(event),
        Some(start_epoch),
    ) {
        Ok(widgets::Output::Text { text } | widgets::Output::Json { text }) => {
            GateRun::Ran(answer(&text))
        }
        Err(e) if e == "subject was stopped; nothing ran" => {
            if let Some(why) = blocked(home, id) {
                GateRun::Blocked(why)
            } else if !load(home).on.contains(id) {
                GateRun::Skip
            } else {
                GateRun::Ran(None)
            }
        }
        Err(_) => GateRun::Ran(None),
    }
}

/// Checks skipped for want of time since this core started, by plugin (the Plugins page shows the count).
fn skipped() -> &'static std::sync::Mutex<BTreeMap<(PathBuf, String), u64>> {
    static ALL: std::sync::OnceLock<std::sync::Mutex<BTreeMap<(PathBuf, String), u64>>> =
        std::sync::OnceLock::new();
    ALL.get_or_init(Default::default)
}
/// All the checks one action runs, together.
const BUDGET: std::time::Duration = std::time::Duration::from_secs(10);
/// One lock per check part, so its runs take turns.
fn turn(home: &Path, name: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    type Turns = BTreeMap<(PathBuf, String), std::sync::Arc<std::sync::Mutex<()>>>;
    static TURNS: std::sync::OnceLock<std::sync::Mutex<Turns>> = std::sync::OnceLock::new();
    let mut all = TURNS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry((home.to_path_buf(), name.to_string()))
        .or_default()
        .clone()
}

/// Whether a plugin that is on carries a check before new sessions (the window then runs its starts off its loop).
pub(crate) fn start_checks_on(home: &Path) -> bool {
    let store = load(home);
    !store.on.is_empty()
        && store.on.iter().any(|id| {
            read(home, id).is_ok_and(|p| p.gate.iter().any(|g| g.on == GateOn::SessionStart))
        })
}

/// Before a new agent session starts: `Err` is the sentence the asker sees. A plain terminal is not checked; nor is a
/// conversation the owner or a schedule resumes (as the memory hold), but an agent's or a token's resume is.
pub(crate) fn check_start(
    home: &Path,
    asker: Asker,
    start: &crate::api::StartSession,
) -> Result<(), String> {
    let resumed_by_owner =
        start.resume.is_some() && matches!(asker, Asker::Owner | Asker::Schedule);
    if start.kind == crate::api::AgentKind::Shell || resumed_by_owner {
        return Ok(());
    }
    let event = serde_json::json!({
        "event": "session.start.before",
        "asker": asker,
        "start": {"kind": start.kind, "project": start.project, "worktree": start.worktree, "label": start.label},
    });
    gates(home, GateOn::SessionStart, event).map(|_| ()).map_err(|(plugin, reason)| {
        match asker {
            Asker::Owner => format_owner_stop(&plugin, &reason),
            _ => format!(
                "Not started. The plugin \"{plugin}\" refused it: {}. Only the owner can start it anyway.",
                reason.trim_end_matches('.')
            ),
        }
    })
}
/// The words the window reads to offer Start anyway on the owner's start a check stopped.
pub const STOPPED_START: &str = " stopped this start: ";

/// Format the owner-facing start-stopped refusal without letting an untrusted plugin name forge a
/// leading `"<code>: "` or legacy refusal prefix.
pub(crate) fn format_owner_stop(plugin: &str, reason: &str) -> String {
    let msg = format!("{plugin}{STOPPED_START}{reason}");
    if plugin.contains(':') || nunchiro_wire::WireRefusalCode::parse(&msg).is_some() {
        format!("\"{plugin}\"{STOPPED_START}{reason}")
    } else {
        msg
    }
}

/// Before a message an agent, a schedule or a token sends is delivered: the text to deliver (replaced or not), or the
/// refusal. Never called for what the owner types.
pub(crate) fn check_send(
    home: &Path,
    asker: Asker,
    to: &str,
    text: &str,
) -> Result<String, String> {
    check_send_from(home, asker, "", to, text)
}
/// `check_send` for a caller whose send row will carry the replacement (`sender`): the row keeps the original and the
/// plugin's name (`take_replaced`).
fn check_send_from(
    home: &Path,
    asker: Asker,
    sender: &str,
    to: &str,
    text: &str,
) -> Result<String, String> {
    let event =
        serde_json::json!({"event": "prompt.send.before", "asker": asker, "to": to, "text": text});
    match gates(home, GateOn::PromptSend, event) {
        Ok(Some((plugin, new))) => {
            // A room message and a schedule's task have no send row to keep the original: the log line is their trace.
            if sender.is_empty() {
                eprintln!(
                    "plugin {plugin} replaced a message to {to} ({} bytes became {})",
                    text.len(),
                    new.len()
                );
            }
            if !sender.is_empty()
                && let Ok(mut all) = replaced().lock()
            {
                all.retain(|r| r.at.elapsed() < std::time::Duration::from_secs(60));
                all.push(Pending {
                    sender: sender.into(),
                    to: to.into(),
                    text: new.clone(),
                    replaced: crate::delivery::Replaced {
                        plugin,
                        original: text.into(),
                    },
                    at: std::time::Instant::now(),
                });
            }
            Ok(new)
        }
        Ok(None) => Ok(text.into()),
        Err((plugin, reason)) => Err(format!(
            "Not sent. The plugin \"{plugin}\" refused it: {reason}"
        )),
    }
}

/// A replacement waiting for its send row (`begin_send` takes it), for a minute at most.
struct Pending {
    sender: String,
    to: String,
    text: String,
    replaced: crate::delivery::Replaced,
    at: std::time::Instant,
}
fn replaced() -> &'static std::sync::Mutex<Vec<Pending>> {
    static ALL: std::sync::OnceLock<std::sync::Mutex<Vec<Pending>>> = std::sync::OnceLock::new();
    ALL.get_or_init(Default::default)
}
/// The original of a message a plugin replaced, for the send row being made now; the core's log line names it only
/// for a send that is delivered.
pub(crate) fn take_replaced(
    sender: &str,
    to: &str,
    content: &str,
) -> Option<crate::delivery::Replaced> {
    let mut all = replaced().lock().ok()?;
    // A task seat's prompt gets its header before the checked words (`with_notes`): the row ends with them.
    let at = all.iter().position(|r| {
        r.sender == sender
            && r.to == to
            && (r.text == content || content.ends_with(&format!("\n{}", r.text)))
    })?;
    let r = all.remove(at).replaced;
    eprintln!(
        "plugin {} replaced a message from {sender} to {to}",
        r.plugin
    );
    Some(r)
}

/// Whether a request carries an agent's or a token's text to deliver (`check_request` checks it).
pub(crate) fn sends_text(request: &Request) -> bool {
    matches!(
        request,
        Request::Session(SessionReq::AgentPrompt { .. })
            | Request::Session(SessionReq::AgentSend { .. })
            | Request::Chat(ChatReq::SendText { .. })
            | Request::Chat(ChatReq::SteerNow { .. })
            | Request::RoomSend { .. }
            | Request::RoomReply { .. }
    )
}

/// The checks a request from an agent or a token passes before it runs: the text of each way it sends a message
/// (replaced in place, or refused), and, inside `Remote` and `Forwarded`, a new session's start (a local start is
/// checked where it starts). `sender` is the caller's id, for the send row.
pub(crate) fn check_request(
    home: &Path,
    asker: Asker,
    sender: &str,
    request: &mut Request,
    nested: bool,
) -> Result<(), String> {
    match request {
        Request::Session(SessionReq::AgentPrompt { id, text })
        | Request::Session(SessionReq::AgentSend { id, text })
        | Request::Chat(ChatReq::SendText { id, text, .. })
        | Request::Chat(ChatReq::SteerNow { id, text, .. }) => {
            *text = check_send_from(home, asker, sender, id, text)?
        }
        Request::RoomSend { to, body, .. } => {
            *body = check_send_from(home, asker, sender, to.as_deref().unwrap_or("room"), body)?;
        }
        Request::RoomReply { message, body, .. } => {
            *body = check_send_from(home, asker, sender, message, body)?;
        }
        Request::Machine(MachineReq::Remote { request, .. })
        | Request::Machine(MachineReq::Forwarded { request, .. }) => {
            check_request(home, asker, sender, request, true)?;
        }
        Request::Session(SessionReq::Start { session, .. }) if nested => {
            check_start(home, asker, session)?
        }
        Request::Machine(MachineReq::Admit { start, .. })
        | Request::Machine(MachineReq::MachineSettings { inner: start, .. })
        | Request::Machine(MachineReq::MachineStart { start, .. })
        | Request::Session(SessionReq::StartAnyway { start })
            if nested =>
        {
            check_request(home, asker, sender, start, true)?
        }
        _ => {}
    }
    Ok(())
}

/// The `script_widgets` setting (settings.json): script parts run only while it is on, a check's trial too.
pub(crate) fn script_widgets(home: &Path) -> bool {
    crate::store::read_settings(&home.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .is_some_and(|v| v["script_widgets"] == true)
}

/// The parts `plugin new --with` can add.
pub const PARTS: [&str; 4] = ["panel", "command", "setting", "gate"];

/// `nunchiro plugin new <id>`: a starter plugin that passes `plugin check`. Writes files only; never replaces any.
pub fn scaffold(home: &Path, id: &str, with: &[&str]) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err(
            "invalid plugin id: use a-z, 0-9, - and _ (up to 64, not starting with - or _)".into(),
        );
    }
    if let Some(w) = with.iter().find(|w| !PARTS.contains(w)) {
        return Err(format!("unknown part {w:?}: use {}", PARTS.join(", ")));
    }
    let root = dir(home);
    if root
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err("plugins folder must not be a symlink".into());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)
        .map_err(|e| e.to_string())?;
    let folder = root.join(id);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                format!("plugin {id} already exists: {}", folder.display())
            }
            _ => e.to_string(),
        })?;
    let has = |w: &str| with.contains(&w);
    let mut toml = format!(
        "#:schema {SCHEMA_URL}\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\nabout = \"What this plugin does, in one line.\"\n"
    );
    let mut files: Vec<(&str, &str, u32)> = vec![];
    if has("setting") {
        toml.push_str("\n[[setting]]\nkey = \"greeting\"\nlabel = \"Greeting\"\ntype = \"text\"\ndefault = \"Hello\"\n");
    }
    if has("panel") {
        toml.push_str("\n[[panel]]\nname = \"main\"\ntitle = \"Project files\"\nkind = \"script\"\ncommand = [\"/bin/sh\", \"panel.sh\"]\ninterval_secs = 60\n");
        files.push(("panel.sh", PANEL_SH, 0o700));
    }
    if has("command") {
        toml.push_str("\n[[command]]\nname = \"hello\"\ntitle = \"Say hello\"\ncommand = [\"/bin/sh\", \"command.sh\"]\nshow = \"note\"\n");
        files.push(("command.sh", COMMAND_SH, 0o700));
    }
    if has("gate") {
        toml.push_str("\n[[gate]]\nname = \"start\"\ntitle = \"Before a new session starts\"\non = \"session.start.before\"\ncommand = [\"/bin/sh\", \"gate.sh\"]\non_error = \"allow\"\n");
        files.push(("gate.sh", GATE_SH, 0o700));
    }
    files.push((MANIFEST, &toml, 0o600));
    for (file, text, mode) in files {
        use std::io::Write;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(folder.join(file))
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| e.to_string())?;
    }
    Ok(folder)
}
const PANEL_SH: &str = "#!/bin/sh\n# A panel: runs in a sandbox once the plugin is approved and on. $NUNCHIRO_CONTEXT is a JSON file with\n# projects, sessions and this plugin's settings; $NUNCHIRO_PROJECT_DIR is the project, if any.\n# Print text, or JSON (an array of objects shows as a table).\n[ -n \"$NUNCHIRO_PROJECT_DIR\" ] && cd \"$NUNCHIRO_PROJECT_DIR\" 2>/dev/null || { echo \"no project\"; exit 0; }\n/bin/ls -1 | /usr/bin/head -20\n";
const GATE_SH: &str = "#!/bin/sh\n# A check: runs before a new session starts. $NUNCHIRO_CONTEXT has event, asker (owner, agent, schedule, token),\n# start (kind, project, worktree, label) and settings. Print {\"allow\": true}, or {\"allow\": false, \"reason\": \"one line\"}.\nprintf '{\"allow\": true}\\n'\n";
const COMMAND_SH: &str = "#!/bin/sh\n# A command: a row in the command palette; what it prints shows as a note (show = \"note\").\ngreeting=$(/usr/bin/sed -n 's/.*\"greeting\":\"\\([^\"]*\\)\".*/\\1/p' \"$NUNCHIRO_CONTEXT\")\necho \"${greeting:-Hello} from a plugin command.\"\n";

pub(crate) mod skills;
#[cfg(test)]
mod tests;
