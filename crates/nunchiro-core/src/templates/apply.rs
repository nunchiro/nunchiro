//! Staging and atomic one-card application for declarative bot templates.
#[path = "apply_commit.rs"]
mod commit;
#[path = "apply_io.rs"]
mod io;

#[cfg(test)]
pub(crate) use commit::exercise_mid_apply_rollback;
pub use io::ceiling_for_place;
#[cfg(test)]
pub(crate) use io::parse_github_slug;

use super::{
    Bundle, CheckedTemplate, InstallDetails, InstallPart, TriggerSourceSpec, catalog, check_bundle,
    import,
};
use crate::grants::Caller;
use crate::queue::OwnerAsk;
use crate::sessions::Sessions;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Maximum number of pending session-staged template install cards allowed per place.
const MAX_SESSION_INSTALL_CARDS_PER_PLACE: usize = 3;

/// Outcome of staging or applying a template install card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallResult {
    pub item_id: String,
    pub hash: String,
    pub installed: bool,
    pub bot_id: Option<String>,
    pub dropped: Vec<String>,
}

pub(crate) struct CallerSnap {
    id: String,
    project: PathBuf,
    label: String,
}

pub(crate) struct StagePlan {
    home: PathBuf,
    target: String,
    place: Option<PathBuf>,
    selected: Option<Vec<String>>,
    caller: Option<CallerSnap>,
    import: bool,
}

pub(crate) struct StagePayload {
    place: PathBuf,
    source_dir: Option<PathBuf>,
    checked: CheckedTemplate,
    caller: Option<CallerSnap>,
    imported: bool,
    dropped: Vec<String>,
}

pub(crate) struct ApplyPlan {
    home: PathBuf,
    item_id: String,
    key: String,
    place: PathBuf,
    hash: String,
    source_dir: Option<PathBuf>,
    parts: Vec<InstallPart>,
    details: InstallDetails,
    selected: Option<Vec<String>>,
    imported: bool,
}

pub(crate) struct ApplyPayload {
    item_id: Option<String>,
    place: PathBuf,
    canon_place: Option<PathBuf>,
    checked: CheckedTemplate,
    chosen: BTreeSet<String>,
    detected_repo: Option<String>,
}

/// Captures staging inputs under the registry lock before running disk and git I/O off-lock.
pub(crate) fn prepare_stage(
    sessions: &Sessions,
    target: Option<String>,
    place: Option<PathBuf>,
    selected: Option<Vec<String>>,
    caller: Option<&Caller>,
    import: bool,
) -> Result<StagePlan, String> {
    let target = target.ok_or_else(|| {
        if import {
            "import folder is required".to_string()
        } else {
            "template key or folder is required".to_string()
        }
    })?;
    let caller_snap = match caller {
        Some(c) => {
            if sessions.is_scheduled_session(&c.id) {
                return Err(
                    "scheduled and trigger runs cannot stage template install cards".into(),
                );
            }
            Some(CallerSnap {
                id: c.id.clone(),
                project: c.project.clone(),
                label: sessions.caller_label(&c.id),
            })
        }
        None => None,
    };
    Ok(StagePlan {
        home: sessions.home().to_path_buf(),
        target,
        place,
        selected,
        caller: caller_snap,
        import,
    })
}

/// Runs template directory loading, validation, and best-effort git remote detection off-lock.
pub(crate) fn load_stage_off_lock(plan: StagePlan) -> Result<StagePayload, String> {
    let caller_proj = plan.caller.as_ref().map(|c| c.project.as_path());
    let resolved_place = io::resolve_place(&plan.home, plan.place, caller_proj)?;
    let (bundle, source_dir, is_catalog, dropped, group) = if plan.import {
        let (b, dir) = io::load_import_target(&plan.home, &plan.target, caller_proj)?;
        (b.bundle, Some(dir), false, b.dropped, b.group)
    } else {
        let (b, dir, is_cat) = io::load_target(&plan.home, &plan.target, caller_proj)?;
        (b, dir, is_cat, Vec::new(), None)
    };
    let ceiling = ceiling_for_place(&plan.home, &resolved_place);
    let checked = check_bundle(&bundle, ceiling, is_catalog)?;
    let mut checked = import::with_group(checked, group);
    pin_detected_github_repo(&resolved_place, &mut checked);
    io::apply_selection(
        &mut checked.parts,
        plan.selected.as_deref(),
        plan.caller.is_none(),
    )?;
    Ok(StagePayload {
        place: resolved_place,
        source_dir,
        checked,
        caller: plan.caller,
        imported: plan.import,
        dropped,
    })
}

