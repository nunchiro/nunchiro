//! Pure Hands app security kernel: immutable hard denylist and code-signed
//! `(bundle_id, team_id)` allowlist evaluation (ADR 0003).
//!
//! Runs `#![no_std]` + `alloc` with zero I/O, zero OS calls, and fail-closed defaults:
//! - Hard-denied apps can NEVER be allowlisted or targeted, regardless of case, helper suffix,
//!   symlinked bundle path, or allowlist configuration.
//! - Personal browsers are denied by default unless explicitly opted in via `allow_browser: true`
//!   and never if they also match the immutable hard denylist.
//! - Every allowlisted app requires both a valid `bundle_id` and a valid `team_id`
//!   (10-character uppercase alphanumeric Apple Developer Team ID, or `"APPLE"` for Apple
//!   platform-signed apps verified against `anchor apple`). Empty or wildcard team IDs are refused.
use alloc::string::{String, ToString};
use core::fmt;

/// Sentinel team identifier for first-party Apple platform binaries verified against
/// `anchor apple` (which carry no third-party 10-character Team ID).
pub const APPLE_PLATFORM_TEAM_ID: &str = "APPLE";

const MAX_BUNDLE_ID_LEN: usize = 255;
const DEVELOPER_TEAM_ID_LEN: usize = 10;

/// Immutable refusal category for a hard-denied target application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DenyCategory {
    NunchiroSelf,
    PasswordManager,
    KeychainAccess,
    SystemSettings,
    TerminalEmulator,
    SystemSecurityDialog,
    Tailscale,
}

impl DenyCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NunchiroSelf => "nunchiro_self",
            Self::PasswordManager => "password_manager",
            Self::KeychainAccess => "keychain_access",
            Self::SystemSettings => "system_settings",
            Self::TerminalEmulator => "terminal_emulator",
            Self::SystemSecurityDialog => "system_security_dialog",
            Self::Tailscale => "tailscale",
        }
    }
}

/// Typed policy refusal returned when validating an allowlist entry or target process identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandsPolicyRefusal {
    InvalidBundleId,
    InvalidTeamId,
    HardDenied(DenyCategory),
    BrowserNotOptedIn,
    UnsignedOrMissingIdentity,
    NotAllowlisted,
}

impl HandsPolicyRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidBundleId => "invalid_bundle_id",
            Self::InvalidTeamId => "invalid_team_id",
            Self::HardDenied(_) => "hard_denied",
            Self::BrowserNotOptedIn => "browser_not_opted_in",
            Self::UnsignedOrMissingIdentity => "unsigned_or_missing_identity",
            Self::NotAllowlisted => "not_allowlisted",
        }
    }
}

impl fmt::Display for HandsPolicyRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBundleId => write!(f, "invalid bundle_id"),
            Self::InvalidTeamId => write!(
                f,
                "invalid team_id (expected 10-char uppercase alphanumeric Team ID or APPLE)"
            ),
            Self::HardDenied(cat) => {
                write!(
                    f,
                    "app is on the immutable hard denylist ({})",
                    cat.as_str()
                )
            }
            Self::BrowserNotOptedIn => {
                write!(f, "personal browser requires explicit allow_browser opt-in")
            }
            Self::UnsignedOrMissingIdentity => {
                write!(
                    f,
                    "target process is unsigned or missing verified bundle/team identity"
                )
            }
            Self::NotAllowlisted => {
                write!(
                    f,
                    "app (bundle_id, team_id) pair is not on the owner allowlist"
                )
            }
        }
    }
}

/// Verified identity facts for a candidate target application or process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppIdentity<'a> {
    pub bundle_id: Option<&'a str>,
    pub team_id: Option<&'a str>,
    pub app_name: Option<&'a str>,
    pub executable_name: Option<&'a str>,
    pub is_apple_platform: bool,
}

/// Owner-configured allowlist record requiring both `bundle_id` and `team_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedAppEntry {
    pub bundle_id: String,
    pub team_id: String,
    pub electron: bool,
    pub allow_browser: bool,
}

