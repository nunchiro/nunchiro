use super::*;
use crate::staffing::rows::{DEFAULT_KEY, on_here};
use crate::team::{Level, Opener, Team, Teammate, open_seat, pick_words};
use serde_json::json;

/// Bots and schedules read the old levels. The default that the page writes is for tasks only.
#[test]
fn page_default_changes_no_bot_and_no_schedule() {
    let _on = on_here();
    let (registry, home, _) = ended_core("page-default");
    approve_fake_claude(&home, &[]);
    let bot = |name: &str, lead: bool| {
        let mate = Teammate {
            id: String::new(),
            name: name.into(),
            job: "Keeps the house.".into(),
            kind: AgentKind::Claude,
            model: None,
            effort: None,
            project: None,
            lead,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        };
        let all = Team::open(&home).save(None, mate).unwrap();
        all.into_iter().find(|m| m.name == name).unwrap().id
    };
    let open = |id: &str, level| {
        let opened = open_seat(&registry, id, None, level, Opener::Window);
        opened.unwrap().session
    };
    let chief = open(&bot("Chief", true), None);
    let caller = crate::grants::Caller {
        id: chief.id,
        project: chief.project,
    };
    let haiku = pick_words(AgentKind::Claude, Some("haiku"), None);
    let cells = json!({"claude": {"light": {"model": "opus"}}});
    for (name, default) in [
        ("Levels", None),
        ("Order", Some(json!("order"))),
        ("Cells", Some(cells)),
    ] {
        if let Some(value) = default {
            let mut core = registry.lock().unwrap();
            core.settings.features.insert(DEFAULT_KEY.into(), value);
        }
        // A new bot each time: an open seat would be used again with the model that it has.
        let seat = open(&bot(name, false), Some(Level::Light));
        assert_eq!(seat.model.as_deref(), Some("haiku"), "{name}");
        let card = registry.lock().unwrap().schedule_propose(
            &caller,
            name,
            "daily 09:00",
            "Read the notes".into(),
            None,
        );
        let Ok(Reply::Text { text }) = card else {
            panic!("no card for {name}")
        };
        assert!(text.contains(&haiku), "{text}");
    }
    let _ = registry.lock().unwrap().handle(Request::Stop);
    fs::remove_dir_all(home).unwrap();
}
