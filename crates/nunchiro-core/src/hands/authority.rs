//! What the owner decided in advance about Mac apps: each app's profile, which bots start in it on their own, and the
//! buttons that no longer ask. Every one of these removes a question, so the file that holds them
//! (`<home>/hands-authority.json`) is sealed: an HMAC over the whole body and the home's path, with the key and the
//! newest revision in a Keychain item that only this executable reads.
//!
//! The seal stops a file edit, an old copy put back, and a file from another home. Anything that does not verify reads
//! as no decision at all: `Careful`, no bot grant, no remembered button. It does not stop a program signed by the same
//! team, which can replace the key (ADR 0007).
//!
//! The key is read once, at core start: after an app update the running core is no longer the program on disk, and the
//! Keychain refuses it.
use super::allowlist::{AllowedAppRecord, AllowlistStore, verify_secure_home_dir};
use crate::start_secrets::{self, Kept};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::{HandVerb, HandsRefusalCode};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const AUTHORITY_FILE: &str = "hands-authority.json";
const SERVICE: &str = "Nunchiro Mac app settings (core only)";
const VERSION: u64 = 1;
/// More entries than any owner sets by hand: a list that long is a loop, not a choice.
const ENTRIES_MAX: usize = 500;

/// The allowlist record an entry was made for. An app that was removed and allowed again, or that another team signs
/// now, is another record, so nothing old comes back with it.
#[derive(Debug, Clone, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppKey {
    pub bundle_id: String,
    pub team_id: String,
    pub allowed_at_ms: u64,
}

impl PartialEq for AppKey {
    fn eq(&self, other: &Self) -> bool {
        self.bundle_id.eq_ignore_ascii_case(&other.bundle_id)
            && self.team_id == other.team_id
            && self.allowed_at_ms == other.allowed_at_ms
    }
}

impl AppKey {
    pub fn of(app: &AllowedAppRecord) -> Self {
        Self {
            bundle_id: app.bundle_id.to_ascii_lowercase(),
            team_id: app.team_id.clone(),
            allowed_at_ms: app.added_at_ms,
        }
    }

    fn is(&self, app: &AllowedAppRecord) -> bool {
        self.bundle_id.eq_ignore_ascii_case(&app.bundle_id)
            && self.team_id == app.team_id
            && self.allowed_at_ms == app.added_at_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppSetting {
    pub app: AppKey,
    pub profile: HandsProfile,
    /// Where "Read window text" starts. `None`: the owner never chose here, and the app's own
    /// record (`AllowedAppRecord::text_off`) says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_text: Option<bool>,
}

/// A bot the owner put on an app. `auto`: it starts there without a card, one budget per run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotGrant {
    pub bot: String,
    pub app: AppKey,
    pub auto: bool,
}

/// One button or menu item, by everything about it that does not change from one use to the next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlId {
    pub menu: bool,
    pub role: String,
    pub subrole: String,
    pub identifier: String,
    pub action: String,
    pub labels: Vec<String>,
    pub menu_path: Vec<String>,
    pub container: Vec<(String, String)>,
    /// The same word in another window or group is another button. A window whose title follows its document asks again
    /// with each new one.
    pub container_title: String,
    pub parent_role: String,
}

impl ControlId {
    /// `None` for a control that has no lasting identity of its own: a value, or a button of one row of a list, which
    /// acts on another thing in the next row.
    pub(super) fn of(verb: &HandVerb, live: &super::step::LiveElementWitness) -> Option<Self> {
        let menu_path = match verb {
            HandVerb::Press { .. } => Vec::new(),
            HandVerb::Menu { path, .. } => path.clone(),
            _ => return None,
        };
        if !live.target_ancestors.is_empty() {
            return None;
        }
        let mut container = vec![(live.container_role.clone(), live.container_subrole.clone())];
        container.extend(live.container_path.iter().cloned());
        let labels = [
            &live.title,
            &live.label,
            &live.linked_label,
            &live.description,
        ];
        Some(Self {
            menu: matches!(verb, HandVerb::Menu { .. }),
            role: live.role.clone(),
            subrole: live.subrole.clone(),
            identifier: live.identifier.clone(),
            action: live.action_id.clone(),
            labels: labels.into_iter().cloned().collect(),
            menu_path,
            container,
            container_title: live.container_title.clone(),
            parent_role: live.parent_role.clone(),
        })
    }