/// Non-`Clone` consuming permit proving a target app passed both the immutable hard denylist
/// and code-signed `(bundle_id, team_id)` allowlist evaluation.
#[must_use = "a HandsAppPermit must be consumed when dispatching an AX verb"]
#[derive(Debug, PartialEq, Eq)]
pub struct HandsAppPermit {
    bundle_id: String,
    team_id: String,
    electron: bool,
}

impl HandsAppPermit {
    fn new(bundle_id: String, team_id: String, electron: bool) -> Self {
        Self {
            bundle_id,
            team_id,
            electron,
        }
    }

    pub fn bundle_id(&self) -> &str {
        &self.bundle_id
    }

    pub fn team_id(&self) -> &str {
        &self.team_id
    }

    pub const fn electron(&self) -> bool {
        self.electron
    }
}

/// Validates a macOS reverse-DNS bundle identifier (no wildcards, whitespace, or control chars).
pub fn is_valid_bundle_id(bundle_id: &str) -> bool {
    let bytes = bundle_id.as_bytes();
    if bytes.is_empty()
        || bytes.len() > MAX_BUNDLE_ID_LEN
        || !bytes.contains(&b'.')
        || bytes.first() == Some(&b'.')
        || bytes.last() == Some(&b'.')
        || bundle_id.contains("..")
    {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Validates an Apple Team ID (`[A-Z0-9]{10}`) or the explicit `"APPLE"` platform anchor token.
/// Rejects empty strings, wildcards, whitespace, quotes, and arbitrary strings.
pub fn is_valid_team_id(team_id: &str) -> bool {
    if team_id == APPLE_PLATFORM_TEAM_ID {
        return true;
    }
    let bytes = team_id.as_bytes();
    bytes.len() == DEVELOPER_TEAM_ID_LEN
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Canonicalizes an executable/app display name for denylist comparison:
/// takes the final path component, lowercases ASCII, trims whitespace, removes `.app`,
/// and strips Electron/Chromium helper and launcher suffixes.
fn normalize_name(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim()
        .to_ascii_lowercase();
    let without_app = base.strip_suffix(".app").unwrap_or(&base).trim();
    for marker in [" browser helper", " login helper", " helper", " launcher"] {
        if let Some(idx) = without_app.find(marker) {
            return without_app[..idx].trim().to_string();
        }
    }
    for suffix in ["-helper", "-launcher"] {
        if let Some(stripped) = without_app.strip_suffix(suffix) {
            return stripped.trim().to_string();
        }
    }
    without_app.to_string()
}

fn bundle_matches_exact_or_child(lower_bundle: &str, pattern: &str) -> bool {
    if lower_bundle == pattern {
        return true;
    }
    if let Some(rest) = lower_bundle.strip_prefix(pattern) {
        return rest.starts_with('.') || rest.starts_with('-');
    }
    false
}

fn check_bundle_denylist(lower_bundle: &str) -> Option<DenyCategory> {
    const NUNCHIRO_BUNDLES: &[&str] = &["dev.nunchiro"];
    const PASSWORD_BUNDLES: &[&str] = &[
        "com.apple.passwords",
        "com.1password.1password",
        "com.1password",
        "com.agilebits.onepassword",
        "com.agilebits.onepassword4",
        "com.agilebits.onepassword7",
        "com.agilebits.onepassword-osx",
        "2bua8c4s2c.com.agilebits.onepassword",
        "2bua8c4s2c.com.agilebits.onepassword7",
        "2bua8c4s2c.com.agilebits.onepassword-osx",
        "com.bitwarden.desktop",
        "com.bitwarden",
        "org.keepassxc.keepassxc",
        "org.keepassxc",
        "com.dashlane.dashlane",
        "com.dashlane",
        "com.lastpass.lastpass",
        "com.lastpass",
        "in.sinew.enpass",
        "in.sinew.enpass-desktop",
        "me.proton.pass",
        "ch.protonmail.pass",
        "com.hicknhacksoftware.macpass",
        "com.strongboxsafe.strongbox",
        "com.strongboxsafe",
        "com.markmcguill.strongbox",
        "com.keepersecurity.passwordmanager",
        "com.nordpass.macos",
        "com.nordsec.nordpass",
        "com.siber.roboform",
        "com.sibersystems.roboformmac",
        "com.keepassium.mac",
        "com.keepassium",
        "com.outercorner.secrets",
        "com.mseven.msecuremac",
        "com.mseven.msecure",
    ];
    const KEYCHAIN_BUNDLES: &[&str] = &["com.apple.keychainaccess"];
    const SETTINGS_BUNDLES: &[&str] = &[
        "com.apple.systempreferences",
        "com.apple.systemsettings",
        "com.apple.settings",
    ];
    const TERMINAL_BUNDLES: &[&str] = &[
        "com.apple.terminal",
        "com.googlecode.iterm2",
        "com.mitchellh.ghostty",
        "com.github.wez.wezterm",
        "org.alacritty",
        "io.alacritty",
        "net.kovidgoyal.kitty",
        "dev.warp.warp",
        "co.zeit.hyper",
        "org.tabby",
        "org.eugeny.tabby",
        "com.raphaelamorim.rio",
        "com.rio.terminal",
    ];
    const SYSTEM_DIALOG_BUNDLES: &[&str] = &[
        "com.apple.securityagent",
        "com.apple.coreservices.uiagent",
        "com.apple.usernotificationcenter",
        "com.apple.tcc",
        "com.apple.systemuiserver",
        "com.apple.loginwindow",
        "com.apple.authorizationhosthelper",
        "com.apple.localauthentication.remoteui",
        "com.apple.localauthenticationremoteui",
        "com.apple.osduihelper",
        "com.apple.universalaccessauthwarn",
        "com.apple.security.authtrampoline",
        "com.apple.coreauthui",
        "com.apple.authorizationpromptservice",
        "com.apple.authenticationservicescore",
    ];
    const TAILSCALE_BUNDLES: &[&str] = &["io.tailscale.ipn.macsys", "io.tailscale.ipn.macos"];

    let groups: &[(&[&str], DenyCategory)] = &[
        (NUNCHIRO_BUNDLES, DenyCategory::NunchiroSelf),
        (PASSWORD_BUNDLES, DenyCategory::PasswordManager),
        (KEYCHAIN_BUNDLES, DenyCategory::KeychainAccess),
        (SETTINGS_BUNDLES, DenyCategory::SystemSettings),
        (TERMINAL_BUNDLES, DenyCategory::TerminalEmulator),
        (SYSTEM_DIALOG_BUNDLES, DenyCategory::SystemSecurityDialog),
        (TAILSCALE_BUNDLES, DenyCategory::Tailscale),
    ];
    for (patterns, cat) in groups {
        if patterns
            .iter()
            .any(|p| bundle_matches_exact_or_child(lower_bundle, p))
        {
            return Some(*cat);
        }
    }
    None
}

fn check_name_denylist(norm_name: &str) -> Option<DenyCategory> {
    if norm_name.is_empty() {
        return None;
    }
    const NUNCHIRO_NAMES: &[&str] = &[
        "nunchiro",
        "nunchiro rc",
        "nunchiro hands",
        "nunchiro-hands",
        "nunchiro-app",
    ];
    const PASSWORD_NAMES: &[&str] = &[
        "passwords",
        "1password",
        "1password 7",
        "1password 8",
        "bitwarden",
        "keepassxc",
        "keepassx",
        "dashlane",
        "lastpass",
        "enpass",
        "proton pass",
        "protonpass",
        "macpass",
        "strongbox",
        "keeper",
        "keeper password manager",
        "nordpass",
        "roboform",
        "keepassium",
        "msecure",
    ];
    const KEYCHAIN_NAMES: &[&str] = &["keychain access", "keychainaccess"];
    const SETTINGS_NAMES: &[&str] = &[
        "system settings",
        "system preferences",
        "systempreferences",
        "systemsettings",
    ];
    const TERMINAL_NAMES: &[&str] = &[
        "terminal",
        "iterm",
        "iterm2",
        "ghostty",
        "wezterm",
        "wezterm-gui",
        "alacritty",
        "kitty",
        "warp",
        "hyper",
        "tabby",
        "rio",
    ];
    const SYSTEM_DIALOG_NAMES: &[&str] = &[
        "securityagent",
        "coreservicesuiagent",
        "usernotificationcenter",
        "tcc",
        "tccd",
        "systemuiserver",
        "loginwindow",
        "authorizationhosthelper",
        "localauthenticationremoteui",
        "osduihelper",
        "universalaccessauthwarn",
        "authtrampoline",
        "coreauthui",
        "authorizationpromptservice",
        "authenticationservicesagent",
    ];
    const TAILSCALE_NAMES: &[&str] = &[
        "tailscale",
        "tailscaled",
        "io.tailscale.ipn.macsys",
        "io.tailscale.ipn.macos",
    ];

    let groups: &[(&[&str], DenyCategory)] = &[
        (NUNCHIRO_NAMES, DenyCategory::NunchiroSelf),
        (PASSWORD_NAMES, DenyCategory::PasswordManager),
        (KEYCHAIN_NAMES, DenyCategory::KeychainAccess),
        (SETTINGS_NAMES, DenyCategory::SystemSettings),
        (TERMINAL_NAMES, DenyCategory::TerminalEmulator),
        (SYSTEM_DIALOG_NAMES, DenyCategory::SystemSecurityDialog),
        (TAILSCALE_NAMES, DenyCategory::Tailscale),
    ];
    for (names, cat) in groups {
        if names.contains(&norm_name) {
            return Some(*cat);
        }
    }
    None
}

/// Pure, immutable hard denylist. Always evaluated BEFORE any allowlist lookup.
/// Matches case-insensitively on bundle IDs (including sub-bundles), app names, and executable
/// basenames (including Electron/Chromium helper sub-processes).
pub fn check_hard_denylist(id: &AppIdentity<'_>) -> Option<DenyCategory> {
    if let Some(bundle) = id.bundle_id {
        let lower = bundle.trim().to_ascii_lowercase();
        if let Some(cat) = check_bundle_denylist(&lower) {
            return Some(cat);
        }
        // Also catch system/security dialog daemons regardless of vendor prefix.
        if let Some(tail) = lower.rsplit('.').next()
            && matches!(
                check_name_denylist(tail),
                Some(DenyCategory::SystemSecurityDialog)
            )
        {
            return Some(DenyCategory::SystemSecurityDialog);
        }
    }
    for candidate in [id.app_name, id.executable_name].into_iter().flatten() {
        let norm = normalize_name(candidate);
        if let Some(cat) = check_name_denylist(&norm) {
            return Some(cat);
        }
    }
    None
}

/// Returns `true` for the Apple apps that hold the owner's personal data. A bot reads them only with `private` Reach, and
/// a plain chat's card says so.
pub fn holds_personal_data(bundle_id: &str) -> bool {
    const APPS: &[&str] = &[
        "com.apple.mail",
        "com.apple.mobilesms",
        "com.apple.ichat",
        "com.apple.notes",
        "com.apple.ical",
        "com.apple.reminders",
        "com.apple.addressbook",
        "com.apple.photos",
    ];
    APPS.contains(&bundle_id.trim().to_ascii_lowercase().as_str())
}

/// Returns `true` when `id` identifies a personal web browser (fail-closed by default unless
/// explicitly opted in via `AllowedAppEntry::allow_browser = true`).
pub fn is_personal_browser(id: &AppIdentity<'_>) -> bool {
    const BROWSER_BUNDLES: &[&str] = &[
        "com.apple.safari",
        "com.apple.safaritechnologypreview",
        "com.google.chrome",
        "org.mozilla.firefox",
        "org.mozilla.firefoxdeveloperedition",
        "org.mozilla.nightly",
        "company.thebrowser.browser",
        "com.brave.browser",
        "com.microsoft.edgemac",
        "company.thebrowser.dia",
        "com.kagi.kagimacos",
        "com.vivaldi.vivaldi",
        "com.operasoftware.opera",
        "com.operasoftware.operagx",
        "app.zen-browser.zen",
        "app.zen-browser",
        "io.github.zen-browser.zen",
        "org.chromium.chromium",
        "com.duckduckgo.macos.browser",
        "org.torproject.torbrowser",
        "org.mozilla.librewolf",
        "ai.perplexity.comet",
        "com.openai.atlas",
    ];
    const BROWSER_NAMES: &[&str] = &[
        "safari",
        "safari technology preview",
        "google chrome",
        "google chrome canary",
        "google chrome beta",
        "google chrome dev",
        "chrome",
        "firefox",
        "firefox nightly",
        "firefox developer edition",
        "arc",
        "brave",
        "brave browser",
        "microsoft edge",
        "edge",
        "dia",
        "orion",
        "vivaldi",
        "opera",
        "opera gx",
        "zen",
        "zen browser",
        "chromium",
        "duckduckgo",
        "tor browser",
        "librewolf",
        "comet",
        "chatgpt atlas",
    ];

    if let Some(bundle) = id.bundle_id {
        let lower = bundle.trim().to_ascii_lowercase();
        if BROWSER_BUNDLES
            .iter()
            .any(|p| bundle_matches_exact_or_child(&lower, p))
        {
            return true;
        }
    }
    for candidate in [id.app_name, id.executable_name].into_iter().flatten() {
        let norm = normalize_name(candidate);
        if BROWSER_NAMES.contains(&norm.as_str()) {
            return true;
        }
    }
    false
}

/// Validates an owner allowlist entry before persistence or use.
/// Denylist always wins over allowlist; empty/wildcard `team_id` is refused.
pub fn validate_allowlist_entry(entry: &AllowedAppEntry) -> Result<(), HandsPolicyRefusal> {
    if !is_valid_bundle_id(&entry.bundle_id) {
        return Err(HandsPolicyRefusal::InvalidBundleId);
    }
    if !is_valid_team_id(&entry.team_id) {
        return Err(HandsPolicyRefusal::InvalidTeamId);
    }
    let probe = AppIdentity {
        bundle_id: Some(&entry.bundle_id),
        team_id: Some(&entry.team_id),
        app_name: None,
        executable_name: None,
        is_apple_platform: entry.team_id == APPLE_PLATFORM_TEAM_ID,
    };
    if let Some(cat) = check_hard_denylist(&probe) {
        return Err(HandsPolicyRefusal::HardDenied(cat));
    }
    if is_personal_browser(&probe) && !entry.allow_browser {
        return Err(HandsPolicyRefusal::BrowserNotOptedIn);
    }
    Ok(())
}

/// Decides whether a live verified target app may receive a closed AX verb under `allowlist`.
///
/// Order of enforcement (fail-closed):
/// 1. Immutable hard denylist (always wins, even if an entry exists in `allowlist`).
/// 2. Verified code-signing identity (`bundle_id` + either Apple platform anchor or valid `team_id`).
/// 3. Exact case-insensitive `bundle_id` + exact `team_id` match in `allowlist`.
/// 4. Personal browser opt-in check (`allow_browser == true`).
pub fn decide_target_app(
    target: &AppIdentity<'_>,
    allowlist: &[AllowedAppEntry],
) -> Result<HandsAppPermit, HandsPolicyRefusal> {
    if let Some(cat) = check_hard_denylist(target) {
        return Err(HandsPolicyRefusal::HardDenied(cat));
    }
    let Some(bundle_id) = target.bundle_id.filter(|b| is_valid_bundle_id(b)) else {
        return Err(HandsPolicyRefusal::UnsignedOrMissingIdentity);
    };
    let effective_team = if target.is_apple_platform && target.team_id.is_none() {
        APPLE_PLATFORM_TEAM_ID
    } else if let Some(team) = target.team_id.filter(|t| is_valid_team_id(t)) {
        if team == APPLE_PLATFORM_TEAM_ID && !target.is_apple_platform {
            return Err(HandsPolicyRefusal::UnsignedOrMissingIdentity);
        }
        team
    } else {
        return Err(HandsPolicyRefusal::UnsignedOrMissingIdentity);
    };

    let matched = allowlist.iter().find(|entry| {
        validate_allowlist_entry(entry).is_ok()
            && entry.bundle_id.eq_ignore_ascii_case(bundle_id)
            && entry.team_id == effective_team
    });
    let Some(entry) = matched else {
        return Err(HandsPolicyRefusal::NotAllowlisted);
    };
    if is_personal_browser(target) && !entry.allow_browser {
        return Err(HandsPolicyRefusal::BrowserNotOptedIn);
    }
    Ok(HandsAppPermit::new(
        entry.bundle_id.clone(),
        entry.team_id.clone(),
        entry.electron,
    ))
}
