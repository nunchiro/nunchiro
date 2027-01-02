//! SET-2: owner-local machine metadata sidecar (`machine-meta.v1.json`), kept separate from
//! `settings.json` (`#[serde(deny_unknown_fields)]`) so downgrading to an older core never breaks startup.
use crate::store;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

pub const FILE_NAME: &str = "machine-meta.v1.json";
pub const VERSION: u32 = 1;
pub const ROLE_NOTE_MAX: usize = 80;
pub const MAX_WORKERS_MIN: u32 = 1;
pub const MAX_WORKERS_MAX: u32 = 64;
const STORE_MAX_BYTES: u64 = 256 * 1024;
const MAX_NOTICES: usize = 64;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
}

impl Meta {
    pub fn is_empty(&self) -> bool {
        self.role_note.is_none() && self.max_workers.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CleanupNotice {
    pub id: String,
    pub machine: String,
    pub projects: Vec<String>,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MetaFile {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Meta::is_empty")]
    pub this_mac: Meta,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub machines: BTreeMap<String, Meta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<CleanupNotice>,
}

impl Default for MetaFile {
    fn default() -> Self {
        Self::new()
    }
}

impl MetaFile {
    pub fn new() -> Self {
        Self {
            version: VERSION,
            this_mac: Meta::default(),
            machines: BTreeMap::new(),
            notices: Vec::new(),
        }
    }

    pub fn for_alias(&self, alias: &str) -> Meta {
        self.machines.get(alias).cloned().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MetaTarget {
    ThisMac,
    Alias { alias: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct LocalMachine {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    #[serde(default)]
    pub active_workers: u32,
}

/// Invisible Unicode format, Tag, zero-width, line-separator, BiDi override, and Private Use Area characters.
pub(crate) fn is_hidden_unicode(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{E000}'..='\u{F8FF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{F0000}'..='\u{FFFFD}'
            | '\u{100000}'..='\u{10FFFD}'
    )
}

pub fn validate_role_note(raw: &str) -> Result<Option<String>, String> {
    if raw.chars().any(char::is_control) {
        return Err("role note cannot contain control characters".into());
    }
    let cleaned: String = raw.chars().filter(|&c| !is_hidden_unicode(c)).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > ROLE_NOTE_MAX {
        return Err(format!(
            "role note must be at most {ROLE_NOTE_MAX} characters"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Deserialize a tri-state patch field: omitted -> `None` (keep), `null` -> `Some(None)` (clear),
/// value -> `Some(Some(v))` (set). Such a field needs `skip_serializing_if = "Option::is_none"` too: written as `null`,
/// "keep" would be read as "clear".
pub fn de_patch<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<T>::deserialize(d)?))
}

pub fn local_label() -> String {
    "This Mac".into()
}

/// Populate `local.local_name` off the registry lock using the cached OS machine name.
pub fn populate_local_name(local: &mut Option<LocalMachine>) {
    if let Some(l) = local {
        l.local_name = crate::probe::local_machine_name();
    }
}

pub fn validate_max_workers(cap: u32) -> Result<u32, String> {
    if !(MAX_WORKERS_MIN..=MAX_WORKERS_MAX).contains(&cap) {
        return Err(format!(
            "worker cap must be between {MAX_WORKERS_MIN} and {MAX_WORKERS_MAX}"
        ));
    }
    Ok(cap)
}

fn validate_meta(meta: &Meta) -> Result<(), String> {
    if let Some(note) = &meta.role_note {
        let checked = validate_role_note(note)?;
        if checked.as_deref() != Some(note.as_str()) {
            return Err("role note has leading or trailing whitespace".into());
        }
    }
    if let Some(cap) = meta.max_workers {
        validate_max_workers(cap)?;
    }
    Ok(())
}

pub fn path(home: &Path) -> std::path::PathBuf {
    home.join(FILE_NAME)
}

pub(crate) fn load_v1_only(home: &Path) -> Result<MetaFile, String> {
    let bytes = match store::read_regular(&path(home)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(MetaFile::new()),
        Err(e) => return Err(format!("invalid machine metadata store: {e}")),
    };
    let file: MetaFile = serde_json::from_slice(&bytes)
        .map_err(|e| format!("invalid machine metadata store: {e}"))?;
    if file.version != VERSION {
        return Err(format!(
            "unsupported machine metadata version: {}",
            file.version
        ));
    }
    validate_meta(&file.this_mac)?;
    for (alias, meta) in &file.machines {
        super::valid_alias(alias)?;
        validate_meta(meta)?;
    }
    Ok(file)
}

pub fn load(home: &Path) -> Result<MetaFile, String> {
    Ok(super::policy::load_v2(home)?.to_v1_shadow())
}

/// Read-path loader: falls back to empty defaults with a stderr warning if the sidecar is corrupt,
/// so status/list/details views remain available while writes stay fail-closed via `load()`.
pub fn load_or_default(home: &Path) -> MetaFile {
    match load(home) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("nunchiro: machine metadata unreadable ({e}); using defaults");
            MetaFile::new()
        }
    }
}

pub fn save(home: &Path, file: &MetaFile) -> Result<(), String> {
    if file.version != VERSION {
        return Err(format!(
            "unsupported machine metadata version: {}",
            file.version
        ));
    }
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    store::write_capped(&path(home), &bytes, STORE_MAX_BYTES)
}

/// Updates `role_note` and/or `max_workers` for This Mac or a named alias in `machine-meta.v2.json`
/// and refreshes the `machine-meta.v1.json` downgrade shadow. Never touches `settings.json` or `machines.json`.
pub fn set(
    home: &Path,
    target: &MetaTarget,
    role_note: Option<Option<String>>,
    max_workers: Option<Option<u32>>,
) -> Result<MetaFile, String> {
    set_fields(home, target, role_note, max_workers, None)
}

/// Updates `role_note`, `max_workers`, and/or `display_name` for This Mac or a named alias in
/// `machine-meta.v2.json` and refreshes the `machine-meta.v1.json` downgrade shadow.
pub fn set_fields(
    home: &Path,
    target: &MetaTarget,
    role_note: Option<Option<String>>,
    max_workers: Option<Option<u32>>,
    display_name: Option<Option<String>>,
) -> Result<MetaFile, String> {
    let mut file = super::policy::load_v2(home)?;
    let (slot_role, slot_cap, slot_name) = match target {
        MetaTarget::ThisMac => {
            let p = &mut file.this_machine;
            (&mut p.role_note, &mut p.max_workers, &mut p.display_name)
        }
        MetaTarget::Alias { alias } => {
            super::valid_alias(alias)?;
            if !file.machines.contains_key(alias) && file.is_read_only(alias) {
                return Err(format!("unknown machine {alias}"));
            }
            let entry = file.machines.entry(alias.clone()).or_default();
            entry.policy.display_name = None;
            (
                &mut entry.policy.role_note,
                &mut entry.policy.max_workers,
                &mut entry.display_name,
            )
        }
    };
    if let Some(note_opt) = role_note {
        *slot_role = match note_opt {
            Some(raw) => validate_role_note(&raw)?,
            None => None,
        };
    }
    if let Some(cap_opt) = max_workers {
        *slot_cap = match cap_opt {
            Some(cap) => Some(validate_max_workers(cap)?),
            None => None,
        };
    }
    if let Some(name_opt) = display_name {
        *slot_name = match name_opt {
            Some(raw) => super::policy::validate_display_name(&raw)?,
            None => None,
        };
    }
    if let MetaTarget::Alias { alias } = target
        && file
            .machines
            .get(alias)
            .is_some_and(super::policy::MachineEntry::is_empty)
    {
        file.machines.remove(alias);
    }
    super::policy::save_v2(home, &file)?;
    Ok(file.to_v1_shadow())
}

// The flattened v2 metadata survives older writers and is removed when the alias is forgotten.
const PEER_ID: &str = "peer_machine_id";

pub(crate) fn learned_peer<'a>(
    file: &'a super::policy::MetaFileV2,
    alias: &str,
) -> Option<&'a str> {
    file.machines.get(alias)?.extra.get(PEER_ID)?.as_str()
}

/// The linked Macs that may write, off the registry lock: as `Sessions::remote_aliases`.
pub(crate) fn writable_links(home: &Path) -> Result<Vec<String>, String> {
    let settings = store::read_settings(&home.join("settings.json"));
    let settings: serde_json::Value = match settings {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
        Err(e) => return Err(e.to_string()),
    };
    let named = settings["machines"].as_object().into_iter().flatten();
    let mut all = super::known(home)?;
    all.extend(named.map(|(alias, _)| alias.clone()));
    let file = super::policy::load_v2(home)?;
    all.retain(|alias| !file.is_read_only(alias));
    Ok(all)
}
/// Is the Mac with this machine id linked here, with the right to write? Its id was learned over that link.
pub(crate) fn may_write(home: &Path, id: &str) -> Result<bool, String> {
    let file = super::policy::load_v2(home)?;
    let links = writable_links(home)?;
    Ok(links.iter().any(|a| learned_peer(&file, a) == Some(id)))
}

pub(super) fn save_peer(home: &Path, mut file: super::policy::MetaFileV2, alias: &str, id: &str) {
    if learned_peer(&file, alias) != Some(id) {
        file.machines
            .entry(alias.into())
            .or_default()
            .extra
            .insert(PEER_ID.into(), id.into());
        if let Err(error) = super::policy::save_v2(home, &file) {
            crate::digest::faults::record(
                home,
                crate::digest::faults::Place::Settings,
                format_args!("machine identity not saved: {error}"),
            );
        }
    }
}

/// Removes `alias` metadata and records a single idempotent cleanup notice if any projects had their
/// default machine reset to This Mac.
pub fn remove_machine(
    home: &Path,
    alias: &str,
    mut cleared_projects: Vec<String>,
    now_ms: u64,
) -> Result<Option<CleanupNotice>, String> {
    let mut file = super::policy::load_v2(home)?;
    let removed = file.machines.remove(alias).is_some();
    cleared_projects.sort();
    let notice = if !cleared_projects.is_empty() {
        let n = CleanupNotice {
            id: format!("rm-{alias}-{now_ms}"),
            machine: alias.to_string(),
            projects: cleared_projects,
            at_ms: now_ms,
        };
        file.notices.push(n.clone());
        if file.notices.len() > MAX_NOTICES {
            let drop = file.notices.len() - MAX_NOTICES;
            file.notices.drain(..drop);
        }
        Some(n)
    } else {
        None
    };
    if removed || notice.is_some() {
        super::policy::save_v2(home, &file)?;
    }
    Ok(notice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    struct ScratchDir(std::path::PathBuf);
    impl ScratchDir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir() -> Result<ScratchDir, std::io::Error> {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("meta-test-{}", store::new_id().unwrap()));
        std::fs::create_dir_all(&dir)?;
        Ok(ScratchDir(dir))
    }

    #[test]
    fn role_note_unicode_scalar_limit_and_control_rejection() {
        let exact_80: String = std::iter::repeat_n('가', 80).collect();
        assert_eq!(
            validate_role_note(&format!("  {exact_80}  ")).unwrap(),
            Some(exact_80)
        );
        let over_81: String = std::iter::repeat_n('가', 81).collect();
        assert!(validate_role_note(&over_81).is_err());

        assert_eq!(validate_role_note("   ").unwrap(), None);
        for bad in ["a\nb", "a\rb", "a\tb", "a\0b", "a\u{0085}b", "a\u{007f}b"] {
            assert!(
                validate_role_note(bad).is_err(),
                "expected error for {bad:?}"
            );
        }
    }

    #[test]
    fn max_workers_bounds() {
        assert!(validate_max_workers(0).is_err());
        assert_eq!(validate_max_workers(1).unwrap(), 1);
        assert_eq!(validate_max_workers(64).unwrap(), 64);
        assert!(validate_max_workers(65).is_err());
    }

    #[test]
    fn this_mac_and_literal_self_alias_do_not_collide() {
        let dir = tempdir().unwrap();
        set(
            dir.path(),
            &MetaTarget::ThisMac,
            Some(Some("Local Mini".into())),
            Some(Some(4)),
        )
        .unwrap();
        set(
            dir.path(),
            &MetaTarget::Alias {
                alias: "self".into(),
            },
            Some(Some("SSH host literally named self".into())),
            Some(Some(2)),
        )
        .unwrap();
        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded.this_mac.role_note.as_deref(), Some("Local Mini"));
        assert_eq!(loaded.this_mac.max_workers, Some(4));
        assert_eq!(
            loaded.for_alias("self").role_note.as_deref(),
            Some("SSH host literally named self")
        );
        assert_eq!(loaded.for_alias("self").max_workers, Some(2));
    }

    #[test]
    fn corrupt_or_symlink_sidecar_fails_closed() {
        let dir = tempdir().unwrap();
        fs::write(path(dir.path()), b"{not valid json").unwrap();
        assert!(load(dir.path()).is_err());
        assert!(
            set(
                dir.path(),
                &MetaTarget::ThisMac,
                Some(Some("note".into())),
                None
            )
            .is_err()
        );
        // Corrupt file was not silently overwritten.
        assert_eq!(fs::read(path(dir.path())).unwrap(), b"{not valid json");

        let dir2 = tempdir().unwrap();
        let outside = dir2.path().join("outside.json");
        fs::write(&outside, br#"{"version":1}"#).unwrap();
        std::os::unix::fs::symlink(&outside, path(dir2.path())).unwrap();
        assert!(load(dir2.path()).is_err());
    }

    #[test]
    fn remove_machine_emits_single_idempotent_notice_only_when_projects_cleared() {
        let dir = tempdir().unwrap();
        set(
            dir.path(),
            &MetaTarget::Alias {
                alias: "macbook".into(),
            },
            Some(Some("Travel laptop".into())),
            Some(Some(3)),
        )
        .unwrap();

        // No projects -> no notice.
        let n0 = remove_machine(dir.path(), "macbook", vec![], 1000).unwrap();
        assert!(n0.is_none());
        assert!(load(dir.path()).unwrap().notices.is_empty());

        // Multiple projects (including two sharing a basename) -> single notice; empty replay adds none;
        // later removal of the same alias emits a fresh notice with the new timestamp.
        let n1 = remove_machine(
            dir.path(),
            "macbook",
            vec!["beta".into(), "alpha".into(), "alpha".into()],
            2000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(n1.projects, vec!["alpha", "alpha", "beta"]);
        assert!(
            remove_machine(dir.path(), "macbook", vec![], 2500)
                .unwrap()
                .is_none()
        );
        assert_eq!(load(dir.path()).unwrap().notices.len(), 1);
        let n2 = remove_machine(
            dir.path(),
            "macbook",
            vec!["alpha".into(), "beta".into()],
            3000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(n2.at_ms, 3000);
        assert_ne!(n2.id, n1.id);
        assert_eq!(load(dir.path()).unwrap().notices.len(), 2);
    }

    #[test]
    fn downgrade_safety_legacy_settings_untouched_and_parseable() {
        let dir = tempdir().unwrap();
        let legacy_settings = br#"{"machines":{"macbook":{"projects":{},"host":"macbook.local","user":null,"port":null}}}"#;
        fs::write(dir.path().join("settings.json"), legacy_settings).unwrap();

        set(
            dir.path(),
            &MetaTarget::Alias {
                alias: "macbook".into(),
            },
            Some(Some("Build box".into())),
            Some(Some(8)),
        )
        .unwrap();

        // settings.json stays byte-identical and parses under strict pre-SET-2 Config.
        assert_eq!(
            fs::read(dir.path().join("settings.json")).unwrap(),
            legacy_settings
        );
        let parsed: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
        let _cfg: BTreeMap<String, crate::machines::Config> =
            serde_json::from_value(parsed["machines"].clone()).unwrap();
    }
}
