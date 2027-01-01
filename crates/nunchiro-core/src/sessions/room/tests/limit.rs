//! What a room log at its limits costs (`LOG_MAX_MESSAGES` lines, `LOG_MAX_BYTES`), once with normal and once with
//! question-heavy content. One test per process, as the highest memory is the process's own:
//!   cargo test --release -p nunchiro-core --features measure --lib -- --exact --nocapture \
//!     sessions::room::tests::limit::read_normal
use super::*;
use crate::room::{Asked, LOG_MAX_BYTES, LOG_MAX_MESSAGES};
use std::io::Write;
use std::os::fd::AsRawFd;

/// Room for the few lines the measurement adds itself.
const SPARE: usize = 40;
const SEATS: usize = 20;

#[derive(Clone, Copy, PartialEq)]
enum Content {
    Normal,
    Questions,
}

fn words(len: usize) -> String {
    let line =
        "The build is green; \"room\" reads its log, 다음 단계는 the check of src/room.rs.\n";
    let mut text = line.repeat(len / line.len() + 1);
    let mut end = len;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

/// Line `n` (from 1). With `inbox` each line goes to that seat.
fn line(n: usize, content: Content, seats: &[String], inbox: Option<&str>, ts: u64) -> String {
    let id = |n: usize| format!("m{n}");
    let place = n.div_ceil(4);
    let (worker, other) = (&seats[place % SEATS], &seats[(place + 1) % SEATS]);
    let lead = &seats[SEATS];
    let mut m = Message {
        id: id(n),
        kind: Kind::Message,
        from: worker.clone(),
        to: other.clone(),
        thread: id(n),
        reply_to: None,
        body: String::new(),
        created_by: By::Agent,
        ts,
        team: None,
        send: None,
        changed_by: None,
        question: None,
        task: None,
    };
    let first = format!("lf-{place:032x}");
    // Four lines a place: a plain ask and its reply, then a question for the Lead and its end.
    match (content, (n - 1) % 4) {
        (Content::Questions, 0) => (m.kind, m.to) = (Kind::Ask, lead.clone()),
        (Content::Questions, 1) => {
            (m.kind, m.from, m.to) = (Kind::Reply, lead.clone(), worker.clone());
            (m.thread, m.reply_to) = (id(n - 1), Some(id(n - 1)));
        }
        (Content::Questions, 2) => {
            (m.kind, m.to, m.thread) = (Kind::Ask, lead.clone(), first);
            m.question = Some(QuestionNote::Asked(Asked {
                task: Some(format!("t-{place}")),
                title: "Reads the room at its limit".into(),
                place: "/projects/some-project".into(),
                text: String::new(),
                options: (1..=4).map(|o| format!("Option {o}: keep it")).collect(),
                delivery: 1,
            }));
        }
        (Content::Questions, _) => {
            (m.kind, m.from, m.to) = (Kind::Reply, lead.clone(), PERSON.into());
            (m.thread, m.reply_to) = (first, Some(id(n - 1)));
            m.question = Some(QuestionNote::Withdrawn);
        }
        (Content::Normal, 0) => m.to = lead.clone(),
        (Content::Normal, 1) => (m.from, m.to) = (lead.clone(), worker.clone()),
        (Content::Normal, 2) => {
            (m.kind, m.from, m.to) = (Kind::Typed, lead.clone(), worker.clone());
            m.send = Some(format!("{n:032x}"));
        }
        (Content::Normal, _) => {}
    }
    if let Some(inbox) = inbox {
        m.to = inbox.into();
        if m.kind == Kind::Typed {
            (m.kind, m.send) = (Kind::Message, None);
        }
    }
    // Filled up to the mean line of a log that reaches both limits together.
    let size = LOG_MAX_BYTES as usize / LOG_MAX_MESSAGES - 1;
    let mut fill = size - serde_json::to_vec(&m).unwrap().len();
    loop {
        let text = words(fill);
        if let Some(QuestionNote::Asked(asked)) = &mut m.question {
            let mut half = text.len() / 2;
            while !text.is_char_boundary(half) {
                half -= 1;
            }
            asked.text = text[..half].into();
            m.body = text[half..].into();
        } else {
            m.body = text;
        }
        let made = serde_json::to_string(&m).unwrap();
        if made.len() <= size {
            return made + "\n";
        }
        fill -= made.len() - size;
    }
}

/// Written past the file cache, so the first read comes from the disk, and line by line, so it leaves no memory peak.
fn write_log(dir: &Path, content: Content, seats: &[String], inbox: Option<&str>) {
    fs::create_dir_all(dir).unwrap();
    let file = fs::File::create(dir.join("log.jsonl")).unwrap();
    // SAFETY: a flag of an open file.
    let set = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    assert_eq!(set, 0);
    let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
    let now = crate::queue::now_ms();
    for n in 1..=LOG_MAX_MESSAGES - SPARE {
        out.write_all(line(n, content, seats, inbox, now).as_bytes())
            .unwrap();
    }
    out.into_inner().unwrap().sync_all().unwrap();
}

/// This process's memory now and its highest so far, in MB (`phys_footprint`).
fn memory() -> (f64, f64) {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the buffer is a whole `rusage_info_v4`, the flavor asked for.
    let rc = unsafe {
        libc::proc_pid_rusage(
            std::process::id() as i32,
            libc::RUSAGE_INFO_V4,
            info.as_mut_ptr().cast(),
        )
    };
    assert_eq!(rc, 0);
    // SAFETY: the call filled it.
    let info = unsafe { info.assume_init() };
    let mb = |bytes: u64| bytes as f64 / 1e6;
    (
        mb(info.ri_phys_footprint),
        mb(info.ri_lifetime_max_phys_footprint),
    )
}

fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    println!("ROOM {what}: {ms:.1} ms");
    out
}
fn heap(what: &str) {
    let (now, most) = memory();
    println!("ROOM {what}: {now:.1} MB, highest {most:.1} MB");
}

