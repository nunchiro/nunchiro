//! Pure-data manifest, path, hostname, reach, and skill validators for declarative bot templates.
use super::{
    BOT_DESC_MAX, BOT_JOB_MAX, BOT_NAME_MAX, BUNDLE_MAX_BYTES, BUNDLE_MAX_FILES, BotSpec, Bundle,
    CheckedTemplate, GrantsSpec, InstallDetails, InstallPart, InstallPartKind, KEY_MAX, LABEL_MAX,
    MANIFEST_MAX, Manifest, NEEDS_MAX, NeedsSpec, PRECHECK_MAX, ROUTINES_MAX, RoutinePreview,
    RoutineSpec, SKILLS_MAX, SOUL_MAX, SeatHint, SkillPreview, SkillSpec, TASK_MAX, TRIGGERS_MAX,
    TriggerPreview, TriggerSourceSpec, TriggerSpec, WebSpec, hash_bundle, reach_label,
};
use crate::board::rights::hidden;
use crate::caps::{ProfileKey, Reach, ReachAsk, ReachCeiling, WebReach, clamp_reach};
use crate::plugins::skills::check_skill;
use crate::schedule::When;
use crate::sessions::schedules::shown_as_stored;
use std::collections::{BTreeMap, BTreeSet};

const DISALLOWED_EXTS: &[&str] = &[
    ".sh",
    ".bash",
    ".zsh",
    ".py",
    ".js",
    ".mjs",
    ".cjs",
    ".ts",
    ".rb",
    ".pl",
    ".command",
    ".scpt",
    ".applescript",
    ".exe",
    ".dylib",
    ".so",
];

fn has_unsafe_path_syntax(rel: &str) -> bool {
    rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains('\0')
        || rel
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
}

pub(super) fn check_dir_allowed(rel: &str) -> Result<(), String> {
    if has_unsafe_path_syntax(rel) {
        return Err(format!("template contains unsafe path: {rel}"));
    }
    if rel == "skills" {
        return Ok(());
    }
    if let Some(skill) = rel.strip_prefix("skills/")
        && !skill.contains('/')
        && valid_skill_name(skill)
    {
        return Ok(());
    }
    Err(disallowed_path_error(rel))
}

pub(super) fn check_path_allowed(rel: &str) -> Result<(), String> {
    if has_unsafe_path_syntax(rel) {
        return Err(format!("template contains unsafe path: {rel}"));
    }
    if rel == "bot.toml" || rel == "soul.md" {
        return Ok(());
    }
    if let Some(rest) = rel.strip_prefix("skills/")
        && let Some(skill) = rest.strip_suffix("/SKILL.md")
        && !skill.contains('/')
        && valid_skill_name(skill)
    {
        return Ok(());
    }
    Err(disallowed_path_error(rel))
}

fn disallowed_path_error(rel: &str) -> String {
    let lower = rel.to_ascii_lowercase();
    if lower.contains("hook") {
        return format!("template cannot contain hooks ({rel})");
    }
    if lower.contains("mcp") {
        return format!("template cannot contain MCP server configuration ({rel})");
    }
    if lower.starts_with("scripts/")
        || lower.starts_with("bin/")
        || DISALLOWED_EXTS.iter().any(|ext| lower.ends_with(ext))
    {
        return format!("template cannot contain scripts or executables ({rel})");
    }
    format!("template contains disallowed file: {rel}")
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= KEY_MAX
        && !key.starts_with('-')
        && !key.ends_with('-')
        && !key.contains("--")
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_skill_name(name: &str) -> bool {
    crate::team::bot_skills::valid_name(name)
}

fn valid_input_key(input: &str) -> bool {
    !input.is_empty()
        && input.len() <= 64
        && !input.starts_with([':', '-', '_'])
        && !input.ends_with([':', '-'])
        && input.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b':')
        })
}

pub(crate) fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return false;
    }
    let mut last_label = "";
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return false;
        }
        last_label = label;
    }
    last_label.bytes().any(|b| b.is_ascii_lowercase())
}

pub(super) fn valid_github_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok_owner = !owner.is_empty()
        && owner.len() <= 39
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let ok_name = !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    ok_owner && ok_name
}

fn check_plain_line(field: &str, text: &str, max: usize, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && text.trim().is_empty() {
        return Err(format!("template {field} cannot be empty"));
    }
    if text.chars().count() > max {
        return Err(format!("template {field} exceeds length limit"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("template {field} contains control characters"));
    }
    if text
        .chars()
        .any(|c| hidden(c) || !crate::delivery::shown(c))
        || shown_as_stored(text).is_err()
    {
        return Err(format!(
            "template {field} contains hidden or bidi characters"
        ));
    }
    Ok(())
}

fn check_multiline(field: &str, text: &str, max_bytes: usize) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(format!("template {field} cannot be empty"));
    }
    if text.len() > max_bytes {
        return Err(format!("template {field} exceeds size limit"));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(format!("template {field} contains control characters"));
    }
    if shown_as_stored(text).is_err() {
        return Err(format!(
            "template {field} contains hidden or bidi characters"
        ));
    }
    Ok(())
}

