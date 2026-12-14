//! Pages through their requests (`pages::dispatch`): who writes a page, who asks its bot, and whose numbers a brief
//! shows.
use super::*;
use crate::pages::{PageReq, PageTemplate, dispatch};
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
    let request = PageReq::PagePut {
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
    use crate::schedule::{Last, Outcome, Run, When};
    let (mut core, launches, [seat, ..]) = family("page-brief");
    bot_seat(&mut core, &seat, "bot-a");
    let home = core.home.clone();
    // One schedule due in the next 24 hours whose last run failed, and that failure's card: the one owner item.
    let run = Run {
        kind: AgentKind::Claude,
        project: home.clone(),
        label: "nightly".into(),
        model: None,
        effort: None,
        task: None,
        teammate: None,
        level: None,
    };
    let when = When {
        at: "21:00".into(),
        daily: true,
        days: vec![],
    };
    let known = std::collections::BTreeSet::from([home.to_string_lossy().into_owned()]);
    let entry = core
        .schedules
        .add_on(run, when, None, &known, crate::queue::now_ms(), &|_| 0)
        .unwrap();
    let last = Last {
        session: None,
        at: 1,
        result: Some(Outcome::Failed),
        reason: Some("boom".into()),
    };
    core.schedules.record(&entry, last);
    core.failed_run_card(&entry.id, "boom");
    core.schedules_changed();
    let registry = Mutex::new(core);
    // The bot's data claims numbers of its own, in every text field it has.
    let fake = json!({
        "summary": "999 decisions waiting, 999 open loops",
        "items": [{"key": "waiting_decisions", "title": "waiting_decisions", "amount": "999", "text": "999"}]
    });
    put(&registry, Some(&seat), PageTemplate::Brief, fake).unwrap();
    let request = PageReq::PageGet { id: "today".into() };
    let brief = page(dispatch::run(&registry, &home, None, request.clone()))
        .brief
        .unwrap();
    assert_eq!(
        (
            brief.waiting_decisions,
            brief.routines_due,
            brief.routines_failed
        ),
        (0, 1, 1),
        "failed schedule is a receipt in Digest (0 waiting decisions), still counted in routines_failed"
    );
    assert_eq!((brief.open_loops, brief.overdue_loops), (0, 0));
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
fn page_reads_are_scoped_to_the_bot() {
    let (mut core, launches, [seat, other_seat, _, plain]) = family("page-reads");
    bot_seat(&mut core, &seat, "bot-a");
    bot_seat(&mut core, &other_seat, "bot-b");
    let home = core.home.clone();
    let registry = Mutex::new(core);
    for (caller, id) in [(&seat, "mine"), (&other_seat, "theirs")] {
        let data = json!({"items": []});
        let request = PageReq::PagePut {
            id: id.into(),
            template: PageTemplate::List,
            title: "Notes".into(),
            data,
        };
        dispatch::run(&registry, &home, Some(caller), request).unwrap();
    }
    let list = |caller: Option<&crate::grants::Caller>| match dispatch::run(
        &registry,
        &home,
        caller,
        PageReq::PageList,
    ) {
        Ok(Reply::Pages { pages }) => {
            let mut ids: Vec<String> = pages.into_iter().map(|p| p.id).collect();
            ids.sort();
            ids
        }
        other => panic!("{other:?}"),
    };
    let get = |caller: Option<&crate::grants::Caller>, id: &str| {
        dispatch::run(&registry, &home, caller, PageReq::PageGet { id: id.into() })
    };
    // A bot's seat lists and reads its own bot's pages only; another bot's page reads as absent.
    assert_eq!(list(Some(&seat)), ["mine"]);
    assert!(get(Some(&seat), "mine").is_ok());
    assert_eq!(get(Some(&seat), "theirs").unwrap_err(), "no page theirs");
    // A seat with no bot gets an empty list and a refusal.
    assert!(list(Some(&plain)).is_empty());
    let err = get(Some(&plain), "mine").unwrap_err();
    assert!(err.contains("no bot's seat"), "{err}");
    // The owner reads every page.
    assert_eq!(list(None), ["mine", "theirs"]);
    assert!(get(None, "theirs").is_ok());
    end_family(registry.into_inner().unwrap(), launches);
}

/// Two projects whose folders share one name, as their real paths.
fn same_named_projects(home: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let made = |part: &str| {
        let path = home.join("places").join(part).join("app");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::canonicalize(path).unwrap()
    };
    (made("one"), made("two"))
}
/// A bot whose place is `project`; its id.
fn bot_in(home: &std::path::Path, name: &str, project: std::path::PathBuf) -> String {
    let mate = crate::team::Teammate {
        id: String::new(),
        name: name.into(),
        job: "Keeps a page.".into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: Some(project),
        lead: false,
        level: None,
        level_max: None,
        next_level: None,
        agent: None,
    };
    let saved = crate::team::Team::open(home).save(None, mate).unwrap();
    saved.into_iter().find(|t| t.name == name).unwrap().id
}
/// An owner card that carries `place`, as the window reads a card's place.
fn card_in(core: &mut Sessions, seat: &crate::grants::Caller, place: &std::path::Path) -> String {
    let ask = crate::queue::OwnerAsk::Roadmap {
        place: place.to_path_buf(),
        text: "1. Ship · open".into(),
    };
    core.queue.ask_owner(&seat.id, ask).unwrap()
}
fn card_ref(card: &str) -> serde_json::Value {
    json!({"items": [{"key": "c", "title": "Approve", "ref": format!("card:{card}")}]})
}

#[test]
fn page_card_ref_outside_its_place_is_refused() {
    let (mut core, launches, [seat, ..]) = family("page-card-place");
    let home = core.home.clone();
    let (mine, theirs) = same_named_projects(&home);
    let bot = bot_in(&home, "Mina", mine.clone());
    bot_seat(&mut core, &seat, &bot);
    let own_card = card_in(&mut core, &seat, &mine);
    let other_card = card_in(&mut core, &seat, &theirs);
    let registry = Mutex::new(core);
    // Another project's card, even one whose folder has the same name, is refused, and nothing is written.
    let err = put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        card_ref(&other_card),
    )
    .unwrap_err();
    assert_eq!(
        err,
        format!("ref card:{other_card} is not a waiting card of this page's place")
    );
    assert!(!home.join("pages/today").exists());
    // A card the core does not hold proves no place either.
    let err = put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        card_ref("gone-1"),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "ref card:gone-1 is not a waiting card of this page's place"
    );
    // The page's own place's card is kept.
    let made = page(put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        card_ref(&own_card),
    ));
    assert_eq!(
        made.data.items[0].reference,
        Some(format!("card:{own_card}"))
    );
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn page_place_is_stored_as_canonical_path_not_folder_name() {
    let (mut core, launches, [seat, other_seat, ..]) = family("page-place-path");
    let home = core.home.clone();
    let (one, two) = same_named_projects(&home);
    let mina = bot_in(&home, "Mina", one.clone());
    let noor = bot_in(&home, "Noor", two.clone());
    bot_seat(&mut core, &seat, &mina);
    bot_seat(&mut core, &other_seat, &noor);
    let card_two = card_in(&mut core, &other_seat, &two);
    let registry = Mutex::new(core);
    let put_as = |caller: Option<&crate::grants::Caller>, id: &str, data: serde_json::Value| {
        let request = PageReq::PagePut {
            id: id.into(),
            template: PageTemplate::List,
            title: "Notes".into(),
            data,
        };
        dispatch::run(&registry, &home, caller, request)
    };
    // Each page keeps its bot's project as its real path: two folders named "app" are two places.
    let a = page(put_as(Some(&seat), "today", json!({"items": []})));
    let b = page(put_as(Some(&other_seat), "other", json!({"items": []})));
    assert_eq!(a.meta.place, one.to_string_lossy());
    assert_eq!(b.meta.place, two.to_string_lossy());
    // A page an older build kept holds only the folder's name: it matches no project's cards, not even the one whose
    // folder has that name.
    let meta_file = home.join("pages/today/page.json");
    let mut meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&meta_file).unwrap()).unwrap();
    meta["place"] = json!("app");
    std::fs::write(&meta_file, serde_json::to_vec(&meta).unwrap()).unwrap();
    let err = put_as(None, "today", card_ref(&card_two)).unwrap_err();
    assert!(
        err.contains("not a waiting card of this page's place"),
        "{err}"
    );
    // Its bot's next put stores the bot's real path in place of the name.
    let moved = page(put_as(Some(&seat), "today", json!({"items": []})));
    assert_eq!(moved.meta.place, one.to_string_lossy());
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn get_page_of_another_bot_always_says_no_page() {
    let (mut core, launches, [seat, other_seat, ..]) = family("page-no-page");
    bot_seat(&mut core, &seat, "bot-a");
    bot_seat(&mut core, &other_seat, "bot-b");
    let home = core.home.clone();
    let registry = Mutex::new(core);
    let request = PageReq::PagePut {
        id: "theirs".into(),
        template: PageTemplate::List,
        title: "Notes".into(),
        data: json!({"items": []}),
    };
    dispatch::run(&registry, &home, Some(&other_seat), request).unwrap();
    let get = |id: &str| {
        dispatch::run(
            &registry,
            &home,
            Some(&seat),
            PageReq::PageGet { id: id.into() },
        )
        .unwrap_err()
    };
    let dir = home.join("pages/theirs");
    // Missing, whole, torn (no data.json), corrupt data and corrupt page.json all read the same to another bot.
    assert_eq!(get("missing"), "no page missing");
    assert_eq!(get("theirs"), "no page theirs");
    std::fs::rename(dir.join("data.json"), dir.join("aside.json")).unwrap();
    assert_eq!(get("theirs"), "no page theirs");
    std::fs::write(dir.join("data.json"), b"{not json").unwrap();
    assert_eq!(get("theirs"), "no page theirs");
    std::fs::write(dir.join("page.json"), b"{").unwrap();
    assert_eq!(get("theirs"), "no page theirs");
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn page_bot_put_takes_the_bots_current_place() {
    let (mut core, launches, [seat, ..]) = family("page-place-now");
    let home = core.home.clone();
    let (_, other) = same_named_projects(&home);
    // A project whose folder is named "home": an older build stored that name, which reads like Home's place.
    let named_home = home.join("places").join("three").join("home");
    std::fs::create_dir_all(&named_home).unwrap();
    let named_home = std::fs::canonicalize(named_home).unwrap();
    let bot = bot_in(&home, "Mina", named_home.clone());
    bot_seat(&mut core, &seat, &bot);
    let other_card = card_in(&mut core, &seat, &other);
    let registry = Mutex::new(core);
    page(put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        json!({"items": []}),
    ));
    let meta_file = home.join("pages/today/page.json");
    let mut meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&meta_file).unwrap()).unwrap();
    meta["place"] = json!("home");
    std::fs::write(&meta_file, serde_json::to_vec(&meta).unwrap()).unwrap();
    // The bot's put takes the bot's place now, not the stored one: another project's card is refused.
    let err = put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        card_ref(&other_card),
    )
    .unwrap_err();
    assert_eq!(
        err,
        format!("ref card:{other_card} is not a waiting card of this page's place")
    );
    let moved = page(put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        json!({"items": []}),
    ));
    assert_eq!(moved.meta.place, named_home.to_string_lossy());
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn home_bot_page_may_reference_a_card_of_any_project() {
    let (mut core, launches, [seat, ..]) = family("page-home-cards");
    bot_seat(&mut core, &seat, "bot-a");
    let (project, _) = same_named_projects(&core.home);
    let card = card_in(&mut core, &seat, &project);
    let registry = Mutex::new(core);
    // A Home bot's page reads like Home's Decisions, which shows every project's cards.
    let made = page(put(
        &registry,
        Some(&seat),
        PageTemplate::List,
        card_ref(&card),
    ));
    assert_eq!(made.meta.place, "home");
    assert_eq!(made.data.items[0].reference, Some(format!("card:{card}")));
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn own_damaged_page_shows_its_own_error() {
    let (mut core, launches, [seat, other_seat, ..]) = family("page-own-error");
    bot_seat(&mut core, &seat, "bot-a");
    bot_seat(&mut core, &other_seat, "bot-b");
    let home = core.home.clone();
    let registry = Mutex::new(core);
    let request = PageReq::PagePut {
        id: "mine".into(),
        template: PageTemplate::List,
        title: "Notes".into(),
        data: json!({"items": []}),
    };
    dispatch::run(&registry, &home, Some(&seat), request).unwrap();
    let get = |caller: &crate::grants::Caller| {
        dispatch::run(
            &registry,
            &home,
            Some(caller),
            PageReq::PageGet { id: "mine".into() },
        )
        .unwrap_err()
    };
    let dir = home.join("pages/mine");
    // Its own bot hears what is wrong with the page; another bot still hears only "no page".
    std::fs::write(dir.join("data.json"), b"{not json").unwrap();
    assert!(
        get(&seat).starts_with("parse page mine data: "),
        "{}",
        get(&seat)
    );
    assert_eq!(get(&other_seat), "no page mine");
    // A page.json that does not read whole but still names its bot.
    let meta_file = dir.join("page.json");
    let mut meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&meta_file).unwrap()).unwrap();
    meta["title"] = json!(7);
    std::fs::write(&meta_file, serde_json::to_vec(&meta).unwrap()).unwrap();
    assert!(
        get(&seat).starts_with("parse page mine metadata: "),
        "{}",
        get(&seat)
    );
    assert_eq!(get(&other_seat), "no page mine");
    end_family(registry.into_inner().unwrap(), launches);
}

#[test]
fn page_ask_is_owner_only() {
    let (mut core, launches, [seat, ..]) = family("page-ask-owner");
    bot_seat(&mut core, &seat, "bot-a");
    let ask = PageReq::PageAsk {
        id: "today".into(),
        text: "What changed?".into(),
    };
    // Static access authorization refuses it first, and the page's dispatch again.
    assert_eq!(
        nunchiro_safety::authorize(
            ask.clone(),
            nunchiro_safety::CallerClass::SessionAgent { home_locked: false }
        )
        .unwrap_err(),
        nunchiro_safety::AuthRefusal::AgentDenied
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
    fake_agents();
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
    let ask = PageReq::PageAsk {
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
