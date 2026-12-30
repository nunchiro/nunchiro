//! Private runtime copies. Only indexed, verified files enter a seat.
use super::{
    ProjectionPlan, SkillEntry, SkillIndex, SkillRoot, SkillRoots, SkillSource,
    plan::{self, refuse},
};
use crate::store;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const FILE_NAME: &str = "skill_scope_invalid: invalid skill file name";
const BOT_NOTES: &str = "skill_scope_invalid: cannot read bot instructions";
const LIST: &str = "skill_scope_invalid: cannot list private skills";
const ENCODE: &str = "skill_scope_invalid: cannot encode Codex settings";

pub fn global_skills(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let names: Option<BTreeMap<_, _>> = match fs::read_dir(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(_) => None,
        Ok(entries) => entries
            .map(|child| {
                let child = child.ok()?;
                let name = child.file_name().into_string().ok()?;
                Some((name, child.path().join("SKILL.md")))
            })
            .collect(),
    };
    names.ok_or("skill_scope_invalid: the personal skills folder cannot be read".into())
}

pub fn codex_skills(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    use std::io::ErrorKind::{NotFound, PermissionDenied};
    let mut paths = BTreeSet::new();
    let mut seen = BTreeSet::new();
    // Breadth first, one displayed path per real folder.
    let mut todo = BTreeSet::from([(0, root.to_owned())]);
    while let Some((depth, dir)) = todo.pop_first() {
        let mut scan = || -> std::io::Result<()> {
            if (depth > 0 && !dir.is_dir()) || !seen.insert(dir.canonicalize()?) {
                return Ok(());
            }
            for entry in dir.read_dir()? {
                let entry = entry?;
                let name = entry.file_name();
                if name == "SKILL.md" && entry.path().is_file() {
                    paths.insert(entry.path());
                } else if depth < 6 && !name.as_encoded_bytes().starts_with(b".") {
                    todo.insert((depth + 1, entry.path()));
                }
            }
            Ok(())
        };
        match scan() {
            Err(e) if e.kind() == NotFound || depth > 0 && e.kind() == PermissionDenied => {}
            Err(_) if depth == 0 => {
                return Err(
                    "skill_scope_invalid: the personal skills folder cannot be read".into(),
                );
            }
            other => other.map_err(|_| "skill_scope_invalid: cannot scan shared skills")?,
        }
        if seen.len() > 2000 {
            return Err("skill_scope_invalid: too many shared skill folders".into());
        }
    }
    Ok(paths)
}

pub fn plugins(config: &Path, managed: bool) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for (file, key) in [
        ("settings.json", "enabledPlugins"),
        ("plugins/installed_plugins.json", "plugins"),
    ] {
        let bad = || format!("skill_scope_invalid: the plugin list {file} cannot be read");
        let bytes = match store::read_dotfile(&config.join(file), managed) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return Err(bad()),
        };
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| bad())?;
        if let Some(v) = value.get(key) {
            names.extend(v.as_object().ok_or_else(bad)?.keys().cloned())
        }
    }
    Ok(names)
}

pub fn index(root: &Path) -> SkillIndex {
    SkillIndex::scan(&SkillRoots::new(vec![SkillRoot::untrusted(
        root,
        SkillSource::Nunchiro,
    )]))
}

pub(crate) fn verify(root: &Path, entry: &SkillEntry) -> Result<(), String> {
    let changed = || refuse(&entry.name, "its files changed, or one of them is a link");
    let dir = root.join(&entry.name);
    if dir.canonicalize().ok().as_ref() != Some(&dir)
        || super::scan::scan_skill_bundle(
            root,
            &dir,
            &entry.name,
            &SkillRoot::untrusted(root, entry.source_origin),
        )
        .is_none_or(|e| e.sha256 != entry.sha256 || e.extra_files != entry.extra_files)
    {
        return changed();
    }
    for file in
        std::iter::once("SKILL.md").chain(entry.extra_files.iter().map(|f| f.rel_path.as_str()))
    {
        let p = dir.join(file);
        if p.canonicalize().ok().as_ref() != Some(&p) {
            return changed();
        }
    }
    Ok(())
}

pub fn mount(root: &Path, plan: &ProjectionPlan) -> Result<(), String> {
    store::private_dir(root)?;
    let root = root.canonicalize().map_err(|_| plan::PRIVATE)?;
    for entry in &plan.mounts {
        if entry.linked || !super::is_valid_skill_name(&entry.name) {
            return Err(plan::SOURCE.into());
        }
        let source = entry.root_dir.parent().ok_or(plan::SOURCE)?;
        if entry.root_dir != source.join(&entry.name) {
            return Err(plan::SOURCE.into());
        }
        verify(source, entry)?;
        let dir = root.join(&entry.name);
        fs::create_dir(&dir).map_err(|_| "skill_scope_invalid: cannot copy private skills")?;
        for file in
            std::iter::once("SKILL.md").chain(entry.extra_files.iter().map(|f| f.rel_path.as_str()))
        {
            if !super::is_safe_rel_path(file) {
                return Err(FILE_NAME.into());
            }
            let path = dir.join(file);
            store::private_dir(path.parent().ok_or(FILE_NAME)?)?;
            let bytes = store::open_regular(&entry.root_dir.join(file))
                .and_then(|f| store::read_capped(f, super::MAX_BUNDLE_FILE_BYTES))
                .map_err(|_| "skill_scope_invalid: cannot read skill file")?;
            store::atomic_write(&path, &bytes)?;
        }
        verify(&root, entry)?;
    }
    Ok(())
}