/// Validates a non-catalog pure-data template bundle against all security invariants and `place_ceiling`.
/// Refuses `routine.precheck` so folder/session-staged templates stay strictly pure data.
pub fn check(bundle: &Bundle, place_ceiling: ReachCeiling) -> Result<CheckedTemplate, String> {
    check_bundle(bundle, place_ceiling, false)
}

/// Validates a template bundle against all security invariants and `place_ceiling`.
/// `is_catalog` must be `true` ONLY for built-in catalog bundles embedded in the core binary.
pub fn check_bundle(
    bundle: &Bundle,
    place_ceiling: ReachCeiling,
    is_catalog: bool,
) -> Result<CheckedTemplate, String> {
    if bundle.files.len() > BUNDLE_MAX_FILES {
        return Err("template has too many files".into());
    }
    let total: usize = bundle.files.values().map(Vec::len).sum();
    if total > BUNDLE_MAX_BYTES {
        return Err("template exceeds maximum bundle size".into());
    }
    for rel in bundle.files.keys() {
        check_path_allowed(rel)?;
    }
    let manifest = parse_manifest(bundle)?;
    validate_bot(&manifest.bot, place_ceiling)?;
    let soul = validate_soul(bundle)?;
    let skills = validate_skills(bundle, &manifest.skills)?;
    validate_routines(&manifest.routines, is_catalog)?;
    validate_triggers(&manifest.triggers)?;
    validate_needs(&manifest.needs)?;
    let reach = validate_reach(&manifest.bot, place_ceiling)?;
    validate_grants(&manifest.grants, reach, place_ceiling)?;
    let parts = build_parts(&manifest, reach);
    let details = build_details(&manifest, &soul, &skills);
    let hash = hash_bundle(bundle);
    Ok(CheckedTemplate {
        manifest,
        soul,
        skills,
        reach,
        hash,
        parts,
        details,
    })
}

