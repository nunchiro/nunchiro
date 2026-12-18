//! The Mac apps settings page: what it shows, and the one door every change of the sealed settings goes through. Only
//! the window on this Mac reaches it.
use super::allowlist::AllowedAppRecord;
use super::authority::{self, AppKey, BotGrant, Claim, Decisions, Standing};
use super::gate::Authority;
use super::{HandsCaller, OutboxBridge, autonomy, broker, first_use, lease};
use crate::queue::receipt::HandsEnd;
use crate::team::Team;
use nunchiro_safety::{AppIdentity, check_hard_denylist, is_personal_browser, is_valid_bundle_id};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::{BotStart, HandsRefusalCode, HandsReply, HandsReq, MacAppChange};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const HELPER_WAIT: Duration = Duration::from_secs(5);
/// An icon this page draws at 32 points is far smaller; the cap keeps a strange answer out of the memory.
const ICON_B64_MAX: usize = 200_000;
/// More apps than the page shows at once. Past it every icon is read again, which costs a moment and nothing else.
const ICONS_MAX: usize = 128;
/// Words of an unverified file are shown, never trusted, so they get a length.
const CLAIM_WORD_MAX: usize = 80;

pub(super) fn handle(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    super::check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(HandsRefusalCode::PermissionDenied
            .format("Mac app settings change in the Nunchiro window on this Mac only"));
    }
    let data = match req {
        HandsReq::MacApps => view(home)?,
        HandsReq::MacAppChange { change } => {
            apply(home, change, outbox)?;
            view(home)?
        }
        HandsReq::MacAppIcon { bundle_id } => json!({ "icon": icon(home, &bundle_id)? }),
        HandsReq::RunningApps => json!({ "running": running(home)? }),
        other => {
            return Err(HandsRefusalCode::UnsupportedOp.format(other.op_name()));
        }
    };
    Ok(HandsReply::MacApps { data })
}

fn refused(why: &str) -> String {
    HandsRefusalCode::EffectBlocked.format(why)
}

fn name_of(app: &AllowedAppRecord) -> &str {
    app.app_name.as_deref().unwrap_or(&app.bundle_id)
}

fn view(home: &Path) -> Result<Value, String> {
    let listed = authority::listed(home)?;
    let now = authority::read(home);
    let leases = lease::for_home(home).list(None, crate::queue::now_ms());
    let apps: Vec<Value> = listed
        .iter()
        .map(|app| {
            let d = &now.decisions;
            let key = AppKey::of(app);
            let bots = d.grants.iter().filter(|g| g.app == key);
            let rules = d.rules.iter().filter(|r| r.app == key);
            let live = |l: &&lease::LeaseView| l.bundle_id.eq_ignore_ascii_case(&app.bundle_id);
            json!({
                "bundle_id": app.bundle_id,
                "name": name_of(app),
                "maker": app.maker,
                "web": autonomy::web_app(app),
                "profile": autonomy::profile_of(d, app),
                "read_text": autonomy::offers_text(home, &app.bundle_id),
                "bots": bots.map(|g| json!({ "bot": g.bot, "auto": g.auto })).collect::<Vec<_>>(),
                "rules": rules.map(|r| json!({ "id": r.id, "name": r.control.name() })).collect::<Vec<_>>(),
                "leases": leases.iter().filter(live).collect::<Vec<_>>(),
            })
        })
        .collect();
    let (standing, claim) = match &now.standing {
        Standing::Sealed => ("sealed", None),
        Standing::Confirm(claim) => ("confirm", Some(claimed(claim, &listed))),
        Standing::Unavailable => ("unavailable", None),
    };
    let bots: Vec<Value> = Team::open(home)
        .list()?
        .into_iter()
        .map(|mate| {
            let reach = crate::team::reach::load(home, &mate.id).ok().flatten();
            json!({ "id": mate.id, "hands": reach.is_some_and(|r| r.hands) })
        })
        .collect();
    Ok(json!({ "standing": standing, "claim": claim, "apps": apps, "bots": bots }))
}