pub fn seat(home: &Path, id: &str) -> PathBuf {
    home.join("seat-skills").join(id)
}

pub fn stage(home: &Path, id: &str, plan: &ProjectionPlan) -> Result<PathBuf, String> {
    if !store::valid_id(id) {
        return Err("skill_scope_invalid: invalid session identifier".into());
    }
    store::private_dir(&home.join("seat-skills"))?;
    let dir = seat(home, id);
    fs::create_dir(&dir).map_err(|_| "skill_scope_invalid: cannot stage private skills")?;
    let plugin = dir.join(".claude-plugin");
    store::private_dir(&plugin)?;
    store::atomic_write(
        &plugin.join("plugin.json"),
        br#"{"name":"nunchiro-seat","version":"1.0.0"}"#,
    )?;
    mount(&dir.join("skills"), plan)?;
    Ok(dir)
}

pub fn overlay(plan: &ProjectionPlan, settings: &mut serde_json::Map<String, Value>) {
    let skills: BTreeMap<_, _> = plan.suppressed.keys().map(|n| (n, "off")).collect();
    let plugins: BTreeMap<_, _> = plan.plugins.iter().map(|n| (n, false)).collect();
    settings.insert("skillOverrides".into(), json!(skills));
    settings.insert("enabledPlugins".into(), json!(plugins));
}

pub fn codex(home: &Path, plan: &ProjectionPlan) -> Result<(), String> {
    let root = home.join("skills");
    mount(&root, plan)?;
    let path = home.join("config.toml");
    let mut config = match store::read_regular(&path) {
        Ok(bytes) => std::str::from_utf8(&bytes)
            .map_err(|_| "skill_scope_invalid: invalid Codex settings")?
            .parse::<toml::Table>()
            .map_err(|_| "skill_scope_invalid: invalid Codex settings")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
        _ => return Err("skill_scope_invalid: cannot read Codex settings".into()),
    };
    let mut rules = vec![];
    // Codex silently ignores a rule with both name and path.
    for (path, enabled) in plan.codex_paths.iter().map(|p| (p.clone(), false)).chain(
        plan.mounts
            .iter()
            .map(|e| (root.join(&e.name).join("SKILL.md"), true)),
    ) {
        let mut rule = toml::Table::new();
        rule.insert("path".into(), path.to_str().ok_or(FILE_NAME)?.into());
        rule.insert("enabled".into(), enabled.into());
        rules.push(toml::Value::Table(rule));
    }
    let mut skills = toml::Table::new();
    skills.insert("config".into(), toml::Value::Array(rules));
    config.insert("skills".into(), skills.into());
    store::atomic_write(
        &path,
        toml::to_string(&config).map_err(|_| ENCODE)?.as_bytes(),
    )
}

pub fn verify_mounts(root: &Path, plan: &ProjectionPlan) -> Result<(), String> {
    if root.is_symlink() || root.parent().is_some_and(Path::is_symlink) {
        return Err("skill_scope_invalid: private skills folder is a link".into());
    }
    let root = root.canonicalize().map_err(|_| plan::PRIVATE)?;
    // An older Codex does not know the switch (`outward::OWN_SKILLS_OFF`).
    if root.join(".system").exists() {
        return Err("skill_scope_invalid: Codex added its own skills, and this session may not have them. Update Codex, then start again".into());
    }
    if fs::read_dir(&root).map_err(|_| LIST)?.count() != plan.mounts.len() {
        return Err("skill_scope_invalid: private skill count differs from approval".into());
    }
    for entry in &plan.mounts {
        verify(&root, entry)?
    }
    Ok(())
}

/// A catalog-only ACP agent sees just the names in the seat and the read command.
pub(crate) fn acp_prompt(
    home: &Path,
    meta: &crate::api::Session,
    text: &str,
    first: bool,
) -> Result<String, String> {
    let Some(scope) = meta.skill_seat.as_ref().filter(|_| first) else {
        return Ok(text.into());
    };
    let mut prompt = String::new();
    if scope.hat.is_some() {
        let file = crate::team::hat::path(home, &meta.id).join("SOUL.md");
        let soul = String::from_utf8(store::read_regular(&file).map_err(|_| BOT_NOTES)?)
            .map_err(|_| BOT_NOTES)?;
        prompt.push_str(&soul);
    }
    if scope.reason == "Scoped: partly" && !scope.pins.is_empty() {
        prompt.push_str("Scoped: partly. Available skills (nunchiro skill get NAME):");
        for name in scope.pins.keys() {
            if prompt.len() + name.len() + 1 > super::MAX_CATALOG_BYTES {
                break;
            }
            prompt.push(' ');
            prompt.push_str(name);
        }
        prompt.push('\n');
    }
    prompt.push_str(text);
    Ok(prompt)
}