fn seats(lead: &str, worker: &str) -> Vec<String> {
    let others = (1..SEATS).map(|n| format!("00000000-0000-4000-8000-{n:012}"));
    std::iter::once(worker.to_string())
        .chain(others)
        .chain([lead.to_string()])
        .collect()
}
fn window(f: &mut Fix, since: Option<usize>, log: Option<u64>) -> (usize, u64) {
    let project = Some(f.home.join("p"));
    let read = Request::RoomRead {
        project,
        since,
        log,
    };
    match f.core.room(None, read).unwrap() {
        Reply::RoomRead { messages, log, .. } => (messages.len(), log),
        other => panic!("{other:?}"),
    }
}
fn check(f: &mut Fix, seat: &str) -> (Vec<Message>, bool) {
    let caller = f.caller(seat);
    let request = Request::RoomCheck { project: None };
    match f.core.handle_agent(&caller, request).unwrap() {
        Reply::Room { messages, more, .. } => (
            messages.into_iter().map(|l| l.message).collect(),
            more.is_some(),
        ),
        other => panic!("{other:?}"),
    }
}

fn read(name: &str, content: Content) {
    let (mut f, lead, worker, rev) = Fix::room(name);
    let seats = seats(&lead, &worker);
    let log = Log::open(&f.core.home, &f.home.join("p"));
    write_log(log.dir(), content, &seats, None);
    let size = fs::metadata(log.dir().join("log.jsonl")).unwrap().len();
    println!("ROOM log: {} lines, {size} bytes", LOG_MAX_MESSAGES - SPARE);

    heap("memory before");
    let (got, id) = timed("first read of the window", || window(&mut f, None, None));
    assert_eq!(got, 500);
    heap("memory after the first read");
    let since = Some(LOG_MAX_MESSAGES - SPARE);
    for _ in 0..5 {
        let (got, _) = timed("later read of the window", || {
            window(&mut f, since, Some(id))
        });
        assert_eq!(got, 0);
    }
    // `rev` never read and got nothing: all of it is other seats' messages.
    for _ in 0..3 {
        let (got, more) = timed("agent check, all for others", || check(&mut f, &rev));
        assert_eq!((got.len(), more), (0, false));
        // From the start of the log again.
        fs::remove_file(log.dir().join("cursors.json")).unwrap();
    }
    for seat in [&worker, &lead] {
        while timed("agent check, its own share", || check(&mut f, seat)).1 {}
    }
    for n in 0..3 {
        let body = format!("a new line {n}");
        timed("agent send", || {
            f.call(&rev, send(Some(&worker), None, &body)).unwrap()
        });
    }
    timed("agent check of 3 new", || check(&mut f, &worker));
    timed("notice of an agent's tool call", || {
        f.core.room_context(&rev)
    });
    for _ in 0..3 {
        f.core.room.scanned = None;
        timed("tick with the look for late asks", || f.core.room_notices());
    }
    timed("asks its lead", || f.core.asks_lead(&worker, &lead));
    heap("memory after the reads under the lock");
    // As the live watch reads a room (off the registry's lock).
    let open = timed("open asks of the live watch", || {
        log.scan(|all| open_asks(all, |m| m.to != PERSON).len())
            .unwrap()
    });
    println!("ROOM open asks: {open}");
    heap("memory after the live watch");
    // The read of a start, of another room with the same log.
    let other = Log::open(&f.core.home, Path::new("/other"));
    fs::create_dir_all(other.dir()).unwrap();
    let copy = other.dir().join("log.jsonl");
    fs::copy(log.dir().join("log.jsonl"), copy).unwrap();
    let threads = timed("read of a start", || other.threads().unwrap());
    assert_eq!(threads.is_empty(), content == Content::Normal);
}

