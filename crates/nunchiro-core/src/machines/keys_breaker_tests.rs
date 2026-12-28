//! Breaker tests for requests that ride on the ControlMaster, with the real ssh: an sshd of this test on 127.0.0.1, its
//! own keys, and every file in a temporary folder. The user's ssh folder is neither read nor written: the ssh here
//! gets a config file and names every key and host file itself.
use super::*;
use std::process::{Child, Command, Stdio};

const READS: &str = "reads";
const RELAYED: &str = "relayed";

struct Bench {
    dir: tempfile::TempDir,
    home: PathBuf,
    sshd: Child,
    masters: Vec<Child>,
}
impl Drop for Bench {
    fn drop(&mut self) {
        for child in self.masters.iter_mut().chain([&mut self.sshd]) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Waits up to 20 s. The shared `wait_until` belongs to the integration tests.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out: {what}");
}

fn key_text() -> Request {
    let id = store::new_id().unwrap();
    serde_json::from_value(serde_json::json!({"op":"send_text","id":id,"text":"k"})).unwrap()
}

impl Bench {
    /// `max_sessions`: how many sessions sshd takes on one connection (0: the connection stands, each session is refused).
    fn new(max_sessions: u32) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let at = |name: &str| root.join(name).display().to_string();
        let put = |name: &str, text: String| fs::write(root.join(name), text).unwrap();
        for key in ["host", "other", "user"] {
            let made = Command::new("/usr/bin/ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-C", key, "-f", &at(key)])
                .status()
                .unwrap();
            assert!(made.success());
        }
        fs::copy(root.join("user.pub"), root.join("authorized")).unwrap();
        for (file, key) in [("known", "host.pub"), ("known-other", "other.pub")] {
            let key = fs::read_to_string(root.join(key)).unwrap();
            put(file, format!("box {key}"));
        }
        for file in [READS, RELAYED, "argv"] {
            put(file, String::new());
        }
        let ack = serde_json::to_string(&Response::Ok(Reply::Ack)).unwrap();
        let output = serde_json::to_string(&Response::Ok(Reply::Output {
            data: vec![],
            start: 0,
            end: 0,
            truncated: false,
        }))
        .unwrap();
        put("ack.json", ack);
        put("output.json", output);
        // The other core: sshd runs this for every command, so no installed nunchiro is ever started. It runs it in the
        // login shell, which reads start files in HOME: the bench's own HOME, or this Mac's start files could set LANG.
        put(
            "relay",
            format!(
                r#"case "$SSH_ORIGINAL_COMMAND" in
*--stream*)
  printf '%s\n' '{{"type":"hello","protocol":{PROTOCOL},"version":"0"}}' '{{"type":"sessions","seq":1,"sessions":[]}}'
  exec cat >/dev/null ;;
*)
  printf '%s\n' "$LANG" >> '{langs}'
  if [ -e '{hook}' ]; then . '{hook}'; fi
  request=$(cat)
  printf '%s\n' "$request" >> '{relayed}'
  case "$request" in *'"op":"read"'*) cat '{output}' ;; *) cat '{ack}' ;; esac ;;
