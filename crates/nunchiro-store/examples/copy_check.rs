//! Proves one copy and one way back on a private database, for example one that `import_check` made: 200 saves, a copy, a
//! damaged file, the copy in its place, and the same records as before. It damages the database that it gets.
//!
//! cargo run -p nunchiro-store --example copy_check -- PRIVATE_DATABASE
use nunchiro_store::{Cause, Started, Store, newest_good, put_back};
use std::{fs, path::Path, time::Instant};

const KINDS: [&str; 17] = [
    "task",
    "place",
    "hosted",
    "take",
    "ledger",
    "card",
    "deleted",
    "seen",
    "held",
    "resolved",
    "done_at",
    "item_meta",
    "board",
    "road",
    "road_previous",
    "package",
    "copy-check",
];

fn main() -> Result<(), String> {
    let path = std::env::args().nth(1).ok_or("give: private database")?;
    let path = Path::new(&path);
    let store = Store::open(path)?;
    let cause = Cause {
        who: "copy-check".into(),
        started: Started::Command,
        why: None,
        app: "copy-check".into(),
        mask: |text| text.into(),
    };
    for i in 0..200 {
        let body = format!("{{\"step\":{i}}}");
        let saved = store.save(&cause, |t| t.put("copy-check", "row", i, None, body));
        saved.map_err(|e| format!("{e:?}"))?;
    }
    let start = Instant::now();
    let head = store.copy_when_due()?.ok_or("a copy stands already")?;
    println!("copy of head {head}: {:?}", start.elapsed());
    let (saved, id) = (store.read(), format!("{}-back", store.id()));
    drop(store);
    fs::write(path, "damaged").map_err(|e| e.to_string())?;
    if Store::open(path).is_ok() {
        return Err("a damaged database was opened".into());
    }
    let start = Instant::now();
    let copy = newest_good(path)?.ok_or("no good copy")?;
    let bytes = fs::metadata(&copy.path).map_err(|e| e.to_string())?.len();
    let back = put_back(path, copy.number, &id)?;
    println!("put back, {bytes} bytes packed: {:?}", start.elapsed());
    let kept = back.kept.ok_or("the damaged file was not kept")?;
    if fs::read(kept).map_err(|e| e.to_string())? != b"damaged" {
        return Err("the damaged file was changed".into());
    }
    let now = Store::open(path)?.read();
    // Not the lines to send: those are held now.
    let same = back.head == head && KINDS.iter().all(|kind| now.list(kind) == saved.list(kind));
    same.then(|| println!("the same records as before"))
        .ok_or("the records differ".into())
}