fn pin_detected_github_repo(place: &Path, checked: &mut CheckedTemplate) {
    let needs_repo = checked
        .manifest
        .triggers
        .iter()
        .any(|t| t.on == TriggerSourceSpec::Github && t.repo.is_none());
    if !needs_repo {
        return;
    }
    let Ok(slug) = io::detect_github_repo(place) else {
        return;
    };
    for (idx, trig) in checked.manifest.triggers.iter().enumerate() {
        if trig.on == TriggerSourceSpec::Github && trig.repo.is_none() {
            if let Some(prev) = checked.details.triggers.get_mut(idx) {
                prev.repo = Some(slug.clone());
            }
            let part_id = format!("trigger:{idx}");
            if let Some(part) = checked.parts.iter_mut().find(|p| p.id == part_id) {
                part.detail = format!("{} ({slug})", part.detail);
            }
        }
    }
}

/// Enforces session card limits and raises the `OwnerAsk::Install` card under the registry lock.
pub(crate) fn commit_stage(
    sessions: &mut Sessions,
    payload: StagePayload,
) -> Result<InstallResult, String> {
    let staged_by_owner = payload.caller.is_none();
    if let Some(c) = &payload.caller {
        if sessions.is_scheduled_session(&c.id) {
            return Err("scheduled and trigger runs cannot stage template install cards".into());
        }
        let new_key = &payload.checked.manifest.bot.key;
        let pending_for_place = sessions
            .queue
            .owner_items()
            .into_iter()
            .filter(|item| {
                matches!(
                    &item.owner,
                    Some(OwnerAsk::Install {
                        place,
                        staged_by_owner: false,
                        key,
                        source_dir,
                        ..
                    }) if place == &payload.place
                        && !(key == new_key && source_dir == &payload.source_dir)
                )
            })
            .count();
        if pending_for_place >= MAX_SESSION_INSTALL_CARDS_PER_PLACE {
            return Err(
                "too many pending template install cards for this place; answer existing cards first"
                    .into(),
            );
        }
    }
    // A session that read outside content stages a card with nothing to install ticked: the owner picks each part, and
    // an answer that names none (`selected: None`) installs nothing.
    let mut parts = payload.checked.parts;
    if let Some(c) = &payload.caller
        && sessions.read_outside(&c.id).is_some()
    {
        for part in parts
            .iter_mut()
            .filter(|p| p.kind != crate::templates::InstallPartKind::Need)
        {
            part.checked = false;
        }
    }
    let (asker_id, staged_by_label) = match payload.caller {
        Some(c) => (c.id, Some(c.label)),
        None => ("owner".to_string(), None),
    };
    let hash = payload.checked.hash.clone();
    let dropped = payload.dropped.clone();
    let ask = OwnerAsk::Install {
        key: payload.checked.manifest.bot.key,
        name: payload.checked.manifest.bot.name,
        job: payload.checked.manifest.bot.job,
        group: payload.checked.manifest.bot.group,
        subject: Some(payload.checked.manifest.bot.group),
        place: payload.place,
        hash: hash.clone(),
        source_dir: payload.source_dir,
        parts,
        reach: payload.checked.reach,
        staged_by_owner,
        staged_by_label,
        details: payload.checked.details,
        imported: payload.imported,
        dropped: payload.dropped,
    };
    let item_id = sessions.queue.ask_owner(&asker_id, ask)?;
    Ok(InstallResult {
        item_id,
        hash,
        installed: false,
        bot_id: None,
        dropped,
    })
}

/// Validates a template bundle against the target place ceiling and raises one `OwnerAsk::Install` card.
#[cfg(test)]
pub(crate) fn stage_card(
    sessions: &mut Sessions,
    target: Option<String>,
    place: Option<PathBuf>,
    selected: Option<Vec<String>>,
    caller: Option<&Caller>,
) -> Result<InstallResult, String> {
    stage_card_with_mode(sessions, target, place, selected, caller, false)
}

