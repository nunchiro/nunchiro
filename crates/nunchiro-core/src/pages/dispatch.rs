//! Page requests, served off the registry lock: `store` reads and writes the page files, and the lock is held only to
//! name the caller's bot, to count the brief's numbers and to deliver the owner's ask.
use super::{PageLoops, PageMeta, PageTemplate, PageView};
use crate::api::{Reply, Request, Response};
use crate::grants::Caller;
use crate::sessions::Sessions;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};

/// One put at a time, so two bots cannot both make the same new page.
static PUT: Mutex<()> = Mutex::new(());

pub(crate) fn is_page(request: &Request) -> bool {
    matches!(
        request,
        Request::PageList
            | Request::PageGet { .. }
            | Request::PagePut { .. }
            | Request::PageAsk { .. }
    )
}

/// The socket's off-lock step (server.rs): a page request runs here, any other goes on to the templates' step.
#[allow(clippy::result_large_err)]
pub(crate) fn try_off_lock<'a>(
    sessions: MutexGuard<'a, Sessions>,
    home: &Path,
    registry: &Mutex<Sessions>,
    stopping: &AtomicBool,
    caller: Option<&Caller>,
    request: Request,
) -> Result<Response, (MutexGuard<'a, Sessions>, Request)> {
    if !is_page(&request) {
        return crate::templates::dispatch::try_off_lock(
            sessions, home, registry, stopping, caller, request,
        );
    }
    drop(sessions);
    Ok(run(registry, home, caller, request))
}

fn lock(registry: &Mutex<Sessions>) -> Result<MutexGuard<'_, Sessions>, String> {
    registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())
}

/// One page request. `caller` None is the owner (the window, the owner's socket); `check_agent` already refused a
/// session's ask, and this refuses it again.
pub(crate) fn run(
    registry: &Mutex<Sessions>,
    home: &Path,
    caller: Option<&Caller>,
    request: Request,
) -> Response {
    match request {
        Request::PageList => {
            // A bot's seat lists its own bot's pages only; a session that is no bot's seat has none.
            let reader = match caller {
                Some(caller) => match lock(registry)?.page_author(caller) {
                    Ok((bot, _)) => Some(bot),
                    Err(_) => return Ok(Reply::Pages { pages: Vec::new() }),
                },
                None => None,
            };
            let mut pages = super::list_pages(home)?;
            if let Some(bot) = reader {
                pages.retain(|p| p.bot == bot);
            }
            Ok(Reply::Pages { pages })
        }
        Request::PageGet { id } => {
            let reader = match caller {
                Some(caller) => Some(lock(registry)?.page_author(caller)?.0),
                None => None,
            };
            view(registry, home, &id, reader.as_deref()).map(|page| Reply::Page { page })
        }
        Request::PagePut {
            id,
            template,
            title,
            data,
        } => {
            let core = lock(registry)?;
            let author = match caller {
                Some(caller) => Some(core.page_author(caller)?),
                None => None,
            };
            let cards = core.page_card_places();
            drop(core);
            let reader = author.as_ref().map(|(bot, _)| bot.clone());
            let meta = put(home, &id, template, &title, author, &data, &cards)?;
            view(registry, home, &meta.id, reader.as_deref()).map(|page| Reply::Page { page })
        }
        Request::PageAsk { .. } if caller.is_some() => {
            Err("a page's ask is the owner's own words: only the owner sends one".into())
        }
        Request::PageAsk { id, text } => ask(registry, home, &id, &text),
        _ => Err("not a page request".into()),
    }
}

/// The first put makes the page its bot's; a later one comes from that bot or the owner and keeps the bot. A bot's put
/// takes the bot's place now (a place an older build stored as a folder name, or the bot's old project, goes); the
/// owner's put keeps the stored place.
fn put(
    home: &Path,
    id: &str,
    template: PageTemplate,
    title: &str,
    author: Option<(String, String)>,
    data: &serde_json::Value,
    cards: &HashMap<String, String>,
) -> Result<PageMeta, String> {
    let _one = PUT.lock().unwrap_or_else(|e| e.into_inner());
    let (bot, place) = match (super::read_meta(home, id)?, author) {
        (None, None) => {
            return Err(format!(
                "no page {id}: a page is made from a bot's session (`nunchiro page put`)"
            ));
        }
        (None, Some(who)) => who,
        (Some(meta), Some((bot, _))) if meta.bot != bot => {
            return Err(format!(
                "page {id} belongs to another bot: only that bot or the owner changes it"
            ));
        }
        (Some(meta), Some((_, place))) => (meta.bot, place),
        (Some(meta), _) => (meta.bot, meta.place),
    };
    check_card_refs(&place, data, cards)?;
    super::put_page(
        home,
        id,
        template,
        title,
        &bot,
        &place,
        data,
        crate::queue::now_ms(),
    )
}

