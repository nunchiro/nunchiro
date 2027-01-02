use super::*;

type TestTransport = fn(&Request) -> Reply;

std::thread_local! {
    pub(super) static TRANSPORT: std::cell::Cell<Option<TestTransport>> = const { std::cell::Cell::new(None) };
    /// Run once by the next `send` on this thread, right after it wrote its request file.
    pub(crate) static AFTER_REQUEST: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

fn swap_for_fifo(path: &Path) {
    fs::remove_file(path).unwrap();
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
}

/// Ticket 437: `send` hands SSH the handle that wrote the request. Its file swapped for a FIFO before SSH starts is
/// never opened (a reopen by path would wait there for a writer), and SSH still reads the whole request.
#[test]
fn send_with_its_request_file_swapped_for_a_fifo_does_not_block() {
    let dir = std::env::temp_dir().join(format!("ns-request-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let ssh = dir.join("ssh");
    fs::write(
        &ssh,
        "#!/bin/sh\ncat > \"$(dirname \"$0\")/stdin\"\nprintf '{\"Err\":\"stub reply\"}'\n",
    )
    .unwrap();
    fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    // Only `send` here and channel/probe paths no unit test reaches spawn `NUNCHIRO_SSH`.
    unsafe { std::env::set_var("NUNCHIRO_SSH", &ssh) };
    let (tx, rx) = std::sync::mpsc::channel();
    let home = dir.clone();
    std::thread::spawn(move || {
        AFTER_REQUEST.set(Some(swap_for_fifo));
        let _ = tx.send(send(
            &home,
            "mini",
            Request::Session(SessionReq::List),
            None,
        ));
    });
    let reply = rx.recv_timeout(Duration::from_secs(10));
    let stdin = fs::read_to_string(dir.join("stdin"));
    let left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("remote-"))
        .collect();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(reply.expect("send blocked").unwrap_err(), "stub reply");
    let sent: serde_json::Value = serde_json::from_str(&stdin.unwrap()).unwrap();
    assert_eq!(sent["request"], serde_json::json!({"op":"list"}));
    assert!(left.is_empty(), "{left:?}");
}

/// Ticket 437: the request file swapped for a FIFO after it was written; SSH's stdin still reads the request at
/// once from the kept handle.
#[test]
fn request_file_swapped_for_a_fifo_does_not_block() {
    use std::io::Read;
    let dir = std::env::temp_dir().join(format!("ns-request-file-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("remote-x.tmp");
    let mut file = request_file(&path, b"{\"request\":1}").unwrap();
    swap_for_fifo(&path);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut read = String::new();
        let _ = tx.send(file.read_to_string(&mut read).map(|_| read));
    });
    let read = rx.recv_timeout(Duration::from_secs(2));
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(read.unwrap().unwrap(), "{\"request\":1}");
}

mod old_reader {
    use super::*;

    // Verbatim Config from 5d02b8dfa2bbee70d2570fa76e767fd1d42256b8, before ticket 41.
    #[derive(Clone, Default, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Config {
        pub projects: BTreeMap<PathBuf, PathBuf>,
    }
}

#[test]
fn machine_config_old_reader_compatibility() {
    let legacy = serde_json::json!({"projects":{"/local":"/remote"}});
    let old: old_reader::Config = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(old.projects[Path::new("/local")], Path::new("/remote"));
    let current: Config = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(current.projects, old.projects);
    for (field, value) in [
        ("host", serde_json::json!("macbook.local")),
        ("user", serde_json::json!("me")),
        ("port", serde_json::json!(22)),
    ] {
        let mut fixture = legacy.clone();
        fixture[field] = value;
        assert!(serde_json::from_value::<Config>(fixture.clone()).is_ok());
        let error = serde_json::from_value::<old_reader::Config>(fixture)
            .err()
            .expect("the pre-change reader must reject the new field");
        assert!(
            error
                .to_string()
                .contains(&format!("unknown field `{field}`")),
            "{error}"
        );
    }
    let settings = serde_json::json!({"machines":{"macbook":Config {
        projects: current.projects,
        host: Some("macbook.local".into()), user: Some("me".into()), port: Some(22),
        access: MachineAccess::default(),
    }}});
    let current: BTreeMap<String, Config> =
        serde_json::from_value(settings["machines"].clone()).unwrap();
    assert_eq!(current["macbook"].port, Some(22));
    assert!(
        serde_json::from_value::<BTreeMap<String, old_reader::Config>>(
            settings["machines"].clone()
        )
        .is_err()
    );
}

#[test]
fn ssh_limit_extends_only_starts_switches_and_restarts() {
    let start: Request = serde_json::from_value(serde_json::json!({
        "op": "start",
        "session": { "kind": "codex", "project": "/tmp/p" }
    }))
    .unwrap();
    let wrapped_owner = Request::Machine(MachineReq::Admit {
        cap: None,
        start: Box::new(Request::Machine(MachineReq::MachineStart {
            access: MachineAccess::ApprovalRequired,
            start: Box::new(start.clone()),
        })),
    });
    let wrapped_start_anyway = Request::Machine(MachineReq::Admit {
        cap: Some(2),
        start: Box::new(Request::Machine(MachineReq::MachineStart {
            access: MachineAccess::FullAccess,
            start: Box::new(Request::Session(SessionReq::StartAnyway {
                start: Box::new(start.clone()),
            })),
        })),
    });
    let test_caller = Caller {
        id: "c1".into(),
        project: PathBuf::from("/tmp/p"),
        permission_answers: false,
        after_reading: None,
        access: None,
    };
    let wrapped_agent = Request::Machine(MachineReq::Admit {
        cap: None,
        start: Box::new(Request::Machine(MachineReq::Forwarded {
            caller: test_caller.clone(),
            request: Box::new(start.clone()),
        })),
    });
    let switch = Request::Session(SessionReq::SwitchModel {
        id: "s1".into(),
        model: Some("sonnet".into()),
        effort: None,
        ultracode: None,
        fast: None,
    });
    assert_eq!(ssh_limit(&start), Duration::from_secs(115));
    assert_eq!(ssh_limit(&wrapped_owner), Duration::from_secs(115));
    assert_eq!(ssh_limit(&wrapped_start_anyway), Duration::from_secs(115));
    assert_eq!(ssh_limit(&wrapped_agent), Duration::from_secs(115));
    assert_eq!(ssh_limit(&switch), Duration::from_secs(115));
    let restart = Request::Machine(MachineReq::RemoteService { restart: true });
    let close = Request::Session(SessionReq::Close { id: "s1".into() });
    assert_eq!(ssh_limit(&restart), Duration::from_secs(55));
    assert_eq!(ssh_limit(&close), Duration::from_secs(25));
    // Close & SessionTidy match CLOSE_REPLY_WAIT - 5 s (25 s);
    // every other non-start, non-switch, non-restart request stays at 6 s.
    let quick = Duration::from_secs(6);
    for req in [
        Request::Session(SessionReq::List),
        Request::Session(SessionReq::Snapshot),
        Request::Machine(MachineReq::RemoteService { restart: false }),
        Request::Machine(MachineReq::MachineStatus {
            label: None,
            retry: false,
        }),
        Request::Session(SessionReq::Read {
            id: "s1".into(),
            after: 0,
        }),
        Request::Session(SessionReq::AgentGet { id: "s1".into() }),
        Request::TeamOpen {
            name: "w1".into(),
            level: None,
        },
        Request::Machine(MachineReq::Forwarded {
            caller: test_caller,
            request: Box::new(Request::Session(SessionReq::List)),
        }),
        Request::Machine(MachineReq::Admit {
            cap: None,
            start: Box::new(Request::Session(SessionReq::List)),
        }),
        Request::Machine(MachineReq::Remote {
            machine: "other".into(),
            user: None,
            request: Box::new(start.clone()),
        }),
        Request::Machine(MachineReq::MachineSettings {
            machine: String::new(),
            inner: Box::new(start),
        }),
    ] {
        assert_eq!(ssh_limit(&req), quick, "{req:?}");
    }
}

#[test]
fn a_linked_mac_cannot_ask_for_the_machines_or_the_stages_of_this_one() {
    for req in [
        MachineReq::PeerRoads,
        MachineReq::MachineStatus {
            label: None,
            retry: false,
        },
    ] {
        let req = Request::Machine(req);
        assert!(is_forbidden_remote_request(&req, true), "{req:?}");
    }
}

#[test]
fn health_is_allowed_on_every_link_level() {
    for access in [
        MachineAccess::ApprovalRequired,
        MachineAccess::AutoAcceptEdits,
        MachineAccess::Auto,
        MachineAccess::FullAccess,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let settings = serde_json::json!({"machines": {"other": {"access": access}}});
        fs::write(home.join("settings.json"), settings.to_string()).unwrap();
        let sessions = Sessions::open(home).unwrap();
        assert_eq!(sessions.machine_config("other").access, access);
        TRANSPORT.set(Some(|request| {
            assert!(matches!(request, Request::Machine(MachineReq::Health)));
            Reply::Ack
        }));
        let reply = dispatch(
            &Mutex::new(sessions),
            home,
            true,
            "",
            "other".into(),
            Request::Machine(MachineReq::Health),
            &AtomicBool::new(false),
        );
        assert!(matches!(reply, Ok(Reply::Ack)), "{access:?}: {reply:?}");
        assert!(TRANSPORT.take().is_none());
    }
}

/// The skills of the other Mac's roles: an older app, another answer and one that cannot be read are errors, so the
/// window never shows an empty list for them.
#[test]
fn the_role_skills_of_another_mac_are_its_answer_or_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("settings.json"), r#"{"machines":{"other":{}}}"#).unwrap();
    let sessions = Mutex::new(Sessions::open(home).unwrap());
    const READ: &str =
        r#"{"op":"machine_settings","machine":"","inner":{"op":"role_skills_seen"}}"#;
    TRANSPORT.set(Some(|request| {
        assert_eq!(serde_json::to_string(request).unwrap(), READ);
        Reply::Ack
    }));
    let (off, read) = (AtomicBool::new(false), MachineReq::RoleSkillsSeen.into());
    let wrong = settings::dispatch(&sessions, home, true, "other".into(), read, &off);
    assert!(wrong.unwrap_err().contains("cannot be read"));

    // A row without its state is no answer. Fields that a later version adds stay outside.
    let decode = |row: &str| {
        let roles = format!(r#"[{{"role":"Builder","head_bytes":1,"skills":[{row}]}}]"#);
        let answer = format!(r#"{{"Ok":{{"type":"role_skills_seen","roles":{roles}}}}}"#);
        crate::api::decode_response(&answer)
    };
    let row = r#"{"name":"a","always":true,"line":"","bytes":1,"sha256":"0f""#;
    assert!(decode(&format!("{row}}}")).is_err());
    let more = decode(&format!(r#"{row},"state":"ok"}}"#)).unwrap();
    assert!(!format!("{more:?}").contains("0f"));

    let later = READ.replace("skills_seen", "later");
    let unknown = serde_json::from_str::<Request>(&later).unwrap_err();
    let old = settings::map_dispatch_error("other", unknown.to_string());
    assert!(old.starts_with("unsupported_version: other runs an older"));

    // The closed list takes this read alone: no other request for a role, and no way on to a third Mac.
    let nested = serde_json::from_str::<Request>(READ).unwrap();
    let role = serde_json::from_str::<Request>(r#"{"op":"role","operation":"list"}"#).unwrap();
    assert!(settings::validate_inner(&nested).is_err() && settings::validate_inner(&role).is_err());
    let set = READ.replace("_seen\"", r#"","operation":"set","role":"Builder""#);
    assert!(serde_json::from_str::<Request>(&set).is_err());
}

/// SSH and the login shell of the other Mac write their own words. For the skills of the roles, words with a path or a
/// secret stay outside, also after a known code; the error of every other read stays as it is.
#[test]
fn the_role_skills_error_holds_no_path_and_no_secret() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("settings.json"), r#"{"machines":{"other":{}}}"#).unwrap();
    let ssh = home.join("fake-ssh");
    let script = r#"#!/bin/sh
says=$(cat "$(dirname "$0")/says")
case $says in '{'*) printf '%s' "$says" ;; *) printf '%s' "$says" >&2; exit 255 ;; esac
"#;
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    // Each test has its own process, so no other test sees this program.
    unsafe { std::env::set_var("NUNCHIRO_SSH", &ssh) };
    let sessions = Mutex::new(Sessions::open(home).unwrap());
    let off = AtomicBool::new(false);
    let ask = |says: &str, read| {
        fs::write(home.join("says"), says).unwrap();
        settings::dispatch(&sessions, home, true, "other".into(), read, &off).unwrap_err()
    };
    let shell = "zsh: no such file or directory: /Users/someone/.zprofile";
    let key = "no such identity: /Users/someone/.ssh/id: gone\nconnection refused";
    let address = format!("cannot reach https://deploy:{}@git.example.com", "hunter2");
    let answer = |why: &str| format!(r#"{{"Err":"{why}"}}"#);
    let unread = "the answer of other cannot be read";
    let old = "unsupported_version: other runs an older Nunchiro that does not support remote settings. Update Nunchiro there.";
    // A code stays, so the window still says why; the words after it are held to the same rule.
    for (says, want) in [
        (shell.into(), unread.into()),
        (address.clone(), unread.into()),
        (answer(shell), unread.into()),
        (key.into(), format!("offline: {unread}")),
        (
            answer(&format!("offline: {shell}")),
            format!("offline: {unread}"),
        ),
        (
            answer(&format!("read_only_link: {address}")),
            format!("read_only_link: {unread}"),
        ),
        (answer(&format!("unsupported_version: {shell}")), old.into()),
        (
            answer("offline: the link is down"),
            "offline: the link is down".to_string(),
        ),
    ] {
        let why = ask(&says, MachineReq::RoleSkillsSeen.into());
        assert_eq!(why, want, "{says}");
    }
    let down = ask("connection refused", MachineReq::RoleSkillsSeen.into());
    assert!(
        down.starts_with("offline: ") && down.contains("connection refused"),
        "{down}"
    );
    let code = "read_only_link: The link is Read only.";
    let refused = ask(&answer(code), MachineReq::RoleSkillsSeen.into());
    assert_eq!(refused, code);
    assert!(ask(shell, Request::ExtensionsList).contains(".zprofile"));
}
