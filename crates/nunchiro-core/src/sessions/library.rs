//! Only a typed, local owner-window action can consume a reviewed change.
use crate::{api::ApprovalReq, queue::OwnerAsk};
use crate::{
    api::{LifetimePatch, Reply, Response},
    library::{SkillIndex, SkillRoots, vault},
    sessions::Sessions,
    team::delegation,
};
use nunchiro_wire::staffing::{ConfigProposal, LibraryReq};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) fn propose(s: &mut Sessions, caller: &str, proposal: ConfigProposal) -> Response {
    let file = super::settings::settings_file(&s.home.join("settings.json"))?;
    let card = crate::queue::library::propose(&file, &s.home, proposal)?;
    let text = s.queue.ask_owner(caller, card)?;
    Ok(Reply::Text { text })
}
pub(super) fn owner(s: &mut Sessions, request: ApprovalReq) -> Response {
    match request {
        ApprovalReq::Library { action } => handle(s, action),
        ApprovalReq::ConfigPropose { proposal } => propose(s, "owner", proposal),
        ApprovalReq::QueueConnect => {
            s.queue.connect(crate::queue::now_ms());
            Ok(Reply::Ack)
        }
        ApprovalReq::Answer {
            item,
            answer,
            confirmed,
        } => super::hands_steer::owner_answers(s, &item, answer, confirmed),
        _ => Err("operation not granted".into()),
    }
}
fn list(s: &Sessions, project: Option<&Path>) -> Value {
    let user = std::env::var_os("HOME").map(PathBuf::from);
    let roots = SkillRoots::for_paths(s.queue.home(), user.as_deref(), project);
    let index = SkillIndex::scan(&roots);
    let pending = s
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|d| match d.owner? {
            OwnerAsk::SkillInstall { name, .. } => Some(name),
            _ => None,
        })
        .collect::<Vec<_>>();
    let skills = index
        .list()
        .iter()
        .map(|e| json!({"name": e.name, "full": !e.linked, "source": e.root_dir}))
        .collect::<Vec<_>>();
    json!({
        "roots": roots.roots.iter().map(|r| &r.path).collect::<Vec<_>>(),
        "skills": skills,
        "pending": pending,
    })
}
fn handle(s: &mut Sessions, action: LibraryReq) -> Response {
    let home = s.queue.home().to_owned();
    let data = match action {
        LibraryReq::Stage { path } => {
            let card = vault::stage(&home, &path)?;
            let answer = s.queue.ask_owner("owner", card.clone());
            if answer.is_err()
                && let OwnerAsk::SkillInstall { bundle, .. } = card
            {
                vault::discard(&home, &bundle);
            }
            return Ok(Reply::Text { text: answer? });
        }
        LibraryReq::List { project } => list(s, project.as_deref()),
        LibraryReq::Dismiss { item } => return dismiss(s, &item),
        LibraryReq::Apply { item, expected } => return apply(s, &item, &expected),
        LibraryReq::Bot { id } => delegation::status(&home, &id)?,
        LibraryReq::Delegate {
            id,
            project,
            expected,
            enabled,
        } => delegation::set(&home, &id, &project, &expected, enabled)?,
        LibraryReq::Simulate { project } => crate::sessions::launch_plan::simulate(s, &project)?,
        LibraryReq::ForgetPace => crate::queue::library::forget_pace(&home)?,
        LibraryReq::ModelIntel => {
            let seen = seen_plan_models(s);
            crate::queue::library::model_intel(&home, &seen)?
        }
        LibraryReq::ModelScout { model, refresh } => {
            crate::queue::library::model_scout(&home, &model, refresh)?
        }
        LibraryReq::ModelIgnore { model } => crate::queue::library::model_ignore(&home, &model)?,
        LibraryReq::ModelOutcome {
            model,
            cohort,
            level,
            outcome,
            kept_pct,
        } => crate::queue::library::model_outcome(
            &home, &model, &cohort, &level, &outcome, kept_pct,
        )?,
    };
    Ok(Reply::Text {
        text: data.to_string(),
    })
}
fn seen_plan_models(s: &Sessions) -> Vec<String> {
    let mut seen = Vec::new();
    if let Some(stored) = s.settings.feature::<Value>("agents.custom_models")
        && let Some(obj) = stored.as_object()
    {
        for list in obj.values().filter_map(Value::as_array) {
            for entry in list {
                if let Some(id) = entry.get("id").and_then(Value::as_str) {
                    seen.push(id.to_string());
                }
            }
        }
    }
    if crate::accounts::config_home(crate::api::AgentKind::Codex, None)
        .is_some_and(|dir| dir.join("models_cache.json").is_file())
    {
        for m in crate::agent_models::codex() {
            seen.push(m.value);
        }
    }
    seen
}
fn apply(s: &mut Sessions, item: &str, hash: &str) -> Response {
    match s.queue.owner_decision(item).and_then(|d| d.owner) {
        Some(OwnerAsk::ConfigChange {
            expected,
            after,
            model_adopt,
            ..
        }) => {
            if let Some(adopt) = model_adopt {
                crate::queue::library::apply_model_adopt(&s.home, &adopt, &expected, hash)?;
            } else {
                if expected != hash {
                    return Err("config_changed".into());
                }
                let patch = LifetimePatch {
                    features: Some([("team.style".into(), json!(after))].into()),
                    ..Default::default()
                };
                s.quit_settings(super::settings::Edit::Reviewed(patch, hash.to_owned()))?;
            }
        }
        Some(OwnerAsk::SkillInstall {
            name,
            bundle,
            expected,
            ..
        }) => {
            if expected != hash {
                return Err("skill_changed".into());
            }
            vault::install(s.queue.home(), &bundle, &name, hash)?;
        }
        _ => return Err("operation not granted".into()),
    }
    dismiss(s, item)
}
pub(crate) fn dismiss(s: &mut Sessions, item: &str) -> Response {
    match s.queue.owner_decision(item).and_then(|d| d.owner) {
        Some(OwnerAsk::SkillInstall { bundle, .. }) => vault::discard(s.queue.home(), &bundle),
        Some(OwnerAsk::ConfigChange { .. }) => (),
        _ => return Err("operation not granted".into()),
    }
    s.queue.answer_owner(|d| d.id == item)?;
    Ok(Reply::Text { text: "{}".into() })
}