/// A Home page's place, as `Sessions::page_author` names it; any other place is a project's real path.
const HOME: &str = "home";

/// A page draws only its own place's cards, as Decisions scopes them: a Home page any card, a project's page the cards
/// whose place is its project. A card the core does not hold proves no place, and neither does a bare folder name.
fn check_card_refs(
    place: &str,
    data: &serde_json::Value,
    cards: &HashMap<String, String>,
) -> Result<(), String> {
    if place == HOME {
        return Ok(());
    }
    let items = data["items"].as_array().into_iter().flatten();
    for card in items.filter_map(|item| item["ref"].as_str()?.strip_prefix("card:")) {
        if cards.get(card).map(String::as_str) != Some(place) {
            return Err(format!(
                "ref card:{card} is not a waiting card of this page's place"
            ));
        }
    }
    Ok(())
}

/// The page with the core's own numbers for its template, counted now. The bot's data never carries them, and only the
/// owner gets them: the digest and the open loops are the owner's and the Home lead's. `reader` is the reading seat's
/// bot; None is the owner.
fn view(
    registry: &Mutex<Sessions>,
    home: &Path,
    id: &str,
    reader: Option<&str>,
) -> Result<PageView, String> {
    // Another bot's page reads as absent to a bot's seat, so its words and its place stay that bot's. Its owner is read
    // first: a missing, torn or corrupt page of another bot gives the same answer as none. A page.json that does not
    // read whole tells only the bot it still names what is wrong.
    if let Some(bot) = reader {
        match super::read_meta(home, id) {
            Ok(Some(meta)) if meta.bot == bot => {}
            Err(e) if super::store::page_bot(home, id).as_deref() == Some(bot) => return Err(e),
            _ => return Err(format!("no page {id}")),
        }
    }
    let (meta, data) = super::get_page(home, id)?;
    if reader.is_some_and(|bot| bot != meta.bot) {
        return Err(format!("no page {id}"));
    }
    let mut page = PageView {
        meta,
        data,
        brief: None,
        loops: None,
    };
    if reader.is_some() {
        return Ok(page);
    }
    let now = crate::queue::now_ms();
    let today = crate::loops::today(now);
    match page.meta.template {
        PageTemplate::Brief => {
            let mut counts = lock(registry)?.page_brief_counts(now);
            // As the digest: a store that cannot be read counts as none here.
            let open = crate::loops::Loops::open(home).list().unwrap_or_default();
            let loops = crate::loops::counts(&open, &today);
            counts.open_loops = loops.promises + loops.waiting;
            counts.overdue_loops = loops.overdue;
            page.brief = Some(counts);
        }
        PageTemplate::Loops => {
            let open = crate::loops::Loops::open(home).list()?;
            page.loops = Some(PageLoops {
                counts: crate::loops::counts(&open, &today),
                loops: open,
                today,
            });
        }
        _ => {}
    }
    Ok(page)
}

/// The owner's words to the page's bot, below a fenced reference to the page: the same path as the Bots view's hand-
/// over (`team::Op::BotHand`), which opens the bot's seat when none is open.
fn ask(registry: &Mutex<Sessions>, home: &Path, id: &str, text: &str) -> Response {
    if text.trim().is_empty() {
        return Err("say what to ask the page's bot".into());
    }
    let meta = super::read_meta(home, id)?.ok_or_else(|| format!("no page {id}"))?;
    let message = super::format_ask_message(&meta.id, &meta.data_hash, text);
    let opened =
        crate::team::open_seat(registry, &meta.bot, None, None, crate::team::Opener::Window)?;
    lock(registry)?.prompt_as_user(&opened.session.id, message)?;
    Ok(Reply::PageAsked {
        session: opened.session.id,
    })
}
