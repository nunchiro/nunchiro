//! `nunchiro page`: a bot's built-in pages. The core checks every put; this only reads the file and prints replies.

use nunchiro_core::api::Reply;
use nunchiro_core::pages::{PageMeta, PageReq, PageTemplate, PageView};
use std::io::Read;
use std::path::Path;

pub const USAGE: &str = "nunchiro page list [--json] (the pages bots wrote, newest first)\n\
nunchiro page show <id> [--json] (one page: its text, items and the core's own numbers)\n\
nunchiro page put <id> --template brief|loops|spend|list|report|fleet --title <title> --file <data.json> (from a bot's session: write its page)";

/// A file larger than this is refused before it is read; the core caps the stored data far lower (256 KiB).
const FILE_MAX: u64 = 1024 * 1024;

fn line(meta: &PageMeta) -> String {
    let c = &meta.changes;
    format!(
        "{}  {} · {} · by {} ({}) · {} new, {} changed, {} gone",
        meta.id,
        meta.title,
        meta.template.as_str(),
        meta.bot,
        meta.place,
        c.new,
        c.changed,
        c.gone
    )
}

fn print_page(page: &PageView) {
    println!("{}", line(&page.meta));
    if let Some(b) = &page.brief {
        println!(
            "  waiting decisions {} · open loops {} ({} overdue) · routines due {} · failed {}",
            b.waiting_decisions, b.open_loops, b.overdue_loops, b.routines_due, b.routines_failed
        );
    }
    if let Some(l) = &page.loops {
        println!(
            "  open loops on {}: {} overdue · {} waiting · {} promised",
            l.today, l.counts.overdue, l.counts.waiting, l.counts.promises
        );
    }
    if let Some(summary) = &page.data.summary {
        println!("{summary}");
    }
    for item in &page.data.items {
        let amount = item
            .amount
            .as_deref()
            .map(|a| format!(" · {a}"))
            .unwrap_or_default();
        let reference = item
            .reference
            .as_deref()
            .map(|r| format!(" · {r}"))
            .unwrap_or_default();
        println!("- {}{amount}{reference}", item.title);
    }
}

fn read_data(path: &str) -> Result<serde_json::Value, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open {path}: {e}"))?;
    let mut bytes = Vec::new();
    file.take(FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read {path}: {e}"))?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(format!("{path} is larger than {FILE_MAX} bytes"));
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("{path} is not JSON: {e}"))
}

fn parse_put(id: &str, rest: &[String]) -> Result<PageReq, String> {
    let (mut template, mut title, mut file) = (None, None, None);
    let mut iter = rest.iter();
    while let Some(flag) = iter.next() {
        let value = iter.next().ok_or(USAGE)?;
        match flag.as_str() {
            "--template" => template = Some(PageTemplate::parse(value)?),
            "--title" => title = Some(value.clone()),
            "--file" => file = Some(value.clone()),
            _ => return Err(USAGE.into()),
        }
    }
    let (Some(template), Some(title), Some(file)) = (template, title, file) else {
        return Err(USAGE.into());
    };
    Ok(PageReq::PagePut {
        id: id.into(),
        template,
        title,
        data: read_data(&file)?,
    })
}

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (request, json) = match words.as_slice() {
        ["list"] => (PageReq::PageList, false),
        ["list", "--json"] => (PageReq::PageList, true),
        ["show", id] => (PageReq::PageGet { id: (*id).into() }, false),
        ["show", id, "--json"] => (PageReq::PageGet { id: (*id).into() }, true),
        ["put", id, ..] => (parse_put(id, &args[2..])?, false),
        _ => return Err(USAGE.into()),
    };
    super::ensure_core(home)?;
    match nunchiro_core::server::call_page(home, request)? {
        Reply::Pages { pages } if !json => {
            if pages.is_empty() {
                println!("No page.");
            }
            for meta in &pages {
                println!("{}", line(meta));
            }
        }
        Reply::Page { page } if !json => print_page(&page),
        reply => println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}