fn parse_manifest(bundle: &Bundle) -> Result<Manifest, String> {
    let bytes = bundle
        .files
        .get("bot.toml")
        .ok_or_else(|| "template is missing bot.toml".to_string())?;
    if bytes.len() > MANIFEST_MAX {
        return Err("template bot.toml exceeds size limit".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "template bot.toml is not valid UTF-8".to_string())?;
    check_multiline("bot.toml", text, MANIFEST_MAX)?;
    let raw: toml::Value =
        toml::from_str(text).map_err(|e| format!("template bot.toml invalid: {e}"))?;
    if let Some(table) = raw.as_table() {
        for forbidden in ["hooks", "hook", "mcp", "mcp_servers", "scripts", "script"] {
            if table.contains_key(forbidden) {
                return Err(format!(
                    "template cannot declare {forbidden}; templates are pure data only"
                ));
            }
        }
    }
    toml::from_str::<Manifest>(text).map_err(|e| format!("template bot.toml invalid: {e}"))
}

fn validate_bot(bot: &BotSpec, place_ceiling: ReachCeiling) -> Result<(), String> {
    if !valid_key(&bot.key) {
        return Err("template bot.key must be lowercase letters, digits, and hyphens".into());
    }
    check_plain_line("bot.name", &bot.name, BOT_NAME_MAX, false)?;
    check_plain_line("bot.job", &bot.job, BOT_JOB_MAX, false)?;
    check_plain_line("bot.description", &bot.description, BOT_DESC_MAX, true)?;
    if bot.seat == SeatHint::Chief && !place_ceiling.is_home {
        return Err("template bot.seat chief is only allowed in Home".into());
    }
    if bot.soul != "soul.md" {
        return Err("template bot.soul must be soul.md".into());
    }
    Ok(())
}

fn validate_soul(bundle: &Bundle) -> Result<String, String> {
    let bytes = bundle
        .files
        .get("soul.md")
        .ok_or_else(|| "template is missing soul.md".to_string())?;
    if bytes.len() > SOUL_MAX {
        return Err("template soul.md exceeds 16 KiB limit".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "template soul.md is not valid UTF-8".to_string())?;
    check_multiline("soul.md", text, SOUL_MAX)?;
    Ok(format!("{}\n", text.trim_end()))
}

fn validate_skills(
    bundle: &Bundle,
    declared: &[SkillSpec],
) -> Result<BTreeMap<String, String>, String> {
    if declared.len() > SKILLS_MAX {
        return Err("template declares too many skills".into());
    }
    let mut seen = BTreeSet::new();
    let mut out = BTreeMap::new();
    for spec in declared {
        if !valid_skill_name(&spec.name) {
            return Err(format!("template skill name invalid: {}", spec.name));
        }
        if !seen.insert(spec.name.clone()) {
            return Err(format!("template declares duplicate skill: {}", spec.name));
        }
        let path = format!("skills/{}/SKILL.md", spec.name);
        let bytes = bundle
            .files
            .get(&path)
            .ok_or_else(|| format!("template skill {} is missing {path}", spec.name))?;
        let text = std::str::from_utf8(bytes)
            .map_err(|_| format!("template skill {} is not valid UTF-8", spec.name))?;
        check_skill(&spec.name, text)?;
        out.insert(spec.name.clone(), text.to_string());
    }
    for rel in bundle.files.keys() {
        if let Some(rest) = rel.strip_prefix("skills/")
            && let Some(name) = rest.strip_suffix("/SKILL.md")
            && !seen.contains(name)
        {
            return Err(format!(
                "template has undeclared skill file: skills/{name}/SKILL.md"
            ));
        }
    }
    Ok(out)
}

fn validate_routines(routines: &[RoutineSpec], is_catalog: bool) -> Result<(), String> {
    if routines.len() > ROUTINES_MAX {
        return Err("template declares too many routines".into());
    }
    for routine in routines {
        check_plain_line("routine.label", &routine.label, LABEL_MAX, false)?;
        check_multiline("routine.task", &routine.task, TASK_MAX)?;
        When::parse(&routine.when)
            .map_err(|e| format!("template routine schedule invalid: {e}"))?;
        if let Some(mode) = &routine.mode
            && !matches!(mode.as_str(), "in_chat" | "alongside")
        {
            return Err(format!("template routine mode invalid: {mode}"));
        }
        for input in &routine.inputs {
            if !valid_input_key(input) {
                return Err(format!("template routine input invalid: {input}"));
            }
        }
        if let Some(page) = &routine.page
            && !valid_key(page)
        {
            return Err(format!("template routine page invalid: {page}"));
        }
        if let Some(precheck) = &routine.precheck {
            if !is_catalog {
                return Err(
                    "template routine.precheck is only allowed in built-in templates".into(),
                );
            }
            check_plain_line("routine.precheck", precheck, PRECHECK_MAX, false)?;
            crate::schedule::check_precheck(precheck.trim())?;
        }
    }
    Ok(())
}

fn validate_triggers(triggers: &[TriggerSpec]) -> Result<(), String> {
    if triggers.len() > TRIGGERS_MAX {
        return Err("template declares too many triggers".into());
    }
    let mut seen = BTreeSet::new();
    for trigger in triggers {
        if !crate::approval::valid_name(&trigger.name) {
            return Err(format!("template trigger name invalid: {}", trigger.name));
        }
        if !seen.insert(trigger.name.clone()) {
            return Err(format!(
                "template declares duplicate trigger: {}",
                trigger.name
            ));
        }
        check_multiline("trigger.task", &trigger.task, TASK_MAX)?;
        if trigger.on == TriggerSourceSpec::Github && trigger.event.is_none() {
            return Err(format!(
                "template github trigger {} must declare an event",
                trigger.name
            ));
        }
        if let Some(label) = &trigger.label {
            check_plain_line("trigger.label", label, 80, false)?;
        }
        if let Some(repo) = &trigger.repo
            && !valid_github_repo(repo)
        {
            return Err(format!("template trigger repo invalid: {repo}"));
        }
    }
    Ok(())
}

fn validate_needs(needs: &NeedsSpec) -> Result<(), String> {
    if needs.hosts.len() + needs.notes.len() > NEEDS_MAX {
        return Err("template declares too many needs notes".into());
    }
    for host in &needs.hosts {
        if !valid_host(host) {
            return Err(format!("template host invalid: {host}"));
        }
    }
    for note in &needs.notes {
        check_plain_line("needs.notes", note, 240, false)?;
    }
    Ok(())
}

fn validate_grants(
    grants: &GrantsSpec,
    reach: Reach,
    place_ceiling: ReachCeiling,
) -> Result<(), String> {
    crate::team::grants::validate(&grants.to_bot_grants())
        .map_err(|e| format!("template grants invalid: {e}"))?;
    if grants.home_connectors {
        if !place_ceiling.is_home {
            return Err("template grants.home_connectors is only allowed in Home".into());
        }
        if !reach.private {
            return Err(
                "template grants.home_connectors requires private reach (non-private Home bots cannot opt into cloud connectors)"
                    .into(),
            );
        }
    }
    if place_ceiling.is_home
        && !reach.private
        && grants.native_mcp == Some(crate::api::NativeMcp::Inherit)
    {
        return Err(
            "template grants.native_mcp inherit is refused for non-private Home bots".into(),
        );
    }
    if !reach.private
        && reach.web != WebReach::None
        && let Some(name) = grants
            .mcp
            .iter()
            .find(|name| crate::extensions::mcp_detect::name_is_private(name))
    {
        return Err(format!(
            "template grants.mcp requests private server {name:?} while declaring non-private reach with web access"
        ));
    }
    Ok(())
}

fn validate_reach(bot: &BotSpec, ceiling: ReachCeiling) -> Result<Reach, String> {
    let web = match bot.reach.web {
        WebSpec::None => WebReach::None,
        WebSpec::Sealed => WebReach::Sealed,
        WebSpec::Named => WebReach::Named(ProfileKey::from_id(&bot.key)),
    };
    let ask = ReachAsk {
        private: Some(bot.reach.private),
        web: Some(web),
        hands: Some(bot.reach.hands),
        binding: None,
        owner_mcp: Some(bot.reach.private),
    };
    clamp_reach(None, ceiling, &ask).map_err(|e| format!("template reach refused: {e}"))
}

fn build_parts(manifest: &Manifest, reach: Reach) -> Vec<InstallPart> {
    let mut parts = vec![InstallPart {
        id: "bot".into(),
        kind: InstallPartKind::Bot,
        label: manifest.bot.name.clone(),
        detail: format!("{} ({})", manifest.bot.job, reach_label(reach)),
        precheck: None,
        default_on: true,
        checked: true,
    }];
    for (idx, routine) in manifest.routines.iter().enumerate() {
        parts.push(InstallPart {
            id: format!("routine:{idx}"),
            kind: InstallPartKind::Routine,
            label: routine.label.clone(),
            detail: format!("{} (starts switched off)", routine.when),
            precheck: routine.precheck.as_deref().map(|c| c.trim().to_string()),
            default_on: false,
            checked: false,
        });
    }
    for (idx, trigger) in manifest.triggers.iter().enumerate() {
        let on = match trigger.on {
            TriggerSourceSpec::Cli => "CLI trigger".to_string(),
            TriggerSourceSpec::Github => {
                let event = trigger
                    .event
                    .and_then(|e| serde_json::to_value(e).ok())
                    .and_then(|v| v.as_str().map(String::from))
                    .unwrap_or_else(|| "event".into());
                match &trigger.repo {
                    Some(repo) => format!("GitHub {event} on {repo}"),
                    None => format!("GitHub {event} (origin remote)"),
                }
            }
        };
        parts.push(InstallPart {
            id: format!("trigger:{idx}"),
            kind: InstallPartKind::Trigger,
            label: trigger.name.clone(),
            detail: on,
            precheck: None,
            default_on: false,
            checked: false,
        });
    }
    for skill in &manifest.skills {
        parts.push(InstallPart {
            id: format!("skill:{}", skill.name),
            kind: InstallPartKind::Skill,
            label: skill.name.clone(),
            detail: format!("Bot-scoped skill ({}/SKILL.md)", skill.name),
            precheck: None,
            default_on: true,
            checked: true,
        });
    }
    push_need_parts(&manifest.needs, &mut parts);
    parts
}

fn build_details(
    manifest: &Manifest,
    soul: &str,
    skills: &BTreeMap<String, String>,
) -> InstallDetails {
    InstallDetails {
        seat: manifest.bot.seat,
        soul: soul.to_string(),
        routines: manifest
            .routines
            .iter()
            .map(|r| RoutinePreview {
                label: r.label.clone(),
                when: r.when.clone(),
                task: r.task.clone(),
                precheck: r.precheck.as_deref().map(|c| c.trim().to_string()),
            })
            .collect(),
        triggers: manifest
            .triggers
            .iter()
            .map(|t| TriggerPreview {
                name: t.name.clone(),
                on: t.on,
                repo: t.repo.clone(),
                event: t.event,
                label: t.label.clone(),
                task: t.task.clone(),
            })
            .collect(),
        skills: skills
            .iter()
            .map(|(name, content)| SkillPreview {
                name: name.clone(),
                content: content.clone(),
            })
            .collect(),
        grants: manifest.grants.clone(),
    }
}

fn push_need_parts(needs: &NeedsSpec, parts: &mut Vec<InstallPart>) {
    let mut idx = 0usize;
    for host in &needs.hosts {
        parts.push(InstallPart {
            id: format!("need:{idx}"),
            kind: InstallPartKind::Need,
            label: format!("Host: {host}"),
            detail: "Added by owner in Settings > Browser".into(),
            precheck: None,
            default_on: true,
            checked: true,
        });
        idx += 1;
    }
    for note in &needs.notes {
        parts.push(InstallPart {
            id: format!("need:{idx}"),
            kind: InstallPartKind::Need,
            label: "Setup note".into(),
            detail: note.clone(),
            precheck: None,
            default_on: true,
            checked: true,
        });
        idx += 1;
    }
}
