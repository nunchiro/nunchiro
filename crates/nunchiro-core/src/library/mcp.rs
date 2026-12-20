//! Local stdio presets. There is deliberately no arbitrary argv, URL, header or literal environment field.
use crate::{store, team::grants::valid_mcp_name};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const INVALID: &str = "mcp_catalog_invalid";
pub const DENIED: &str = "mcp_grant_denied";

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Reference {
    Env(String),
    Keychain(String),
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Server {
    command: PathBuf,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    env: BTreeMap<String, Reference>,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct Catalog(BTreeMap<String, Server>);

fn variable(s: &str) -> bool {
    s.len() <= 128
        && s.starts_with(|c: char| c.is_ascii_uppercase())
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !["NUNCHIRO_", "DYLD_", "LD_"]
            .iter()
            .any(|prefix| s.starts_with(prefix))
}
impl Catalog {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let catalog: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        for (name, s) in &catalog.0 {
            if !valid_mcp_name(name)
                || !s.command.is_absolute()
                || s.command
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
                || !s
                    .command
                    .to_string_lossy()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
                || !s
                    .env
                    .iter()
                    .all(|(k, Reference::Env(v) | Reference::Keychain(v))| {
                        variable(k) && variable(v)
                    })
            {
                return Err("mcp_catalog_invalid".into());
            }
        }
        Ok(catalog)
    }
    pub fn save(home: &Path, bytes: &[u8]) -> Result<(), String> {
        let catalog = Self::parse(bytes)?;
        store::private_dir(&home.join("library"))?;
        store::atomic_write(
            &home.join("library/mcp.json"),
            &serde_json::to_vec(&catalog).map_err(|_| INVALID)?,
        )
    }
    pub fn load(home: &Path) -> Result<Self, String> {
        match store::read_regular(&home.join("library/mcp.json")) {
            Ok(bytes) => Self::parse(&bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            _ => Err(INVALID.into()),
        }
    }
    pub fn read_only(&self, name: &str) -> Option<bool> {
        self.0.get(name).map(|s| s.read_only)
    }
    pub fn readers(&self) -> impl Iterator<Item = String> + '_ {
        self.0
            .iter()
            .filter(|(_, v)| v.read_only)
            .map(|(n, _)| n.clone())
    }
    pub(crate) fn materialize(
        &self,
        home: &Path,
        id: &str,
        names: &[String],
    ) -> Result<PathBuf, String> {
        if !store::valid_id(id) {
            return Err("mcp_grant_denied".into());
        }
        let mut servers = BTreeMap::new();
        for name in names {
            let s = self.0.get(name).ok_or(DENIED)?;
            let mut env = BTreeMap::new();
            for (k, v) in &s.env {
                let value = match v {
                    Reference::Env(key) => std::env::var(key).ok(),
                    Reference::Keychain(key) => {
                        crate::start_secrets::keychain(|k| std::env::var(k).ok())
                            .and_then(|path| crate::start_secrets::load(&path, home))
                            .and_then(|mut values| values.remove(key))
                    }
                }
                .filter(|v| !v.is_empty())
                .ok_or(DENIED)?;
                env.insert(k, value);
            }
            servers.insert(name, serde_json::json!({"command":s.command,"env":env}));
        }
        let path = file(home, id);
        let bytes =
            serde_json::to_vec(&serde_json::json!({"mcpServers":servers})).map_err(|_| INVALID)?;
        store::atomic_write(&path, &bytes).map_err(|_| INVALID)?;
        Ok(path)
    }
}
pub(crate) fn file(home: &Path, id: &str) -> PathBuf {
    home.join(format!("mcp-{id}.json"))
}
pub(crate) fn cleanup(home: &Path, id: &str) {
    if store::valid_id(id) {
        let _ = fs::remove_file(file(home, id));
    }
}

#[test]
fn scoped_worker_catalog() {
    let invalid = [
        ("/usr/bin/../../tmp/evil", "TOKEN"),
        ("/bin/tool", "DYLD_INSERT_LIBRARIES"),
        ("/bin/tool", "LD_PRELOAD"),
    ]
    .map(|(command, key)| {
        let value = serde_json::json!({"tool":{"command":command,"env":{(key):{"env":"TOKEN"}}}});
        Catalog::parse(value.to_string().as_bytes()).is_err()
    });
    assert_eq!(invalid, [true; 3]);
}
