//! Preflight validation, transactional artifact writes, and rollback for template installs.
use super::super::CheckedTemplate;
use super::io;
use crate::api::AgentKind;
use crate::schedule::{Entry as ScheduleEntry, MAX_ENTRIES, Run, When, triggers};
use crate::sessions::Sessions;
use crate::store;
use crate::team::{
    Team, Teammate, bot_skills, face_presets, grants as bot_grants, reach as bot_reach,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[derive(Default)]
pub(super) struct RollbackJournal {
    pub(super) created_bot: Option<String>,
    pub(super) created_schedules: Vec<String>,
    pub(super) retired_schedules: Vec<ScheduleEntry>,
    pub(super) retired_presets_key: Option<Option<bool>>,
    pub(super) created_triggers: Vec<String>,
    pub(super) skill_backups: Vec<bot_skills::SkillBackup>,
}

impl RollbackJournal {
    pub(super) fn rollback(self, sessions: &mut Sessions) {
        let home = sessions.home().to_path_buf();
        for backup in self.skill_backups.into_iter().rev() {
            match backup.prev {
                Some(bytes) => {
                    if let Err(e) = store::atomic_write(&backup.file_path, &bytes) {
                        eprintln!("template rollback: skill restore failed: {e}");
                    }
                }
                None => {
                    if let Err(e) = fs::remove_file(&backup.file_path)
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        eprintln!("template rollback: skill remove failed: {e}");
                    }
                    if backup.created_skill_dir
                        && let Some(skill_dir) = backup.file_path.parent()
                    {
                        if let Err(e) = fs::remove_dir(skill_dir)
                            && e.kind() != std::io::ErrorKind::NotFound
                        {
                            eprintln!("template rollback: skill dir remove failed: {e}");
                        }
                        if backup.created_skills_root
                            && let Some(skills_root) = skill_dir.parent()
                            && let Err(e) = fs::remove_dir(skills_root)
                            && e.kind() != std::io::ErrorKind::NotFound
                        {
                            eprintln!("template rollback: skills root remove failed: {e}");
                        }
                    }
                }
            }
        }
        for name in self.created_triggers.into_iter().rev() {
            if let Err(e) = triggers::remove_by_name(&home, &name) {
                eprintln!("template rollback: trigger {name} remove failed: {e}");
            }
        }
        let had_schedules = !self.created_schedules.is_empty();
        for id in self.created_schedules.into_iter().rev() {
            if let Err(e) = sessions.schedules.remove(&id) {
                eprintln!("template rollback: schedule {id} remove failed: {e}");
            }
        }
        if let Some(prev_key) = self.retired_presets_key {
            crate::schedule::restore_seeded_briefs(sessions, self.retired_schedules, prev_key);
        }
        if had_schedules {
            sessions.schedules_changed();
        }
        if let Some(bot_id) = self.created_bot {
            if let Err(e) = Team::open(&home).remove(&bot_id) {
                eprintln!("template rollback: bot {bot_id} remove failed: {e}");
            }
            bot_reach::remove_fresh_bot_dir(&home, &bot_id);
        }
    }
}

pub(super) fn preflight(
    sessions: &Sessions,
    place: &Path,
    checked: &CheckedTemplate,
    chosen: &BTreeSet<String>,
    known: &BTreeSet<String>,
    detected_repo: Option<&str>,
) -> Result<Vec<triggers::New>, String> {
    let home = sessions.home();
    let team = Team::open(home);
    let target_project = team.place(place);
    let existing = team.list()?;
    let bot_checked = chosen.contains("bot");
    let matching_bot = existing.iter().find(|t| {
        t.name.eq_ignore_ascii_case(&checked.manifest.bot.name) && t.project == target_project
    });
    if bot_checked && matching_bot.is_some() {
        return Err(format!(
            "a teammate named {} already exists",
            checked.manifest.bot.name
        ));
    }
    let chosen_routines: Vec<_> = checked
        .manifest
        .routines
        .iter()
        .enumerate()
        .filter(|(idx, _)| chosen.contains(&format!("routine:{idx}")))
        .collect();
    if !chosen_routines.is_empty() && !bot_checked && matching_bot.is_none() {
        return Err("routines require the bot part to be checked or already installed".into());
    }
    if sessions.schedules.list()?.len() + chosen_routines.len() > MAX_ENTRIES {
        return Err(format!("too many scheduled runs (limit {MAX_ENTRIES})"));
    }
    for (_, routine) in &chosen_routines {
        When::parse(&routine.when)?;
        if let Some(cmd) = &routine.precheck {
            crate::schedule::check_precheck(cmd.trim())?;
        }
    }
    let chosen_skills: Vec<&String> = checked
        .skills
        .keys()
        .filter(|name| chosen.contains(&format!("skill:{name}")))
        .collect();
    if !chosen_skills.is_empty() && !bot_checked && matching_bot.is_none() {
        return Err("skills require the bot part to be checked or already installed".into());
    }
    if !chosen_skills.is_empty() {
        if let Some(bot) = matching_bot {
            for name in &chosen_skills {
                bot_skills::check_target(home, &bot.id, name)?;
            }
        } else {
            let team_dir = home.join("team");
            if let Ok(m) = fs::symlink_metadata(&team_dir)
                && !m.file_type().is_dir()
            {
                return Err("skill folder is a symlink or file".into());
            }
        }
    }
    let mut trigger_news = Vec::new();
    for (idx, trig) in checked.manifest.triggers.iter().enumerate() {
        if chosen.contains(&format!("trigger:{idx}")) {
            let new = io::build_trigger_new(place, trig, detected_repo)?;
            triggers::check_new(home, known, &new)?;
            trigger_news.push(new);
        }
    }
    if !trigger_news.is_empty()
        && triggers::load(home)?.len() + trigger_news.len() > triggers::MAX_TRIGGERS
    {
        return Err(format!(
            "too many triggers (limit {})",
            triggers::MAX_TRIGGERS
        ));
    }
    Ok(trigger_news)
}

