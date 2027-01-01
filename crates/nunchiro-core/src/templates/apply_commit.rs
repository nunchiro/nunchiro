//! Preflight validation, transactional artifact writes, and rollback for template installs.
use super::super::{CheckedTemplate, RoutineSpec};
use super::io;
use crate::api::AgentKind;
use crate::schedule::{
    Entry as ScheduleEntry, MAX_ENTRIES, Run, When,
    routine::{
        self, AlongsideConfig, AlongsideStore, InputSource, MAX_ROUTINES, RoutineMode,
        validate_config,
    },
    triggers,
};
use crate::sessions::Sessions;
use crate::store;
use crate::team::{
    Team, Teammate, bot_skills, face_presets, grants as bot_grants, groups, reach as bot_reach,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[derive(Default)]
pub(super) struct RollbackJournal {
    pub(super) created_bot: Option<String>,
    pub(super) created_schedules: Vec<String>,
    pub(super) created_alongside: Vec<String>,
    pub(super) created_alongside_file: bool,
    pub(super) created_alongside_dir: bool,
    pub(super) retired_schedules: Vec<ScheduleEntry>,
    pub(super) created_triggers: Vec<String>,
    pub(super) skill_backups: Vec<bot_skills::SkillBackup>,
}

impl RollbackJournal {
    fn rollback_alongside(
        home: &Path,
        created_alongside: Vec<String>,
        created_file: bool,
        created_dir: bool,
    ) {
        if !created_alongside.is_empty() {
            match AlongsideStore::load(home) {
                Ok(mut store) => {
                    for id in created_alongside.into_iter().rev() {
                        if store.get(&id).is_some()
                            && let Err(e) = store.remove(&id)
                        {
                            eprintln!("template rollback: alongside {id} remove failed: {e}");
                        }
                    }
                }
                Err(e) => eprintln!("template rollback: alongside load failed: {e}"),
            }
        }
        if created_file
            && AlongsideStore::load(home).is_ok_and(|store| store.list().is_empty())
            && let Err(e) = fs::remove_file(routine::sidecar_path(home))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("template rollback: alongside file remove failed: {e}");
        }
        if created_dir {
            let dir = home.join(routine::SIDECAR_DIR);
            if let Err(e) = fs::remove_dir(&dir)
                && !matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
                )
            {
                eprintln!("template rollback: alongside dir remove failed: {e}");
            }
        }
    }

    pub(super) fn rollback(self, sessions: &mut Sessions) {
        let home = sessions.home().to_path_buf();
        for backup in self.skill_backups.into_iter().rev() {
            match backup.prev {
                Some(bytes) => {
                    if let Err(e) = store::atomic_write(&backup.file_path, &bytes) {
                        crate::digest::faults::record(
                            &home,
                            crate::digest::faults::Place::Team,
                            format_args!("template rollback: skill restore failed: {e}"),
                        );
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
        Self::rollback_alongside(
            &home,
            self.created_alongside,
            self.created_alongside_file,
            self.created_alongside_dir,
        );
        if !self.retired_schedules.is_empty() {
            crate::schedule::restore_seeded_briefs(sessions, self.retired_schedules);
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

fn parse_alongside_config(
    entry_id: &str,
    routine: &RoutineSpec,
    is_catalog: bool,
) -> Result<Option<AlongsideConfig>, String> {
    if !routine.inputs.is_empty() && !is_catalog {
        return Err("template routine.inputs is only allowed in built-in templates".into());
    }
    if routine.mode.as_deref() != Some("alongside") || routine.inputs.is_empty() {
        return Ok(None);
    }
    let mut inputs: Vec<InputSource> = routine
        .inputs
        .iter()
        .map(|raw| InputSource::parse(raw))
        .collect::<Result<_, _>>()?;
    inputs.sort();
    inputs.dedup();
    let cfg = AlongsideConfig {
        entry_id: entry_id.to_string(),
        mode: RoutineMode::Alongside,
        inputs,
        page: routine.page.clone(),
        min_force_hours: None,
        seal: String::new(),
    };
    validate_config(&cfg)?;
    Ok(Some(cfg))
}

fn preflight_routines(
    sessions: &Sessions,
    chosen_routines: &[(usize, &RoutineSpec)],
    is_catalog: bool,
) -> Result<(), String> {
    if sessions.schedules.list()?.len() + chosen_routines.len() > MAX_ENTRIES {
        return Err(format!("too many scheduled runs (limit {MAX_ENTRIES})"));
    }
    let mut alongside_count = 0usize;
    for (_, routine) in chosen_routines {
        When::parse(&routine.when)?;
        if let Some(cmd) = &routine.precheck {
            crate::schedule::check_precheck(cmd.trim())?;
        }
        if parse_alongside_config("t1", routine, is_catalog)?.is_some() {
            alongside_count += 1;
        }
    }
    if alongside_count > 0 {
        let store = AlongsideStore::load(sessions.home())?;
        if store.list().len() + alongside_count > MAX_ROUTINES {
            return Err(format!(
                "too many alongside routines (limit {MAX_ROUTINES})"
            ));
        }
    }
    Ok(())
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
    preflight_routines(sessions, &chosen_routines, checked.is_catalog)?;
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
        // The group first: a core that stops after the roster is written leaves no bot without it.
        let id = store::new_id()?;
        journal.created_bot = Some(id.clone());
        let group = checked.manifest.bot.group;
        groups::first(&home, &id, group, checked.came_from.clone())?;
        let bot = team.make_in(Some(id), mate, None, seat)?;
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
    let mut added_morning_brief = false;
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
        if let Some(cfg) = parse_alongside_config(&entry.id, routine, checked.is_catalog)? {
            let home = sessions.home();
            let sidecar_existed = fs::symlink_metadata(routine::sidecar_path(home)).is_ok();
            let dir_existed = fs::symlink_metadata(home.join(routine::SIDECAR_DIR)).is_ok();
            let mut store = AlongsideStore::load(home)?;
            if !dir_existed {
                journal.created_alongside_dir = true;
            }
            store.upsert(cfg)?;
            journal.created_alongside.push(entry.id.clone());
            if !sidecar_existed {
                journal.created_alongside_file = true;
            }
        }
        added_schedule = true;
        added_morning_brief |= routine.page.as_deref() == Some("brief");
    }
    if added_morning_brief && checked.is_catalog && checked.manifest.bot.key == "daily-chief" {
        journal.retired_schedules = crate::schedule::retire_seeded_morning_brief(sessions)?;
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
