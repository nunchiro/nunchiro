//! Bundled known ACP agents and native service providers (`known.toml`).
use super::Setup;
use std::sync::OnceLock;

/// Raw deserialized entry from `known.toml`, validated into [`KnownEntry`] on load.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KnownRaw {
    name: String,
    label: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: Vec<String>,
    install_url: String,
    /// Ticket 358: the tool's docs and source pages, when confirmed. Only ever from this bundled table.
    #[serde(default)]
    docs_url: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    acp: Option<bool>,
    /// Native API/OAuth service (e.g. OpenRouter): listed with its own display name, never an ACP executable.
    #[serde(default)]
    service: bool,
    #[serde(flatten)]
    setup: Setup,
}

/// Validated executable agent entry from `known.toml`.
pub(crate) struct KnownAgent {
    pub(crate) name: String,
    pub(crate) label: String,
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<String>,
    pub(crate) install_url: String,
    pub(crate) docs_url: Option<String>,
    pub(crate) source_url: Option<String>,
    pub(crate) acp: bool,
    pub(crate) setup: Setup,
}

/// Validated non-executable service entry from `known.toml` (no fake ACP command).
pub(crate) struct KnownService {
    pub(crate) name: String,
    pub(crate) label: String,
    pub(crate) install_url: String,
    pub(crate) docs_url: Option<String>,
    pub(crate) source_url: Option<String>,
    pub(crate) setup: Setup,
}

/// A terminal-only, ACP agent, or native service offered by Settings > Providers (`known.toml`, bundled, never fetched).
pub(crate) enum KnownEntry {
    Agent(KnownAgent),
    Service(KnownService),
}

impl KnownEntry {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Agent(a) => &a.name,
            Self::Service(s) => &s.name,
        }
    }
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Agent(a) => &a.label,
            Self::Service(s) => &s.label,
        }
    }
    pub(crate) fn command(&self) -> Option<&str> {
        match self {
            Self::Agent(a) => Some(&a.command),
            Self::Service(_) => None,
        }
    }
    pub(crate) fn install_url(&self) -> &str {
        match self {
            Self::Agent(a) => &a.install_url,
            Self::Service(s) => &s.install_url,
        }
    }
    pub(crate) fn docs_url(&self) -> Option<&str> {
        match self {
            Self::Agent(a) => a.docs_url.as_deref(),
            Self::Service(s) => s.docs_url.as_deref(),
        }
    }
    pub(crate) fn source_url(&self) -> Option<&str> {
        match self {
            Self::Agent(a) => a.source_url.as_deref(),
            Self::Service(s) => s.source_url.as_deref(),
        }
    }
    pub(crate) fn setup(&self) -> &Setup {
        match self {
            Self::Agent(a) => &a.setup,
            Self::Service(s) => &s.setup,
        }
    }
    pub(crate) fn is_service(&self) -> bool {
        matches!(self, Self::Service(_))
    }
    #[cfg(test)]
    pub(crate) fn is_acp_agent(&self) -> bool {
        matches!(self, Self::Agent(a) if a.acp)
    }
}

fn validate_known(raw: KnownRaw) -> Result<KnownEntry, String> {
    if raw.service {
        if raw.command.as_deref().is_some_and(|c| !c.is_empty()) || !raw.args.is_empty() {
            return Err(format!(
                "known.toml service {:?} must not define a command or args",
                raw.name
            ));
        }
        if raw.acp == Some(true) {
            return Err(format!(
                "known.toml service {:?} must not set acp = true",
                raw.name
            ));
        }
        return Ok(KnownEntry::Service(KnownService {
            name: raw.name,
            label: raw.label,
            install_url: raw.install_url,
            docs_url: raw.docs_url,
            source_url: raw.source_url,
            setup: raw.setup,
        }));
    }
    let command = raw
        .command
        .filter(|c| !c.is_empty())
        .ok_or_else(|| format!("known.toml agent {:?} requires command", raw.name))?;
    let acp = raw
        .acp
        .ok_or_else(|| format!("known.toml agent {:?} requires acp", raw.name))?;
    Ok(KnownEntry::Agent(KnownAgent {
        name: raw.name,
        label: raw.label,
        command,
        args: raw.args,
        env: raw.env,
        install_url: raw.install_url,
        docs_url: raw.docs_url,
        source_url: raw.source_url,
        acp,
        setup: raw.setup,
    }))
}

pub(crate) fn parse_known_toml(text: &str) -> Result<Vec<KnownEntry>, String> {
    #[derive(serde::Deserialize)]
    struct KnownFile {
        known: Vec<KnownRaw>,
    }
    let file: KnownFile = toml::from_str(text).map_err(|e| format!("known.toml: {e}"))?;
    file.known.into_iter().map(validate_known).collect()
}

pub(crate) fn known() -> &'static [KnownEntry] {
    static KNOWN: OnceLock<Vec<KnownEntry>> = OnceLock::new();
    KNOWN.get_or_init(|| parse_known_toml(include_str!("known.toml")).expect("known.toml parses"))
}

/// True when `name` is a bundled non-executable service provider (e.g. `openrouter`).
pub(crate) fn is_known_service(name: &str) -> bool {
    known().iter().any(|k| k.name() == name && k.is_service())
}