pub(super) fn write_selected(
    sessions: &mut Sessions,
    place: &Path,
    checked: &CheckedTemplate,
    chosen: &BTreeSet<String>,
    known: &BTreeSet<String>,
    trigger_news: Vec<triggers::New>,
    journal: &mut RollbackJournal,
) -> Result<Option<String>, String> {
    let home = sessions.home().to_path_buf();
    let team = Team::open(&home);
    let target_project = team.place(place);
    let now = crate::queue::now_ms();
    let mut bot_id = if chosen.contains("bot") {
        let mate = Teammate {
            id: String::new(),
            name: checked.manifest.bot.name.clone(),
            job: checked.manifest.bot.job.clone(),
            kind: AgentKind::Claude,
            model: None,
            effort: None,
            project: target_project.clone(),
            lead: false,
            level: checked.manifest.bot.level,
            level_max: None,
            next_level: None,
            agent: None,
        };
        let seat = checked.manifest.bot.seat.as_str().map(String::from);
        let bot = team.make(mate, None, seat)?;
        journal.created_bot = Some(bot.id.clone());
        team.soul_save(&bot.id, &checked.soul)?;
        bot_reach::save(&home, &bot.id, checked.reach)?;
        if !checked.manifest.grants.is_empty() {
            bot_grants::save(&home, &bot.id, &checked.manifest.grants.to_bot_grants())?;
        }
        face_presets::install_bundled_portrait(&home, &bot.id, &checked.manifest.bot.key, now)?;
        Some(bot.id)
    } else {
        team.list()?
            .into_iter()
            .find(|t| {
                t.name.eq_ignore_ascii_case(&checked.manifest.bot.name)
                    && t.project == target_project
            })
            .map(|t| t.id)
    };
    install_routines(
        sessions,
        place,
        checked,
        chosen,
        known,
        bot_id.as_deref(),
        now,
        journal,
    )?;
    for new in trigger_news {
        let name = new.name.clone();
        triggers::add(&home, known, new)?;
        journal.created_triggers.push(name);
    }
    for (name, content) in &checked.skills {
        if chosen.contains(&format!("skill:{name}")) {
            let id = bot_id
                .as_deref()
                .ok_or_else(|| "skills require an installed bot".to_string())?;
            let backup = bot_skills::write_skill(&home, id, name, content)?;
            journal.skill_backups.push(backup);
        }
    }
    if !chosen.contains("bot") {
        bot_id = None;
    }
    Ok(bot_id)
}

#[allow(clippy::too_many_arguments)]
fn install_routines(
    sessions: &mut Sessions,
    place: &Path,
    checked: &CheckedTemplate,
    chosen: &BTreeSet<String>,
    known: &BTreeSet<String>,
    bot_id: Option<&str>,
    now: u64,
    journal: &mut RollbackJournal,
) -> Result<(), String> {
    let mut added_schedule = false;
    for (idx, routine) in checked.manifest.routines.iter().enumerate() {
        if !chosen.contains(&format!("routine:{idx}")) {
            continue;
        }
        let id = bot_id
            .map(str::to_string)
            .ok_or_else(|| "routines require an installed bot".to_string())?;
        let run = Run {
            kind: AgentKind::Claude,
            project: place.to_path_buf(),
            label: routine.label.clone(),
            model: None,
            effort: None,
            task: Some(routine.task.clone()),
            teammate: Some(id),
            level: routine.level,
        };
        let when = When::parse(&routine.when)?;
        // Routines ALWAYS install switched off (`paused = true`) so unattended work never starts silently.
        let entry = sessions.schedules.add_as(
            run,
            when,
            None,
            true,
            known,
            now,
            &crate::usage::local_offset,
        )?;
        journal.created_schedules.push(entry.id.clone());
        if let Some(cmd) = &routine.precheck {
            sessions.schedules.set_precheck(&entry.id, cmd.trim())?;
        }
        added_schedule = true;
    }
    if added_schedule && checked.manifest.bot.key == "morning-chief" {
        let (retired, prev_key) = crate::schedule::retire_seeded_morning_brief(sessions)?;
        journal.retired_schedules = retired;
        journal.retired_presets_key = Some(prev_key);
    }
    if added_schedule {
        sessions.schedules_changed();
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn exercise_mid_apply_rollback(
    sessions: &mut Sessions,
    place: &Path,
    checked: &CheckedTemplate,
    chosen: &BTreeSet<String>,
    known: &BTreeSet<String>,
    trigger_news: Vec<triggers::New>,
) -> Result<(), String> {
    let mut journal = RollbackJournal::default();
    let res = write_selected(
        sessions,
        place,
        checked,
        chosen,
        known,
        trigger_news,
        &mut journal,
    );
    match res {
        Ok(_) => {
            // Simulate a late failure (e.g. queue write failure) after all artifacts were written.
            journal.rollback(sessions);
            Err("simulated late failure".into())
        }
        Err(e) => {
            journal.rollback(sessions);
            Err(e)
        }
    }
}