/// Validates a template or inert import directory and raises one `OwnerAsk::Install` card.
pub(crate) fn stage_card_with_mode(
    sessions: &mut Sessions,
    target: Option<String>,
    place: Option<PathBuf>,
    selected: Option<Vec<String>>,
    caller: Option<&Caller>,
    import: bool,
) -> Result<InstallResult, String> {
    let plan = prepare_stage(sessions, target, place, selected, caller, import)?;
    let payload = load_stage_off_lock(plan)?;
    commit_stage(sessions, payload)
}

/// Captures card state under the registry lock before re-reading the bundle and git remote off-lock.
pub(crate) fn prepare_apply(
    sessions: &Sessions,
    item_id: &str,
    selected: Option<&[String]>,
    review_all: bool,
) -> Result<ApplyPlan, String> {
    let item = sessions
        .queue
        .owner_decision(item_id)
        .ok_or_else(|| "install card is no longer waiting".to_string())?;
    let Some(OwnerAsk::Install {
        key,
        place,
        hash,
        source_dir,
        parts,
        details,
        imported,
        ..
    }) = item.owner
    else {
        return Err("decision item is not a template install card".into());
    };
    if imported && !review_all {
        return Err(
            "review the imported SOUL.md and dropped files, then confirm review_all on the card in Decisions"
                .into(),
        );
    }
    Ok(ApplyPlan {
        home: sessions.home().to_path_buf(),
        item_id: item_id.to_string(),
        key,
        place,
        hash,
        source_dir,
        parts,
        details,
        selected: selected.map(|s| s.to_vec()),
        imported,
    })
}

/// Re-reads and re-hashes the bundle and verifies any GitHub origin remote strictly off-lock.
pub(crate) fn load_apply_off_lock(plan: ApplyPlan) -> Result<ApplyPayload, String> {
    let is_catalog = plan.source_dir.is_none();
    let (bundle, group) = match &plan.source_dir {
        Some(dir) if plan.imported => {
            let loaded = import::load_dir(dir)?;
            (loaded.bundle, loaded.group)
        }
        Some(dir) => (Bundle::from_dir(dir)?, None),
        None => {
            let shipped = catalog::get(&plan.key)
                .ok_or_else(|| format!("unknown template key: {}", plan.key))?;
            (shipped, None)
        }
    };
    let ceiling = ceiling_for_place(&plan.home, &plan.place);
    let checked = check_bundle(&bundle, ceiling, is_catalog)?;
    let checked = import::with_group(checked, group);
    if checked.hash != plan.hash {
        return Err("template changed after this card was shown; stage a new install card".into());
    }
    let chosen = io::resolve_chosen(&plan.parts, plan.selected.as_deref())?;
    finish_apply(
        Some(plan.item_id),
        plan.place,
        checked,
        chosen,
        Some(&plan.details),
    )
}

/// Direct approval only covers embedded catalog bytes. A folder always needs a card, even without the import flag.
pub(super) fn load_builtin_off_lock(
    home: &Path,
    target: Option<&str>,
    place: Option<PathBuf>,
    selected: Option<&[String]>,
    import: bool,
) -> Result<ApplyPayload, String> {
    let Some(bundle) = target
        .filter(|_| !import)
        .and_then(|key| catalog::get(key.trim()))
    else {
        return Err("only built-in templates can be installed without a Decisions card".into());
    };
    let place = io::resolve_place(home, place, None)?;
    let checked = check_bundle(&bundle, ceiling_for_place(home, &place), true)?;
    let chosen = io::resolve_chosen(&checked.parts, selected)?;
    finish_apply(None, place, checked, chosen, None)
}

