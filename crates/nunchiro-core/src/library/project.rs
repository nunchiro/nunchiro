//! Private runtime copies. Only indexed, verified files enter a seat.
use super::{
    ProjectionPlan, SkillEntry, SkillIndex, SkillRoot, SkillRoots, SkillSource,
    plan::{REFUSED, refuse},
};
use crate::store;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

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
            other => other.map_err(|_| REFUSED)?,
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
    let root = root.canonicalize().map_err(|_| REFUSED)?;
    for entry in &plan.mounts {
        if entry.linked || !super::is_valid_skill_name(&entry.name) {
            return Err(REFUSED.into());
        }
        let source = entry.root_dir.parent().ok_or(REFUSED)?;
        if entry.root_dir != source.join(&entry.name) {
            return Err(REFUSED.into());
        }
        verify(source, entry)?;
        let dir = root.join(&entry.name);
        fs::create_dir(&dir).map_err(|_| REFUSED)?;
        for file in
            std::iter::once("SKILL.md").chain(entry.extra_files.iter().map(|f| f.rel_path.as_str()))
        {
            if !super::is_safe_rel_path(file) {
                return Err(REFUSED.into());
            }
            let path = dir.join(file);
            store::private_dir(path.parent().ok_or(REFUSED)?)?;
            let bytes = store::open_regular(&entry.root_dir.join(file))
                .and_then(|f| store::read_capped(f, super::MAX_BUNDLE_FILE_BYTES))
                .map_err(|_| REFUSED)?;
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
        return Err(REFUSED.into());
    }
    store::private_dir(&home.join("seat-skills"))?;
    let dir = seat(home, id);
    fs::create_dir(&dir).map_err(|_| REFUSED)?;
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
            .map_err(|_| REFUSED)?
            .parse::<toml::Table>()
            .map_err(|_| REFUSED)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
        _ => return Err(REFUSED.into()),
    };
    let mut rules = vec![];
    // Codex silently ignores a rule with both name and path.
    for (path, enabled) in plan.codex_paths.iter().map(|p| (p.clone(), false)).chain(
        plan.mounts
            .iter()
            .map(|e| (root.join(&e.name).join("SKILL.md"), true)),
    ) {
        let mut rule = toml::Table::new();
        rule.insert("path".into(), path.to_str().ok_or(REFUSED)?.into());
        rule.insert("enabled".into(), enabled.into());
        rules.push(toml::Value::Table(rule));
    }
    let mut skills = toml::Table::new();
    skills.insert("config".into(), toml::Value::Array(rules));
    config.insert("skills".into(), skills.into());
    store::atomic_write(
        &path,
        toml::to_string(&config).map_err(|_| REFUSED)?.as_bytes(),
    )
}

pub fn verify_mounts(root: &Path, plan: &ProjectionPlan) -> Result<(), String> {
    if root.is_symlink() || root.parent().is_some_and(Path::is_symlink) {
        return Err(REFUSED.into());
    }
    let root = root.canonicalize().map_err(|_| REFUSED)?;
    if fs::read_dir(&root).map_err(|_| REFUSED)?.count() != plan.mounts.len() {
        return Err(REFUSED.into());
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
        let soul = String::from_utf8(store::read_regular(&file).map_err(|_| REFUSED)?)
            .map_err(|_| REFUSED)?;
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
