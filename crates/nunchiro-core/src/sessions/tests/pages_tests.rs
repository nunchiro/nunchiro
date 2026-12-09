//! Pages through their requests (`pages::dispatch`): who writes a page, who asks its bot, and whose numbers a brief
//! shows.
use super::*;
use crate::pages::{PageTemplate, dispatch};
use serde_json::json;
use std::sync::Mutex;

/// `caller` becomes the live seat of bot `bot`.
fn bot_seat(core: &mut Sessions, caller: &crate::grants::Caller, bot: &str) {
    core.entries.get_mut(&caller.id).unwrap().meta.teammate = Some(bot.into());
}
fn put(
    registry: &Mutex<Sessions>,
    caller: Option<&crate::grants::Caller>,
    template: PageTemplate,
    data: serde_json::Value,
) -> Response {
    let home = registry.lock().unwrap().home.clone();
    let request = Request::PagePut {
        id: "today".into(),
        template,
        title: "Today".into(),
        data,
    };
    dispatch::run(registry, &home, caller, request)
}
fn page(reply: Response) -> crate::pages::PageView {
    match reply {
        Ok(Reply::Page { page }) => page,
        other => panic!("{other:?}"),
    }
}

#[test]
fn page_put_only_from_the_pages_bot() {
    let (mut core, launches, [seat, other_seat, _, plain]) = family("page-put");
    bot_seat(&mut core, &seat, "bot-a");
    bot_seat(&mut core, &other_seat, "bot-b");
    let home = core.home.clone();
    let registry = Mutex::new(core);
    let one = json!({"items": [{"key": "a", "title": "One"}]});
    // A seat with no bot makes no page, and neither does the owner.
    let err = put(&registry, Some(&plain), PageTemplate::List, one.clone()).unwrap_err();
    assert!(err.contains("no bot's seat"), "{err}");
    let err = put(&registry, None, PageTemplate::List, one.clone()).unwrap_err();
    assert!(err.contains("bot's session"), "{err}");
    assert!(!home.join("pages/today").exists());
    // The first put makes the page bot-a's.
    let made = page(put(&registry, Some(&seat), PageTemplate::List, one.clone()));
    assert_eq!(
        (made.meta.bot.as_str(), made.meta.place.as_str()),
        ("bot-a", "home")
    );
    // Another bot is refused, and nothing changes.
    let err = put(
        &registry,
        Some(&other_seat),
        PageTemplate::List,
        json!({"items": []}),
    )
    .unwrap_err();
    assert!(err.contains("another bot"), "{err}");
    let (meta, data) = crate::pages::get_page(&home, "today").unwrap();
    assert_eq!(meta.data_hash, made.meta.data_hash);
    assert_eq!(data.items.len(), 1);
    // The page's bot and the owner change it; it stays bot-a's.
    let two = json!({"items": [{"key": "a", "title": "One"}, {"key": "b", "title": "Two"}]});
    assert_eq!(
        page(put(&registry, Some(&seat), PageTemplate::List, two))
            .meta
            .changes
            .new,
        1
    );
    let by_owner = page(put(&registry, None, PageTemplate::List, one));
    assert_eq!(by_owner.meta.bot, "bot-a");
    assert_eq!(by_owner.meta.changes.gone, 1);
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn brief_numbers_come_from_core() {
    let (mut core, launches, [seat, ..]) = family("page-brief");
    bot_seat(&mut core, &seat, "bot-a");
    let home = core.home.clone();
    let registry = Mutex::new(core);
    // The bot's data claims numbers of its own, in every text field it has.
    let fake = json!({
        "summary": "999 decisions waiting, 999 open loops",
        "items": [{"key": "waiting_decisions", "title": "waiting_decisions", "amount": "999", "text": "999"}]
    });
    put(&registry, Some(&seat), PageTemplate::Brief, fake).unwrap();
    let expected = registry
        .lock()
        .unwrap()
        .page_brief_counts(crate::queue::now_ms());
    let request = Request::PageGet { id: "today".into() };
    let shown = page(dispatch::run(&registry, &home, None, request.clone()));
    assert_eq!(
        shown.brief,
        Some(expected),
        "the owner sees the core's counts"
    );
    assert_eq!(shown.brief.unwrap().waiting_decisions, 0);
    // A loop the user owes counts, as `task digest` counts it.
    let row = crate::loops::Row {
        id: String::new(),
        kind: crate::loops::Kind::Promise,
        who: "Dana".into(),
        what: "the deck".into(),
        due: Some("2000-01-01".into()),
        source: "test".into(),
        at: 0,
        closed: None,
        asked: false,
    };
    crate::loops::Loops::open(&home).add(row, 1).unwrap();
    let brief = page(dispatch::run(&registry, &home, None, request.clone()))
        .brief
        .unwrap();
    assert_eq!((brief.open_loops, brief.overdue_loops), (1, 1));
    // An agent reads the page's own data, never the owner's numbers.
    let read = page(dispatch::run(&registry, &home, Some(&seat), request));
    assert_eq!(read.brief, None);
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn page_ask_is_owner_only() {
    let (mut core, launches, [seat, ..]) = family("page-ask-owner");
    bot_seat(&mut core, &seat, "bot-a");
    let ask = Request::PageAsk {
        id: "today".into(),
        text: "What changed?".into(),
    };
    // The agent check refuses it first, and the page's dispatch again.
    assert_eq!(
        core.check_agent(&seat, &ask).unwrap_err(),
        "operation not granted"
    );
    let home = core.home.clone();
    let registry = Mutex::new(core);
    put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        json!({"items": []}),
    )
    .unwrap();
    let err = dispatch::run(&registry, &home, Some(&seat), ask).unwrap_err();
    assert!(err.contains("only the owner"), "{err}");
    let core = registry.into_inner().unwrap();
    let meta = &core.entries[&seat.id].meta;
    assert!(
        meta.send_queue.is_empty() && meta.send_log.is_empty(),
        "nothing reached the bot"
    );
    end_family(core, launches);
}

#[test]
fn page_ask_reaches_the_bot_with_the_fenced_reference() {
    let (mut core, launches, [seat, ..]) = family("page-ask-fenced");
    // The page is the bot's; the ask opens (or reuses) the bot's seat as the Bots view's hand-over does.
    let team = crate::team::Team::open(&core.home);
    let mate = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "Mina".into(),
                job: "Writes the morning brief.".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()
        .remove(0);
    {
        let meta = &mut core.entries.get_mut(&seat.id).unwrap().meta;
        meta.teammate = Some(mate.id.clone());
        meta.kind = AgentKind::Claude;
        (meta.project, meta.cwd) = (team.home(), team.home());
    }
    let home = core.home.clone();
    let registry = Mutex::new(core);
    let made = page(put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        json!({"items": []}),
    ));
    let ask = Request::PageAsk {
        id: "today".into(),
        text: "What changed overnight?".into(),
    };
    let Ok(Reply::PageAsked { session }) = dispatch::run(&registry, &home, None, ask) else {
        panic!("the owner's ask is delivered")
    };
    let core = registry.into_inner().unwrap();
    assert_eq!(
        core.entries[&session].meta.teammate.as_deref(),
        Some(mate.id.as_str()),
        "the bot's seat gets it"
    );
    let meta = &core.entries[&session].meta;
    let sent: Vec<String> = meta
        .send_queue
        .iter()
        .chain(&meta.send_log)
        .map(|s| s.content.clone())
        .collect();
    let expected = format!(
        "```reference\nPage today at {}\n```\n\nWhat changed overnight?",
        made.meta.data_hash
    );
    // A seat it opened got its brief first; the ask comes after it, once.
    assert_eq!(sent.last(), Some(&expected), "{sent:?}");
    assert_eq!(
        sent.iter().filter(|s| s.contains("Page today at")).count(),
        1
    );
    end_family(core, launches);
}