fn finish_apply(
    item_id: Option<String>,
    place: PathBuf,
    checked: CheckedTemplate,
    chosen: BTreeSet<String>,
    pinned_details: Option<&InstallDetails>,
) -> Result<ApplyPayload, String> {
    let mut detected_repo: Option<String> = None;
    for (idx, trig) in checked.manifest.triggers.iter().enumerate() {
        if chosen.contains(&format!("trigger:{idx}"))
            && trig.on == TriggerSourceSpec::Github
            && trig.repo.is_none()
        {
            let repo = match &detected_repo {
                Some(r) => r.clone(),
                None => {
                    let r = io::detect_github_repo(&place)?;
                    detected_repo = Some(r.clone());
                    r
                }
            };
            if let Some(pinned) = pinned_details
                .and_then(|d| d.triggers.get(idx))
                .and_then(|t| t.repo.as_deref())
                && pinned != repo
            {
                return Err(
                    "git origin remote changed after this card was shown; stage a new install card"
                        .into(),
                );
            }
        }
    }
    let canon_place = fs::canonicalize(&place).ok();
    Ok(ApplyPayload {
        item_id,
        place,
        canon_place,
        checked,
        chosen,
        detected_repo,
    })
}

/// Commits an approved install under the registry lock with full rollback on any failure.
pub(crate) fn commit_apply(
    sessions: &mut Sessions,
    payload: ApplyPayload,
) -> Result<InstallResult, String> {
    if let Some(id) = &payload.item_id {
        let current = sessions
            .queue
            .owner_decision(id)
            .ok_or_else(|| "install card is no longer waiting".to_string())?;
        match &current.owner {
            Some(OwnerAsk::Install { hash, .. }) if hash == &payload.checked.hash => {}
            Some(OwnerAsk::Install { .. }) => {
                return Err(
                    "template changed after this card was shown; stage a new install card".into(),
                );
            }
            _ => return Err("decision item is not a template install card".into()),
        }
    }
    let mut known = sessions.project_roots();
    if let Some(canon) = payload.canon_place {
        known.insert(canon.to_string_lossy().into_owned());
    }
    let trigger_news = commit::preflight(
        sessions,
        &payload.place,
        &payload.checked,
        &payload.chosen,
        &known,
        payload.detected_repo.as_deref(),
    )?;
    let mut journal = commit::RollbackJournal::default();
    let bot_id = match commit::write_selected(
        sessions,
        &payload.place,
        &payload.checked,
        &payload.chosen,
        &known,
        trigger_news,
        &mut journal,
    ) {
        Ok(id) => id,
        Err(e) => {
            journal.rollback(sessions);
            return Err(e);
        }
    };
    if let Some(id) = &payload.item_id
        && let Err(e) = sessions.queue.answer_owner(|i| &i.id == id)
    {
        journal.rollback(sessions);
        return Err(e);
    }
    Ok(InstallResult {
        item_id: payload.item_id.unwrap_or_default(),
        hash: payload.checked.hash,
        installed: true,
        bot_id,
        dropped: Vec::new(),
    })
}

/// Applies an approved `OwnerAsk::Install` card after re-verifying the bundle hash and place ceiling.
pub fn apply_card(
    sessions: &mut Sessions,
    item_id: &str,
    selected: Option<&[String]>,
) -> Result<InstallResult, String> {
    apply_card_with_review(sessions, item_id, selected, false)
}

/// Applies an approved `OwnerAsk::Install` card, requiring `review_all: true` for imported bots.
pub(crate) fn apply_card_with_review(
    sessions: &mut Sessions,
    item_id: &str,
    selected: Option<&[String]>,
    review_all: bool,
) -> Result<InstallResult, String> {
    let plan = prepare_apply(sessions, item_id, selected, review_all)?;
    let payload = load_apply_off_lock(plan)?;
    commit_apply(sessions, payload)
}

/// Handles `Request::Answer` for `OwnerAsk::Install` (after `Sessions::answer` enforced `confirmed: true` for Yes).
pub fn answer_card(
    sessions: &mut Sessions,
    id: &str,
    answer: &crate::queue::Answer,
) -> Result<Option<crate::api::Reply>, String> {
    let Some(item) = sessions.queue.owner_decision(id) else {
        return Ok(None);
    };
    if !matches!(item.owner, Some(OwnerAsk::Install { .. })) {
        return Ok(None);
    }
    let yes = match answer {
        crate::queue::Answer::AllowOnce => true,
        crate::queue::Answer::Deny | crate::queue::Answer::DenyWith { .. } => false,
        _ => return Err("an install card takes allow_once or deny".into()),
    };
    if yes {
        apply_card(sessions, id, None)?;
    } else {
        sessions.queue.answer_owner(|i| i.id == id)?;
    }
    Ok(Some(crate::api::Reply::Ack))
}