/// What a confirm would take: only what belongs to an app on the list, and only what removes a question or says
/// whether a chat reads the text of an app's windows.
fn claimed(claim: &Claim, listed: &[AllowedAppRecord]) -> Value {
    let word = |w: &str| -> String {
        w.chars()
            .filter(|c| !c.is_control() && !crate::board::rights::hidden(*c))
            .take(CLAIM_WORD_MAX)
            .collect()
    };
    let app = |key: &AppKey| {
        let known = listed.iter().find(|app| AppKey::of(app) == *key)?;
        Some(name_of(known).to_string())
    };
    let d = &claim.decisions;
    let profiles = d.apps.iter().filter(|s| s.profile != HandsProfile::Careful);
    let profiles =
        profiles.filter_map(|s| Some(json!({ "app": app(&s.app)?, "profile": s.profile })));
    let bots = d.grants.iter().filter(|g| g.auto);
    let bots = bots.filter_map(|g| Some(json!({ "app": app(&g.app)?, "bot": word(&g.bot) })));
    let rules = d.rules.iter();
    let rules =
        rules.filter_map(|r| Some(json!({ "app": app(&r.app)?, "name": word(&r.control.name()) })));
    // A bot that starts on its own reads the text without a card, so the owner sees every app whose text the file
    // opens. Off is what "Start over at Careful" gives too.
    let texts = d.apps.iter().filter(|s| s.read_text == Some(true));
    let texts = texts.filter_map(|s| Some(json!({ "app": app(&s.app)? })));
    json!({
        "digest": claim.digest,
        "profiles": profiles.collect::<Vec<_>>(),
        "bots": bots.collect::<Vec<_>>(),
        "rules": rules.collect::<Vec<_>>(),
        "read_text": texts.collect::<Vec<_>>(),
    })
}

fn apply(home: &Path, change: MacAppChange, outbox: &impl OutboxBridge) -> Result<(), String> {
    match change {
        MacAppChange::Profile { bundle_id, profile } => {
            let now = set(home, &bundle_id, |d, app| {
                if profile == HandsProfile::TrustedApp && autonomy::web_app(app) {
                    return Err(refused("a web-based app goes up to Smooth"));
                }
                d.setting_mut(app).profile = profile;
                Ok(autonomy::profile_of(d, app))
            })?;
            lease::for_home(home).clamp_bundle(&bundle_id, now, crate::queue::now_ms());
            Ok(())
        }
        MacAppChange::ReadText { bundle_id, on } => set(home, &bundle_id, |d, app| {
            d.setting_mut(app).read_text = Some(on);
            Ok(())
        }),
        MacAppChange::Bot {
            bundle_id,
            bot,
            start,
        } => set_bot(home, &bundle_id, &bot, start, outbox),
        MacAppChange::Forget { rule_id } => authority::change(home, |d, _| {
            d.rules.retain(|r| r.id != rule_id);
            Ok(())
        }),
        MacAppChange::Add { bundle_id } => add(home, &bundle_id),
        MacAppChange::Confirm { seen } => authority::confirm(home, seen.as_deref()),
    }
}

/// One change of one app that is on the owner's list.
fn set<T>(
    home: &Path,
    bundle_id: &str,
    f: impl FnOnce(&mut Decisions, &AllowedAppRecord) -> Result<T, String>,
) -> Result<T, String> {
    let bundle = bundle_id.trim();
    authority::change(home, |d, listed| {
        let app = listed
            .iter()
            .find(|app| app.bundle_id.eq_ignore_ascii_case(bundle))
            .ok_or_else(|| refused("this app is no longer on the list"))?;
        f(d, app)
    })
}

fn set_bot(
    home: &Path,
    bundle_id: &str,
    bot: &str,
    start: BotStart,
    outbox: &impl OutboxBridge,
) -> Result<(), String> {
    if start != BotStart::Remove {
        if !Team::open(home).list()?.iter().any(|mate| mate.id == bot) {
            return Err(refused("this bot is no longer in the team"));
        }
        let reach = crate::team::reach::load(home, bot)?;
        if !reach.is_some_and(|r| r.hands) {
            return Err(refused("this bot may not use Mac apps"));
        }
    }
    set(home, bundle_id, |d, app| {
        let key = AppKey::of(app);
        d.grants.retain(|g| !(g.bot == bot && g.app == key));
        if start == BotStart::Remove {
            return Ok(());
        }
        let auto = start == BotStart::Auto;
        if auto {
            // No card shows this choice to the owner any more, so what the page shows now is what they chose.
            d.setting_mut(app).read_text.get_or_insert(!app.text_off);
        }
        d.grants.push(BotGrant {
            bot: bot.to_string(),
            app: key,
            auto,
        });
        Ok(())
    })?;
    if start != BotStart::Auto {
        // "Ask" keeps what the owner gave by card; "Remove" ends that too.
        let autos = start == BotStart::Ask;
        let ended = lease::for_home(home).end_bot(bot, bundle_id, autos);
        super::drop_revoked(home, ended, "ended", outbox);
        lease::disarm_if_idle(home);
    }
    Ok(())
}