    /// The words the owner knows the control by.
    pub fn name(&self) -> String {
        if self.menu {
            return self.menu_path.join(" > ");
        }
        let label = self.labels.iter().find(|l| !l.trim().is_empty());
        label.cloned().unwrap_or_else(|| self.role.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafeControlRule {
    pub id: String,
    pub app: AppKey,
    pub control: ControlId,
    pub added_at_ms: u64,
}

/// Every decision. The default is none at all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decisions {
    version: u64,
    revision: u64,
    pub apps: Vec<AppSetting>,
    pub grants: Vec<BotGrant>,
    pub rules: Vec<SafeControlRule>,
}

impl Decisions {
    pub fn profile(&self, app: &AllowedAppRecord) -> HandsProfile {
        self.setting(app).map(|s| s.profile).unwrap_or_default()
    }

    pub fn setting(&self, app: &AllowedAppRecord) -> Option<&AppSetting> {
        self.apps.iter().find(|s| s.app.is(app))
    }

    pub fn grant(&self, bot: &str, app: &AllowedAppRecord) -> Option<&BotGrant> {
        self.grants.iter().find(|g| g.bot == bot && g.app.is(app))
    }

    pub fn remembers(&self, app: &AllowedAppRecord, control: &ControlId) -> bool {
        self.rules
            .iter()
            .any(|r| r.app.is(app) && r.control == *control)
    }

    /// The app's setting, made now when there is none.
    pub fn setting_mut(&mut self, app: &AllowedAppRecord) -> &mut AppSetting {
        let at = self.apps.iter().position(|s| s.app.is(app));
        let at = at.unwrap_or_else(|| {
            self.apps.push(AppSetting {
                app: AppKey::of(app),
                profile: HandsProfile::Careful,
                read_text: None,
            });
            self.apps.len() - 1
        });
        &mut self.apps[at]
    }

    /// Authenticate the original spelling first. A claim with ambiguous settings offers no grants.
    fn canonical(mut self) -> Option<Self> {
        if self.len() > ENTRIES_MAX {
            return None;
        }
        for key in self
            .apps
            .iter_mut()
            .map(|s| &mut s.app)
            .chain(self.grants.iter_mut().map(|g| &mut g.app))
            .chain(self.rules.iter_mut().map(|r| &mut r.app))
        {
            key.bundle_id.make_ascii_lowercase();
        }
        let apps = self
            .apps
            .iter()
            .enumerate()
            .any(|(i, a)| self.apps[..i].iter().any(|b| b.app == a.app));
        let grants = self.grants.iter().enumerate().any(|(i, a)| {
            self.grants[..i]
                .iter()
                .any(|b| b.app == a.app && b.bot == a.bot)
        });
        let rules = self.rules.iter().enumerate().any(|(i, a)| {
            self.rules[..i]
                .iter()
                .any(|b| b.id == a.id || (b.app == a.app && b.control == a.control))
        });
        (!apps && !grants && !rules).then_some(self)
    }

    /// Drops what belongs to no app on the owner's list now.
    fn prune(&mut self, listed: &[AllowedAppRecord]) {
        let known = |key: &AppKey| listed.iter().any(|app| !app.revoked && key.is(app));
        self.apps.retain(|s| known(&s.app));
        self.grants.retain(|g| known(&g.app));
        self.rules.retain(|r| known(&r.app));
    }

    fn len(&self) -> usize {
        self.apps.len() + self.grants.len() + self.rules.len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    body: Decisions,
    mac: String,
}

/// Whether the decisions can be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Sealed,
    /// The file or its seal does not verify. Nothing in it counts until the owner confirms it.
    Confirm(Claim),
    /// This build or this Mac keeps no seal, so there is nothing to trust and nothing to save.
    Unavailable,
}

/// What an unverified file says, for the owner to read before they confirm it. Never acted on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub decisions: Decisions,
    /// Names exactly the bytes the owner saw: a confirm of other bytes is refused.
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    pub standing: Standing,
    /// Empty unless `standing` is `Sealed`.
    pub decisions: Decisions,
}

impl Authority {
    fn none(standing: Standing) -> Self {
        Self {
            standing,
            decisions: Decisions::default(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Seal {
    key: String,
    revision: u64,
}

/// What the Keychain said at core start.
#[derive(Clone)]
enum Held {
    Unavailable,
    Absent,
    Refused,
    Seal(Seal),
}

type Slot = Arc<Mutex<Option<Held>>>;

/// One per home, and the lock every change holds from its read to its last write.
fn slot(home: &Path) -> Slot {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Slot>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

/// Counts each write of the owner's app list or of these settings in this home. A lease given without a card is
/// published only while the count is the one its terms were read at (`autonomy::start_unasked`). A write that takes
/// an app or a bot back ends the leases it finds after it counted, so the count stops the lease it could not find yet.
/// Its own lock, held for nothing else: the lease lock is held while it is read, and the settings lock is held while
/// the app list is read, which takes the lease lock to remove an app.
pub(crate) fn revision(home: &Path) -> u64 {
    *revisions().entry(home_key(home)).or_default()
}

/// After the write and before any lease ends because of it.
pub(super) fn revised(home: &Path) {
    *revisions().entry(home_key(home)).or_default() += 1;
}

fn revisions() -> std::sync::MutexGuard<'static, HashMap<PathBuf, u64>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    let all = ALL.get_or_init(Default::default).lock();
    all.unwrap_or_else(|e| e.into_inner())
}

fn home_key(home: &Path) -> PathBuf {
    home.canonicalize().unwrap_or_else(|_| home.to_path_buf())
}

/// The keychain this home's seal lives in. `None`: no seal is kept, as for start secrets (a test or temp home).
fn keychain(home: &Path) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(named) = tests::keychain_of(home) {
        return Some(named);
    }
    start_secrets::keychain(|k| std::env::var(k).ok()).filter(|_| {
        start_secrets::hardened()
            && (std::env::var_os("NUNCHIRO_KEYCHAIN").is_some() || !start_secrets::temp_home(home))
    })
}

fn load_seal(home: &Path) -> Held {
    let kept = match keychain(home) {
        Some(keychain) => start_secrets::kept(&keychain, SERVICE, home),
        #[cfg(test)]
        None => match tests::memory_kept(home) {
            Some(kept) => kept,
            None => return Held::Unavailable,
        },
        #[cfg(not(test))]
        None => return Held::Unavailable,
    };
    match kept {
        Kept::Absent => Held::Absent,
        Kept::Refused => Held::Refused,
        Kept::Data(data) => serde_json::from_slice(&data).map_or(Held::Refused, Held::Seal),
    }
}

fn save_seal(home: &Path, seal: &Seal, anew: bool) -> Result<(), String> {
    let data = serde_json::to_vec(seal).map_err(|_| "seal not encoded".to_string())?;
    match keychain(home) {
        Some(keychain) => start_secrets::keep(&keychain, SERVICE, home, &data, anew),
        #[cfg(test)]
        None => tests::memory_keep(home, &data),
        #[cfg(not(test))]
        None => Err("no keychain".into()),
    }
}

fn new_key() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn mac_of(home: &Path, seal: &Seal, body: &Decisions) -> Result<String, String> {
    let home = home.canonicalize().map_err(|e| e.to_string())?;
    let msg = serde_json::to_vec(&("hands.authority", home.to_string_lossy(), body))
        .map_err(|e| e.to_string())?;
    Ok(hex(&crate::schedule::hmac(seal.key.as_bytes(), &msg)))
}

/// The file's bytes; `None` when there is no file. A file that cannot be read safely, that another user or a second
/// name reaches, or whose home is a link, reads as empty bytes, which verify as nothing.
fn read_file(home: &Path) -> Option<Vec<u8>> {
    if verify_secure_home_dir(home).is_err() {
        return Some(Vec::new());
    }
    match crate::store::open_regular(&home.join(AUTHORITY_FILE)) {
        Ok(file) => {
            let private = file.metadata().is_ok_and(|meta| {
                // SAFETY: geteuid has no preconditions.
                let own = meta.uid() == unsafe { libc::geteuid() };
                own && meta.nlink() == 1 && meta.mode() & 0o077 == 0
            });
            let bytes = private.then(|| crate::store::read_capped(file, crate::store::READ_MAX));
            Some(bytes.and_then(Result::ok).unwrap_or_default())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(Vec::new()),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Only the exact revision committed to the Keychain can verify.
fn verified(home: &Path, seal: &Seal, bytes: &[u8]) -> Option<Decisions> {
    let disk: Disk = serde_json::from_slice(bytes).ok()?;
    let mac = mac_of(home, seal, &disk.body).ok()?;
    let current = disk.body.version == VERSION && disk.body.revision == seal.revision;
    (current && same(&mac, &disk.mac))
        .then_some(disk.body)?
        .canonical()
}

fn judge(home: &Path, held: &Held) -> Authority {
    let file = read_file(home);
    let claim = || {
        let bytes = file.as_deref().unwrap_or_default();
        let disk = serde_json::from_slice::<Disk>(bytes).ok();
        Authority::none(Standing::Confirm(Claim {
            decisions: disk.and_then(|d| d.body.canonical()).unwrap_or_default(),
            digest: hex(&sha2::Sha256::digest(bytes)),
        }))
    };
    match (held, &file) {
        (Held::Unavailable, _) => Authority::none(Standing::Unavailable),
        (Held::Absent, None) => Authority::none(Standing::Sealed),
        (Held::Seal(seal), Some(bytes)) => match verified(home, seal, bytes) {
            Some(decisions) => Authority {
                standing: Standing::Sealed,
                decisions,
            },
            None => claim(),
        },
        _ => claim(),
    }
}

fn with_held<T>(home: &Path, f: impl FnOnce(&mut Held) -> T) -> T {
    let slot = slot(home);
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    f(held.get_or_insert_with(|| load_seal(home)))
}

/// The owner's decisions as they stand now. The file is verified each time; the key was read at core start.
pub fn read(home: &Path) -> Authority {
    with_held(home, |held| judge(home, held))
}

/// Keep the settings writer out until the broker has committed the dispatch. The lease lock is
/// acquired inside this guard, never the other way around. Also verify the file for out-of-band edits.
pub(super) fn with_sealed<T>(home: &Path, send: impl FnOnce() -> T) -> Option<T> {
    with_held(home, |held| {
        (judge(home, held).standing == Standing::Sealed).then(send)
    })
}

/// Reads the key while this core is still the program on disk.
pub fn warm(home: &Path) {
    read(home);
}

fn blocked(why: &str) -> String {
    HandsRefusalCode::EffectBlocked.format(why)
}

const CONFIRM_FIRST: &str =
    "confirm the Mac app settings first: Nunchiro could not check that they are yours";
const NOT_KEPT: &str =
    "this build cannot keep Mac app settings safely, so every app stays at Careful";

/// Commit the seal first. Even if file publication fails, the previous grants can never verify again.
fn write(
    home: &Path,
    held: &mut Held,
    seal: Seal,
    body: Decisions,
    anew: bool,
) -> Result<(), String> {
    if body.len() > ENTRIES_MAX {
        return Err(blocked(
            "there are too many Mac app settings; remove some first",
        ));
    }
    let path = home.join(AUTHORITY_FILE);
    let body = body.canonical().ok_or_else(|| blocked(CONFIRM_FIRST))?;
    let seal = Seal {
        revision: body.revision,
        ..seal
    };
    let disk = Disk {
        mac: mac_of(home, &seal, &body)?,
        body,
    };
    let bytes = serde_json::to_vec_pretty(&disk).map_err(|e| e.to_string())?;
    if let Err(e) = save_seal(home, &seal, anew) {
        return Err(blocked(&format!(
            "the Mac app settings were not saved: the Keychain did not take them ({e}). Unlock it, or restart Nunchiro after an update, and try again"
        )));
    }
    *held = Held::Seal(seal);
    revised(home);
    crate::store::write_capped(&path, &bytes, crate::store::READ_MAX)
        .map_err(|e| blocked(&format!("the Mac app settings were not saved: {e}")))?;
    Ok(())
}

/// Changes the owner's decisions. `f` gets the apps on the owner's list now; what it returns an error for is not saved.
pub fn change<T>(
    home: &Path,
    f: impl FnOnce(&mut Decisions, &[AllowedAppRecord]) -> Result<T, String>,
) -> Result<T, String> {
    let listed = listed(home)?;
    with_held(home, |held| {
        let now = judge(home, held);
        match now.standing {
            Standing::Sealed => {}
            Standing::Confirm(_) => return Err(blocked(CONFIRM_FIRST)),
            Standing::Unavailable => return Err(blocked(NOT_KEPT)),
        }
        let mut body = now.decisions.clone();
        let out = f(&mut body, &listed)?;
        body.prune(&listed);
        if body == now.decisions {
            return Ok(out);
        }
        let seal = match &held {
            Held::Seal(seal) => seal.clone(),
            _ => Seal {
                key: new_key()?,
                revision: 0,
            },
        };
        body.version = VERSION;
        body.revision = now.decisions.revision.max(seal.revision) + 1;
        write(home, held, seal, body, false)?;
        Ok(out)
    })
}

/// The owner read what the unverified file says and takes it (`keep`: the digest they saw), or starts over. Either way
/// the old item is deleted and a new one with a new key is added, so a planted item or an old copy is worth nothing.
pub fn confirm(home: &Path, keep: Option<&str>) -> Result<(), String> {
    let listed = listed(home)?;
    with_held(home, |held| {
        let claim = match judge(home, held).standing {
            Standing::Confirm(claim) => claim,
            Standing::Sealed => return Ok(()),
            Standing::Unavailable => return Err(blocked(NOT_KEPT)),
        };
        let mut body = match keep {
            Some(seen) if same(seen, &claim.digest) => claim.decisions,
            Some(_) => {
                return Err(blocked(
                    "the Mac app settings changed since they were shown; read them again",
                ));
            }
            None => Decisions::default(),
        };
        body.prune(&listed);
        body.version = VERSION;
        body.revision = 1;
        let seal = Seal {
            key: new_key()?,
            revision: 1,
        };
        write(home, held, seal, body, true)
    })
}

/// Drops decisions about apps that are no longer on the owner's list. Nothing to drop is no error.
pub fn sweep(home: &Path) -> Result<(), String> {
    if read(home).standing != Standing::Sealed {
        return Ok(());
    }
    change(home, |_, _| Ok(()))
}

/// Takes a bot off every app: the bot is gone.
pub fn forget_bot(home: &Path, bot: &str) -> Result<(), String> {
    if !read(home).decisions.grants.iter().any(|g| g.bot == bot) {
        return Ok(());
    }
    change(home, |body, _| {
        body.grants.retain(|g| g.bot != bot);
        Ok(())
    })
}

/// The apps on the owner's list now.
pub(super) fn listed(home: &Path) -> Result<Vec<AllowedAppRecord>, String> {
    AllowlistStore::with_lock(home, |store| {
        let listed = store.entries().iter().filter(|e| !e.revoked);
        Ok(listed.cloned().collect())
    })
}

#[cfg(test)]
#[path = "authority_tests.rs"]
pub(crate) mod tests;