esac
"#,
                relayed = at(RELAYED),
                langs = at("langs"),
                hook = at("hook"),
                output = at("output.json"),
                ack = at("ack.json"),
            ),
        );
        put("seen", format!("echo read >> '{}'\n", at(READS)));
        put(
            "config",
            format!(
                "SendEnv LANG LC_*\nMatch originalhost box exec \"/bin/sh {}\"\n  Compression no\n",
                at("seen")
            ),
        );
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        put(
            "sshd_config",
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile none\nAuthorizedKeysFile {}\nStrictModes no\n\
                 UsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nLogLevel VERBOSE\n\
                 MaxSessions {max_sessions}\nAcceptEnv LANG LC_*\nSetEnv HOME={}\nForceCommand /bin/sh {}\n",
                at("host"),
                at("authorized"),
                root.display(),
                at("relay"),
            ),
        );
        // ssh keeps the first value of an option and the last -F. So these hold whatever the core adds, a request that
        // wrongly connects by itself reaches this sshd (and is counted), and a core that names another config is obeyed.
        put(
            "ssh",
            format!(
                r#"#!/bin/sh
printf '%s\n' "$*" >> '{argv}'
if [ -e '{drop}' ]; then rm -f "$(cat '{drop}')" '{drop}'; fi
exec /usr/bin/ssh -F '{config}' -o HostName=127.0.0.1 -o Port={port} -o HostKeyAlias=box -o IdentityFile='{user}' \
  -o IdentitiesOnly=yes -o IdentityAgent=none -o UpdateHostKeys=no -o UserKnownHostsFile='{known}' \
  -o GlobalKnownHostsFile=/dev/null "$@"
"#,
                argv = at("argv"),
                drop = at("drop"),
                config = at("config"),
                user = at("user"),
                known = at("known"),
            ),
        );
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        fs::set_permissions(root.join("ssh"), mode).unwrap();
        // nextest gives each test a process of its own.
        unsafe { std::env::set_var("NUNCHIRO_SSH", root.join("ssh")) };
        let log = fs::File::create(root.join("sshd.log")).unwrap();
        let sshd = Command::new("/usr/sbin/sshd")
            .args(["-D", "-e", "-f", &at("sshd_config")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let home = root.join("h");
        fs::create_dir(&home).unwrap();
        let bench = Self {
            dir,
            home,
            sshd,
            masters: vec![],
        };
        until("sshd listens", || {
            bench.text("sshd.log").contains("Server listening")
        });
        bench
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }
    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }
    /// How often ssh read the user's settings, how many connections sshd got, how many requests the other core got.
    fn counts(&self) -> (usize, usize, usize) {
        (
            self.text(READS).lines().count(),
            self.text("sshd.log").matches("Connection from ").count(),
            self.text(RELAYED).lines().count(),
        )
    }
    /// A master of this test's own, so that the test, not the channel, decides when it dies and what it leaves.
    fn master(&mut self, slot: usize) -> PathBuf {
        let path = control_path(&self.home, slot).unwrap();
        let mut control = std::ffi::OsString::from("ControlPath=");
        control.push(&path);
        let child = Command::new(self.path("ssh"))
            .args(["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes"])
            .args(["-o", "ControlMaster=yes", "-o"])
            .arg(control)
            .args(["-N", "box"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.masters.push(child);
        until("the master's socket", || path.exists());
        path
    }
    fn kill_last_master(&mut self) {
        let mut master = self.masters.pop().unwrap();
        master.kill().unwrap();
        master.wait().unwrap();
    }
    /// A registry that still believes the channel in `slot` is up.
    fn up(&self, slot: usize) -> Arc<Mutex<Sessions>> {
        let mut sessions = Sessions::open(&self.home).unwrap();
        let mut channel = Channel::new(slot);
        channel.state = ChannelState::Up;
        sessions.remote.channels.insert("box".into(), channel);
        Arc::new(Mutex::new(sessions))
    }
}

/// A failed read that does not start like this ends the terminal in the window (http/remote_tab.rs).
fn keeps_the_terminal<T: std::fmt::Debug>(got: Result<T, String>) {
    let error = got.expect_err("a request without a working master must fail");
    assert!(error.starts_with("machine box: "), "{error}");
}

#[test]
fn keys_and_reads_on_the_core_s_own_master_never_read_the_user_settings_again() {
    let bench = Bench::new(10);
    remember(&bench.home, "box").unwrap();
    let registry = Arc::new(Mutex::new(Sessions::open(&bench.home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    channel::ensure(
        &mut registry.lock().unwrap(),
        &registry,
        &bench.home,
        "box",
        &stopping,
    );
    until("the channel is up", || {
        registry.lock().unwrap().remote.channels["box"].state == ChannelState::Up
    });
    assert_eq!(bench.counts(), (1, 1, 0), "the master reads them once");
    let id = store::new_id().unwrap();
    for _ in 0..3 {
        read_output(&registry, &bench.home, "box", &id, 0).unwrap();
        let sent = dispatch_owner(
            &registry,
            &bench.home,
            "",
            "box".into(),
            None,
            key_text(),
            &stopping,
        );
        assert!(matches!(sent, Ok(Reply::Ack)), "{sent:?}");
    }
    let counts = bench.counts();
    stopping.store(true, Ordering::SeqCst);
    until("the channel ended", || {
        registry.lock().unwrap().remote.refreshing.is_empty()
    });
    assert_eq!(counts, (1, 1, 6), "(settings read, connections, requests)");
}

#[test]
fn a_killed_master_s_socket_file_fails_the_request_and_opens_no_connection() {
    let mut bench = Bench::new(10);
    let id = store::new_id().unwrap();
    // A slot for each kind of request: the first one may clear the dead socket away.
    for slot in [0, 1] {
        let path = bench.master(slot);
        let registry = bench.up(slot);
        read_output(&registry, &bench.home, "box", &id, 0).unwrap();
        bench.kill_last_master();
        assert!(path.exists(), "a killed ssh leaves its socket file");
        let before = bench.counts();
        if slot == 0 {
            keeps_the_terminal(read_output(&registry, &bench.home, "box", &id, 0));
        } else {
            keeps_the_terminal(send(&bench.home, "box", key_text(), Some(&path)));
        }
        assert_eq!(
            bench.counts(),
            before,
            "slot {slot}: (settings read, connections, requests)"
        );
    }
}

const REFUSED: &str =
    "mux_client_request_session: session request failed: Session open refused by peer";

// The master is alive, but sshd refuses one more session on it (MaxSessions). The request goes once more, over a
// connection of its own with the user's settings. Here that one gets no session either.
#[test]
fn a_request_refused_on_the_master_and_alone_ends_with_the_second_error() {
    let mut bench = Bench::new(0);
    let path = bench.master(0);
    assert_eq!(bench.counts(), (1, 1, 0));
    let error = send(&bench.home, "box", key_text(), Some(&path)).unwrap_err();
    assert!(
        error.starts_with("machine box: SSH exit status: 255: "),
        "{error}"
    );
    assert!(
        error.contains("open failed") && !error.contains("mux_client"),
        "{error}"
    );
    assert_eq!(
        bench.counts(),
        (2, 2, 0),
        "(settings read, connections, requests)"
    );
}

#[test]
fn more_requests_than_the_master_has_sessions_all_arrive_once() {
    let mut bench = Bench::new(10);
    let path = bench.master(0);
    // Each request holds its session, so that they are all there at once.
    fs::write(bench.path("hook"), "sleep 1\n").unwrap();
    let ask = |text: String| {
        let id = store::new_id().unwrap();
        let request = serde_json::json!({"op":"send_text","id":id,"text":text});
        let request = serde_json::from_value(request).unwrap();
        send(&bench.home, "box", request, Some(&path))
    };
    std::thread::scope(|scope| {
        let ask = &ask;
        let commands: Vec<_> = (0..12)
            .map(|n| scope.spawn(move || ask(format!("<{n}>"))))
            .collect();
        std::thread::sleep(Duration::from_millis(300));
        let key = ask("<key>".into());
        assert!(matches!(key, Ok(Reply::Ack)), "the window's key: {key:?}");
        for command in commands {
            let got = command.join().unwrap();
            assert!(matches!(got, Ok(Reply::Ack)), "{got:?}");
        }
    });
    let relayed = bench.text(RELAYED);
    for text in (0..12).map(|n| format!("<{n}>")).chain(["<key>".into()]) {
        assert_eq!(relayed.matches(&text).count(), 1, "{text}");
    }
    let connections = bench.counts().1;
    assert!(
        (2..=6).contains(&connections),
        "the master takes 10 of 13: {connections}"
    );
}

// The other side can print what it likes: a request that got there is never sent again.
#[test]
fn the_words_of_a_refusal_from_the_other_side_send_nothing_twice() {
    let mut bench = Bench::new(10);
    let path = bench.master(0);
    let ran = bench.path("ran");
    for (n, (what, script)) in [
        ("its first error line", format!("echo '{REFUSED}' >&2")),
        (
            "with the line end of ssh",
            format!("printf '{REFUSED}\\r\\n' >&2"),
        ),
        (
            "after the request was read",
            format!("cat >/dev/null; echo '{REFUSED}' >&2"),
        ),
        (
            "after another line",
            format!("echo hello >&2; echo '{REFUSED}' >&2"),
        ),
        ("as the answer", format!("echo '{REFUSED}'")),
    ]
    .into_iter()
    .enumerate()
    {
        let hook = format!("echo ran >> '{}'\n{script}\nexit 255\n", ran.display());
        fs::write(bench.path("hook"), hook).unwrap();
        keeps_the_terminal(send(&bench.home, "box", key_text(), Some(&path)));
        let runs = fs::read_to_string(&ran).unwrap().lines().count();
        assert_eq!((runs, bench.counts().1), (n + 1, 1), "{what}");
    }
}

/// `transport::request` with a shell in place of ssh: how often it ran alone, and what came.
fn refused_by(script: &str, alone: &str, limit: u64) -> (usize, Result<Vec<u8>, String>) {
    let dir = tempfile::tempdir().unwrap();
    let file = request_file(&dir.path().join("r"), b"request").unwrap();
    let count = std::cell::Cell::new(0);
    let limit = Duration::from_millis(limit);
    let got = transport::request("box", file, limit, Some(dir.path()), |master| {
        let script = if master.is_some() {
            script
        } else {
            count.set(count.get() + 1);
            alone
        };
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        Ok(command)
    });
    (count.get(), got.map_err(SendError::into_string))
}

#[test]
fn only_a_session_that_never_opened_gives_a_second_send() {
    let said = format!("printf '{REFUSED}\\r\\nmore\\r\\n' >&2");
    let (alone, got) = refused_by(&format!("{said}; exit 255"), "cat", 5000);
    assert_eq!((alone, got), (1, Ok(b"request".to_vec())), "whole, once");
    for (what, script) in [
        ("another status", format!("{said}; exit 1")),
        ("success", format!("{said}; exit 0")),
        ("a signal", format!("{said}; kill -9 $$")),
        ("a byte of an answer", format!("{said}; printf x; exit 255")),
        (
            "the request was read",
            format!("cat >/dev/null; {said}; exit 255"),
        ),
        (
            "a line before it",
            format!("echo hello >&2; {said}; exit 255"),
        ),
        (
            "a space before it",
            format!("printf ' ' >&2; {said}; exit 255"),
        ),
        (
            "a longer line",
            format!("echo '{REFUSED} today' >&2; exit 255"),
        ),
        ("silence", "exit 255".into()),
    ] {
        assert_eq!(refused_by(&script, "cat", 5000).0, 0, "{what}");
    }
    let twice = format!("{said}; exit 255");
    let (alone, got) = refused_by(&twice, &twice, 5000);
    assert!(alone == 1 && got.is_err(), "only once: {alone} {got:?}");
}

#[test]
fn both_sends_together_keep_the_time_limit() {
    let started = Instant::now();
    let first = format!("sleep 1.5; echo '{REFUSED}' >&2; exit 255");
    let (alone, got) = refused_by(&first, "exec sleep 20", 2000);
    let took = started.elapsed();
    assert!(alone == 1 && got.is_err(), "{alone} {got:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

/// A request whose first try gets no session on the master, with a script in place of ssh. With `edit`, the address is
/// edited while the first try runs. Gives the reply and the arguments of each try.
fn tried_twice(
    home: &Path,
    edit: bool,
    user: Option<&str>,
    link: Option<&str>,
) -> (Response, Vec<String>) {
    let at = |name: &str| home.join(name).display().to_string();
    if edit {
        let edited = r#"{"machines":{"box":{"host":"new.invalid","user":"bob","port":2202}}}"#;
        fs::write(home.join("edited"), edited).unwrap();
    }
    let ack = serde_json::to_string(&Response::Ok(Reply::Ack)).unwrap();
    fs::write(home.join("ack"), ack).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ -e '{argv}' ]; then echo \"$*\" >> '{argv}'; exec cat '{ack}'; fi\n\
         echo \"$*\" > '{argv}'\nif [ -e '{edited}' ]; then cp '{edited}' '{settings}'; fi\necho '{REFUSED}' >&2\nexit 255\n",
        argv = at("argv"),
        ack = at("ack"),
        edited = at("edited"),
        settings = at("settings.json"),
    );
    fs::write(home.join("ssh"), script).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    fs::set_permissions(home.join("ssh"), mode).unwrap();
    // nextest gives each test a process of its own.
    unsafe { std::env::set_var("NUNCHIRO_SSH", home.join("ssh")) };
    let master = home.join("master");
    let got = send_start_with_user(home, "box", user, link, key_text(), Some(&master));
    let argv = fs::read_to_string(home.join("argv")).unwrap();
    (got, argv.lines().map(String::from).collect())
}

/// A home that saves an address for the machine.
fn saved_address() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let saved = r#"{"machines":{"box":{"host":"old.invalid","user":"ann","port":2201}}}"#;
    fs::write(home.path().join("settings.json"), saved).unwrap();
    home
}

#[test]
fn a_repeated_request_goes_to_the_address_of_its_first_try() {
    let home = saved_address();
    let (got, tries) = tried_twice(home.path(), true, None, None);
    assert!(matches!(got, Ok(Reply::Ack)), "{got:?}");
    assert_eq!(tries.len(), 2, "{tries:?}");
    for argv in &tries {
        let address = "-o HostName=old.invalid -o User=ann -o Port=2201 ";
        assert!(argv.contains(address), "{argv}");
        assert!(!argv.contains("new.invalid"), "{argv}");
    }
}

#[test]
fn a_repeated_request_shares_no_connection_and_else_is_as_one_without_a_master() {
    let home = saved_address();
    let user = Some("dev");
    // The vector of a request that connects by itself.
    let alone = channel::remote_argv_with_user(home.path(), "box", user, None, None).unwrap();
    let alone: Vec<_> = alone.iter().map(|a| a.to_str().unwrap()).collect();
    let alone = alone.join(" ");
    assert!(alone.starts_with("-o User=dev -o HostName=old.invalid "));
    assert!(!alone.contains("Control"), "{alone}");
    let (got, tries) = tried_twice(home.path(), false, user, None);
    assert!(matches!(got, Ok(Reply::Ack)), "{got:?}");
    // They come first: ssh keeps the first value of an option, and reads its settings after the arguments.
    let shares_nothing = "-o ControlMaster=no -o ControlPath=none";
    assert_eq!(tries[1..], [format!("{shares_nothing} {alone}")]);
}

#[test]
fn a_lead_s_request_is_not_repeated_after_the_address_was_edited() {
    let home = saved_address();
    let link = link_key(&Sessions::open(home.path()).unwrap(), "box");
    let (got, tries) = tried_twice(home.path(), true, None, Some(&link));
    let error = got.expect_err("another address");
    assert!(error.contains("another address"), "{error}");
    assert_eq!(tries.len(), 1, "{tries:?}");
}

// A request may start the other core, which keeps the locale it was started with. The master passes on only what its own
// settings name, so the settings here hold the line that macOS has in /etc/ssh/ssh_config.d.
#[test]
fn a_rider_brings_the_locale_of_this_core() {
    let mut bench = Bench::new(10);
    unsafe { std::env::set_var("LANG", "ko_KR.UTF-8") };
    let path = bench.master(0);
    send(&bench.home, "box", key_text(), Some(&path)).unwrap();
    assert_eq!(bench.text("langs"), "ko_KR.UTF-8\n");
}

// The socket is there when the core looks and gone when ssh does. The request may fail, or connect as one without a
// master does. What it must never do is connect without the user's settings.
#[test]
fn a_socket_that_goes_between_the_look_and_ssh_never_gives_a_connection_without_the_settings() {
    let mut bench = Bench::new(10);
    let path = bench.master(0);
    fs::write(bench.path("drop"), path.as_os_str().as_encoded_bytes()).unwrap();
    let (reads, connections, _) = bench.counts();
    let got = send(&bench.home, "box", key_text(), Some(&path));
    assert!(!path.exists(), "the socket went before ssh started");
    let after = bench.counts();
    if after.1 > connections {
        assert!(after.0 > reads, "connected without the user's settings");
    } else {
        keeps_the_terminal(got);
    }
}

#[test]
fn without_a_socket_the_user_settings_count_and_no_request_checks_the_host_less() {
    let mut bench = Bench::new(10);
    let shared = share::known_hosts(&bench.home, "box");
    fs::create_dir_all(shared.parent().unwrap()).unwrap();
    fs::copy(bench.path("known"), &shared).unwrap();
    let missing = control_path(&bench.home, 7).unwrap();
    for (n, master) in [None, Some(missing.as_path())].into_iter().enumerate() {
        let sent = send(&bench.home, "box", key_text(), master);
        assert!(matches!(sent, Ok(Reply::Ack)), "{sent:?}");
        assert_eq!(bench.counts(), (n + 1, n + 1, n + 1), "master {master:?}");
    }
    let alone = bench.text("argv");
    for line in alone.lines() {
        let named = format!("{}", shared.display());
        assert!(
            line.contains(&named),
            "the shared host key is left out: {line}"
        );
    }
    let path = bench.master(0);
    send(&bench.home, "box", key_text(), Some(&path)).unwrap();
    let argv = bench.text("argv");
    for line in argv.lines() {
        for strict in ["StrictHostKeyChecking=yes", "BatchMode=yes"] {
            assert!(line.contains(strict), "{strict} is missing: {line}");
        }
        for weak in [
            "StrictHostKeyChecking=no",
            "StrictHostKeyChecking=accept-new",
            "KnownHostsFile=/dev/null",
        ] {
            assert!(!line.contains(weak), "{weak}: {line}");
        }
    }
    // Another host key than the known one: nothing reaches that host.
    fs::copy(bench.path("known-other"), bench.path("known")).unwrap();
    let relayed = bench.counts().2;
    for master in [None, Some(missing.as_path())] {
        keeps_the_terminal(send(&bench.home, "box", key_text(), master));
    }
    assert_eq!(bench.counts().2, relayed);
}

// The saved address is checked where the ssh options are built. A request that needs no options still needs the check:
// the open master may reach the Mac of the old address.
#[test]
fn a_request_on_the_master_is_still_refused_after_the_address_was_edited() {
    let mut bench = Bench::new(10);
    let path = bench.master(0);
    let link = link_key(&Sessions::open(&bench.home).unwrap(), "box");
    let ask = || {
        let link = Some(link.as_str());
        send_start_with_user(&bench.home, "box", None, link, key_text(), Some(&path))
    };
    assert!(ask().is_ok(), "the address it was checked under");
    let before = bench.counts();
    let edited = r#"{"machines":{"box":{"host":"127.0.0.1"}}}"#;
    fs::write(bench.home.join("settings.json"), edited).unwrap();
    let error = ask().expect_err("another address");
    assert!(error.contains("another address"), "{error}");
    assert_eq!(bench.counts(), before, "nothing was sent");
}

// A stopped ssh still takes connections on its socket and never answers.
#[test]
fn a_frozen_master_ends_the_request_in_time_and_opens_no_connection() {
    let mut bench = Bench::new(10);
    let path = bench.master(0);
    let pid = bench.masters[0].id() as i32;
    assert_eq!(unsafe { libc::kill(pid, libc::SIGSTOP) }, 0);
    let before = bench.counts();
    let started = Instant::now();
    keeps_the_terminal(send(&bench.home, "box", key_text(), Some(&path)));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(12), "{took:?}");
    assert_eq!(
        bench.counts(),
        before,
        "(settings read, connections, requests)"
    );
}

// Something cleared the socket file away, and the master lives on.
#[test]
fn a_live_master_without_its_socket_file_leaves_the_request_to_connect_by_itself() {
    let mut bench = Bench::new(10);
    let path = bench.master(0);
    fs::remove_file(&path).unwrap();
    let sent = send(&bench.home, "box", key_text(), Some(&path));
    assert!(matches!(sent, Ok(Reply::Ack)), "{sent:?}");
    assert_eq!(
        bench.counts(),
        (2, 2, 1),
        "(settings read, connections, requests)"
    );
}

// ssh reads percent signs in a control path as tokens, the core's look at the file does not.
#[test]
fn a_home_with_a_percent_sign_still_gets_its_keys_through() {
    let mut bench = Bench::new(10);
    bench.home = bench.path("p%%q");
    fs::create_dir(&bench.home).unwrap();
    remember(&bench.home, "box").unwrap();
    let registry = Arc::new(Mutex::new(Sessions::open(&bench.home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    channel::ensure(
        &mut registry.lock().unwrap(),
        &registry,
        &bench.home,
        "box",
        &stopping,
    );
    until("the master came up or failed", || {
        registry.lock().unwrap().remote.channels["box"].state != ChannelState::Connecting
    });
    let state = registry.lock().unwrap().remote.channels["box"].state;
    let sent = dispatch_owner(
        &registry,
        &bench.home,
        "",
        "box".into(),
        None,
        key_text(),
        &stopping,
    );
    stopping.store(true, Ordering::SeqCst);
    until("the channel ended", || {
        registry.lock().unwrap().remote.refreshing.is_empty()
    });
    eprintln!("channel {state:?}, counts {:?}", bench.counts());
    assert!(matches!(sent, Ok(Reply::Ack)), "{sent:?}");
}