/// A question of this page to the helper. The broker starts the helper when needed; after "Stop everything" only
/// Resume does.
fn ask(home: &Path, op: &str, args: Value) -> Result<Value, String> {
    broker::for_home(home).run(op, args, &Authority::Owner, HELPER_WAIT)
}

fn add(home: &Path, bundle_id: &str) -> Result<(), String> {
    let target = first_use::identify(home, bundle_id, &Authority::Owner)?;
    // Nobody read a card about this app, so it starts with its text off.
    if !first_use::allow(home, &target, true, crate::queue::now_ms())? {
        return Ok(());
    }
    if authority::read(home).standing != Standing::Sealed {
        return Ok(());
    }
    let kept = set(home, &target.bundle_id, |d, app| {
        d.setting_mut(app).read_text = Some(false);
        Ok(())
    });
    if kept.is_err() {
        first_use::undo(home, &target.bundle_id, crate::queue::now_ms());
    }
    kept
}

/// The app's own icon as PNG in base64. `None`: no such app on this Mac, or no helper to read it.
fn icon(home: &Path, bundle_id: &str) -> Result<Option<String>, String> {
    static ICONS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let bundle = bundle_id.trim();
    if !is_valid_bundle_id(bundle) {
        return Err(refused("this is no app bundle id"));
    }
    let icons = ICONS.get_or_init(Default::default);
    let known = |b: &str| {
        icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(b)
            .cloned()
    };
    if let Some(icon) = known(bundle) {
        return Ok(Some(icon));
    }
    let read = ask(home, "app_icon", json!({ "bundle_id": bundle }));
    let icon = read
        .ok()
        .and_then(|data| data.get("png_b64")?.as_str().map(str::to_string))
        .filter(|png| png.len() <= ICON_B64_MAX);
    if let Some(icon) = &icon {
        let mut all = icons.lock().unwrap_or_else(|e| e.into_inner());
        if all.len() >= ICONS_MAX {
            all.clear();
        }
        all.insert(bundle.to_string(), icon.clone());
    }
    Ok(icon)
}

#[derive(Deserialize)]
struct RunningApp {
    bundle_id: String,
    name: String,
}

/// The apps that run now, without the ones that are on the list and the ones no list may hold.
fn running(home: &Path) -> Result<Vec<Value>, String> {
    let raw = ask(home, "apps_running", json!({}))?;
    let apps: Vec<RunningApp> =
        serde_json::from_value(raw.get("apps").cloned().unwrap_or_default())
            .map_err(|_| refused("the helper did not name the running apps"))?;
    let listed = authority::listed(home)?;
    let offered = apps.into_iter().filter(|app| {
        let id = AppIdentity {
            bundle_id: Some(&app.bundle_id),
            app_name: Some(&app.name),
            ..AppIdentity::default()
        };
        is_valid_bundle_id(&app.bundle_id)
            && check_hard_denylist(&id).is_none()
            && !is_personal_browser(&id)
            && !listed
                .iter()
                .any(|l| l.bundle_id.eq_ignore_ascii_case(&app.bundle_id))
    });
    Ok(offered
        .map(|app| json!({ "bundle_id": app.bundle_id, "name": app.name }))
        .collect())
}

/// Leases that the owner ended, by a stop or by a setting, are work they stopped.
pub(super) fn note_stopped(home: &Path, ended: &[(String, String)]) {
    for (session_id, _) in ended {
        lease::for_home(home).note_end(session_id, HandsEnd::Stopped);
    }
}