fn inbox(name: &str, content: Content) {
    let (mut f, lead, worker, _) = Fix::room(name);
    let seats = seats(&lead, &worker);
    let log = Log::open(&f.core.home, &f.home.join("p"));
    write_log(log.dir(), content, &seats, Some(&lead));
    heap("memory before");
    timed("first read of the window", || window(&mut f, None, None));
    let unread = timed("unread count", || log.unread(&lead).unwrap());
    let (mut ids, mut more) = (vec![], true);
    while more {
        let (page, left) = timed("agent check of a full inbox", || check(&mut f, &lead));
        assert!(!page.is_empty());
        let bytes = serde_json::to_vec(&page).unwrap().len();
        assert!(bytes < 8 << 20, "{bytes} bytes");
        ids.extend(page.into_iter().map(|m| m.id));
        more = left;
    }
    println!("ROOM full inbox: {unread} unread, {} read", ids.len());
    // A withdrawn question is no unread message.
    let withdrawn = |n: &usize| content == Content::Questions && n % 4 == 3;
    let want: Vec<String> = (1..=LOG_MAX_MESSAGES - SPARE)
        .filter(|n| !withdrawn(n))
        .map(|n| format!("m{n}"))
        .collect();
    assert_eq!(ids.len(), unread);
    assert!(ids == want, "each once, in order");
    heap("memory after");
}

#[test]
fn read_normal() {
    read("limit-n", Content::Normal);
}
#[test]
fn read_questions() {
    read("limit-q", Content::Questions);
}
#[test]
fn inbox_normal() {
    inbox("limit-in", Content::Normal);
}
#[test]
fn inbox_questions() {
    inbox("limit-iq", Content::Questions);
}
/// One thread fills the whole log: only its newest part is read.
#[test]
fn thread_normal() {
    let (mut f, lead, worker, _) = Fix::room("limit-th");
    let log = Log::open(&f.core.home, &f.home.join("p"));
    write_log(log.dir(), Content::Normal, &seats(&lead, &worker), None);
    let path = log.dir().join("log.jsonl");
    let text = fs::read_to_string(&path).unwrap();
    let one = |line: &str| {
        let mut m: Message = serde_json::from_str(line).unwrap();
        m.thread = "one".into();
        serde_json::to_string(&m).unwrap() + "\n"
    };
    fs::write(&path, text.lines().map(one).collect::<String>()).unwrap();
    timed("first read of the window", || window(&mut f, None, None));
    for _ in 0..3 {
        let request = Request::RoomThread {
            thread: "one".into(),
            project: None,
        };
        let read = timed("thread read", || f.call(&worker, request).unwrap());
        let last = read.last().unwrap();
        assert_eq!(last.id, format!("m{}", LOG_MAX_MESSAGES - SPARE));
        println!("ROOM thread: {} messages", read.len());
    }
}
