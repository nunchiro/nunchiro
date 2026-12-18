//! OD28-01h. No test reads the real Keychain or calls Anthropic: `FAKE` points `security` and `curl` at scripts that
//! record their argv, environment and stdin.
use super::*;
use crate::usage::{Budget, ExtraLimit, Limit, local_offset, rows};
use std::{fs, os::unix::fs::PermissionsExt};

const SENTINEL: &str = "sk-ant-oat01-SENTINEL_d0c3f00d";
const FUTURE_MS: i64 = 4_102_444_800_000; // 2100-01-01
const RESET: &str = "2099-12-22T03:00:00.123456+00:00";
const RESET_AT: i64 = 4_101_591_600;

fn fixture() -> String {
    json!({
        "five_hour": {"utilization": 12.5, "resets_at": RESET},
        "seven_day": {"utilization": 40.0, "resets_at": RESET},
        "seven_day_opus": {"utilization": 0.0, "resets_at": null},
        "extra_usage": {"is_enabled": false},
        "limits": [
            {"kind": "weekly_scoped", "scope": {"model": {"display_name": "Fable"}}, "percent": 100, "resets_at": RESET},
            {"kind": "weekly_scoped", "scope": {"model": {"display_name": "Opus 5.5"}}, "percent": 7.5, "resets_at": RESET},
            {"kind": "session", "scope": {"model": {"display_name": "Haiku"}}, "percent": 3, "resets_at": RESET},
            {"kind": "weekly_scoped", "scope": {"model": {}}, "percent": 5, "resets_at": RESET},
            {"kind": "weekly_scoped", "scope": {"model": {"display_name": "Sonnet"}}, "resets_at": RESET},
            {"kind": "weekly_scoped", "scope": {"model": {"display_name": "Haiku"}}, "percent": 1},
        ],
    })
    .to_string()
}

#[test]
fn parse_keeps_five_hour_seven_day_and_weekly_scoped_models() {
    let v = parse(fixture().as_bytes()).unwrap();
    let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    keys.sort();
    // Unknown kinds, a model without a name, a percent or a reset, and the top-level `seven_day_opus` are left out.
    assert_eq!(
        keys,
        [
            "five_hour",
            "seven_day",
            "seven_day_fable",
            "seven_day_opus_5.5"
        ]
    );
    assert_eq!(
        v["five_hour"],
        json!({"used_percentage": 12.5, "resets_at": RESET})
    );
    assert_eq!(v["seven_day_fable"]["used_percentage"], json!(100.0));
}

#[test]
fn parse_refuses_what_has_nothing_to_keep() {
    assert_eq!(parse(b"not json"), None);
    assert_eq!(parse(b"{}"), None);
    assert_eq!(parse(b"[]"), None);
    // A number without a reset, a reset without a number, wrong types.
    assert_eq!(parse(br#"{"five_hour":{"utilization":5}}"#), None);
    assert_eq!(
        parse(br#"{"seven_day":{"resets_at":"2099-01-01T00:00:00Z"}}"#),
        None
    );
    assert_eq!(
        parse(br#"{"five_hour":{"utilization":"5","resets_at":true},"limits":{}}"#),
        None
    );
    let only_model = parse(
        br#"{"limits":[{"kind":"weekly_scoped","scope":{"model":{"display_name":"Fable"}},"percent":50,"resets_at":1}]}"#,
    )
    .unwrap();
    assert_eq!(only_model.as_object().unwrap().len(), 1);
}

#[test]
fn the_read_is_a_window_op_that_no_other_caller_can_express() {
    let op: Op =
        serde_json::from_value(json!({"op": "claude_usage_read", "account": "own"})).unwrap();
    assert!(matches!(op, Op::ClaudeUsageRead { account } if account == accounts::OWN));
    assert!(
        serde_json::from_value::<Op>(
            json!({"op": "claude_usage_read", "account": "own", "token": "x"})
        )
        .is_err()
    );
    // Not an `api::Request`: the owner socket, the CLI, a session and another machine have no such op.
    assert!(
        serde_json::from_value::<crate::api::Request>(
            json!({"op": "claude_usage_read", "account": "own"})
        )
        .is_err()
    );
}

#[test]
fn model_keys_read_back_as_the_display_name() {
    assert_eq!(model_key("Fable").as_deref(), Some("fable"));
    assert_eq!(model_key(" Opus 5.5 ").as_deref(), Some("opus_5.5"));
    assert_eq!(model_key("../\"x\"\n").as_deref(), Some("..x"));
    assert_eq!(model_key("—").as_deref(), None);
    assert_eq!(model_key(&"a".repeat(100)).map(|k| k.len()), Some(32));
}

#[test]
fn keychain_item_names_follow_claude_code() {
    let none = |_: &str| None;
    assert_eq!(service(None, none), "Claude Code-credentials");
    assert_eq!(
        service(
            Some(Path::new("/Users/someone/.nunchiro/accounts/claude/work")),
            none
        ),
        "Claude Code-credentials-43f4aed4"
    );
    // "Your own": the core's SECURESTORAGE folder first, then its CLAUDE_CONFIG_DIR.
    let config = |k: &str| (k == "CLAUDE_CONFIG_DIR").then(|| OsString::from("/opt/claude-cfg"));
    assert_eq!(service(None, config), "Claude Code-credentials-9751abf6");
    let both = |k: &str| match k {
        "CLAUDE_SECURESTORAGE_CONFIG_DIR" => Some(OsString::from("/opt/claude-cfg")),
        "CLAUDE_CONFIG_DIR" => Some(OsString::from("/elsewhere")),
        _ => None,
    };
    assert_eq!(service(None, both), "Claude Code-credentials-9751abf6");
}

#[test]
fn token_of_reads_text_or_hex_and_refuses_unsafe_or_expired() {
    let item = |tok: &str, exp: i64| {
        json!({"claudeAiOauth": {"accessToken": tok, "expiresAt": exp}}).to_string()
    };
    assert_eq!(
        token_of(item(SENTINEL, FUTURE_MS).as_bytes(), 100)
            .unwrap()
            .0,
        SENTINEL.as_bytes()
    );
    let hex: String = item(SENTINEL, FUTURE_MS)
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        token_of(hex.as_bytes(), 100).unwrap().0,
        SENTINEL.as_bytes()
    );
    assert_eq!(
        token_of(item(SENTINEL, 99_000).as_bytes(), 100)
            .err()
            .as_deref(),
        Some(EXPIRED)
    );
    // A token that would add a header line of its own.
    let inject = item("abc\nX-Evil: 1", FUTURE_MS);
    assert_eq!(
        token_of(inject.as_bytes(), 100).err().as_deref(),
        Some(UNREADABLE)
    );
    assert_eq!(token_of(b"{}", 100).err().as_deref(), Some(NOT_SIGNED_IN));
    assert_eq!(token_of(b"garbage", 100).err().as_deref(), Some(UNREADABLE));
}

/// A core home, a tools folder with the fake `security` and `curl`, and what they recorded.
struct Rig {
    home: PathBuf,
    tools: PathBuf,
    _one: std::sync::MutexGuard<'static, ()>,
}
/// `owner_read` refuses a second refresh while one runs (`ONE`): the rigs take turns.
static TURN: Mutex<()> = Mutex::new(());
impl Rig {
    fn new(on: bool) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("cq-{}", crate::store::new_id().unwrap()));
        let (home, tools) = (root.join("home"), root.join("tools"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&tools).unwrap();
        let home = home.canonicalize().unwrap();
        fs::write(
            home.join("settings.json"),
            json!({"features": {KEY: on}}).to_string(),
        )
        .unwrap();
        let _one = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let rig = Rig { home, tools, _one };
        rig.security(
            0,
            &json!({"claudeAiOauth": {"accessToken": SENTINEL, "expiresAt": FUTURE_MS}})
                .to_string(),
        );
        rig.curl(200, 0, &fixture());
        FAKE.with(|f| *f.borrow_mut() = Some((rig.tools.join("security"), rig.tools.join("curl"))));
        rig
    }
    fn script(&self, name: &str, body: &str) {
        let p = self.tools.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fn security(&self, exit: i32, item: &str) {
        let t = self.tools.display();
        fs::write(self.tools.join("item"), item).unwrap();
        self.script(
            "security",
            &format!(
                "printf '%s\\n' \"$@\" > '{t}/security.args'\n/usr/bin/env > '{t}/security.env'\n/bin/cat '{t}/item'\nexit {exit}\n"
            ),
        );
    }
    fn curl(&self, status: u16, exit: i32, body: &str) {
        let t = self.tools.display();
        fs::write(self.tools.join("body"), body).unwrap();
        self.script(
            "curl",
            &format!(
                "printf '%s\\n' \"$@\" > '{t}/curl.args'\n/usr/bin/env > '{t}/curl.env'\n/bin/cat > '{t}/curl.stdin'\n/bin/cat '{t}/body'\nprintf '\\nstatus={status}\\n' >&2\nexit {exit}\n"
            ),
        );
    }
    fn rec(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.tools.join(name)).ok()
    }
    fn ran(&self, tool: &str) -> bool {
        self.rec(&format!("{tool}.args")).is_some()
    }
    fn extras(&self) -> Vec<ExtraLimit> {
        let rows = rows(
            &self.home,
            &|_| None,
            1_000,
            &local_offset,
            &mut Budget::request(),
        )
        .unwrap();
        rows.into_iter()
            .find(|r| r.id == accounts::OWN && r.agent == Agent::Claude)
            .unwrap()
            .extra_limits
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        FAKE.with(|f| *f.borrow_mut() = None);
        let _ = fs::remove_dir_all(self.home.parent().unwrap());
    }
}
/// Every file under `dir`, read as bytes.
fn all_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(all_files(&p));
        } else {
            out.push((p.clone(), fs::read(&p).unwrap()));
        }
    }
    out
}
fn has(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn a_refresh_passes_the_token_on_stdin_only_and_keeps_only_numbers() {
    let rig = Rig::new(true);
    let reply = owner_read(&rig.home, accounts::OWN).unwrap();

    // curl: the fixed vector and URL, a cleared environment, the token on stdin and nowhere else.
    let args = rig.rec("curl.args").unwrap();
    assert!(!args.contains(SENTINEL), "token in curl's argv: {args}");
    assert!(
        args.lines()
            .any(|l| l == "https://api.anthropic.com/api/oauth/usage"),
        "{args}"
    );
    for flag in [
        "-q",
        "@-",
        "--max-redirs",
        "--max-time",
        "--max-filesize",
        "=https",
    ] {
        assert!(args.lines().any(|l| l == flag), "{flag} missing: {args}");
    }
    let env = rig.rec("curl.env").unwrap();
    assert!(!env.contains(SENTINEL), "token in curl's env: {env}");
    assert!(
        !env.lines()
            .any(|l| l.starts_with("HOME=") || l.starts_with("USER=")),
        "env not cleared: {env}"
    );
    assert_eq!(
        rig.rec("curl.stdin").unwrap(),
        format!("Authorization: Bearer {SENTINEL}\nanthropic-beta: oauth-2025-04-20\n")
    );
    // security: asked by name, with -w, nothing secret in its argv or env.
    let sargs = rig.rec("security.args").unwrap();
    assert_eq!(sargs.lines().next(), Some("find-generic-password"));
    assert!(sargs.contains("Claude Code-credentials") && !sargs.contains(SENTINEL));
    assert!(!rig.rec("security.env").unwrap().contains(SENTINEL));

    // Nothing the core keeps or answers holds the token or the raw answer.
    let reply = serde_json::to_string(&reply).unwrap();
    assert!(!reply.contains(SENTINEL), "{reply}");
    for (path, bytes) in all_files(&rig.home) {
        assert!(!has(&bytes, SENTINEL), "token stored in {}", path.display());
        assert!(
            !has(&bytes, "extra_usage") && !has(&bytes, "utilization"),
            "raw answer stored in {}",
            path.display()
        );
    }
    let rows = rows(
        &rig.home,
        &|_| None,
        1_000,
        &local_offset,
        &mut Budget::request(),
    )
    .unwrap();
    let wire = serde_json::to_string(&rows).unwrap();
    assert!(!wire.contains(SENTINEL));

    // The numbers: 5 h, week and the per-model weekly lines the web names "Fable" and "Opus 5.5".
    let own = rows
        .iter()
        .find(|r| r.agent == Agent::Claude && r.id == accounts::OWN)
        .unwrap();
    assert_eq!(
        own.session,
        Some(Limit {
            left_pct: 88,
            resets_at: RESET_AT
        })
    );
    assert_eq!(
        own.weekly,
        Some(Limit {
            left_pct: 60,
            resets_at: RESET_AT
        })
    );
    let keys: Vec<_> = own
        .extra_limits
        .iter()
        .map(|e| (e.key.as_str(), e.limit.left_pct, e.window_mins))
        .collect();
    assert_eq!(
        keys,
        [
            ("seven_day_fable", 0, Some(10080)),
            ("seven_day_opus_5.5", 93, Some(10080))
        ]
    );
}

#[test]
fn nothing_is_fetched_while_the_setting_is_off() {
    let rig = Rig::new(false);
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(OFF)
    );
    assert!(!rig.ran("security") && !rig.ran("curl"));
    // No settings file at all is off too.
    fs::remove_file(rig.home.join("settings.json")).unwrap();
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(OFF)
    );
    assert!(!rig.ran("security") && !rig.ran("curl"));
}

#[test]
fn nothing_is_fetched_without_a_manual_refresh() {
    // On, but only the usage reads the status bar's timer makes: no Keychain read, no request.
    let rig = Rig::new(true);
    let _ = rig.extras();
    let _ = crate::usage::claude_limits(&rig.home);
    assert!(!rig.ran("security") && !rig.ran("curl"));
}

#[test]
fn failures_keep_nothing_and_say_why() {
    let rig = Rig::new(true);
    // No stored sign-in: security's errSecItemNotFound; curl never runs.
    rig.security(44, "");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(NOT_SIGNED_IN)
    );
    assert!(!rig.ran("curl"));
    // The Keychain refused (the owner denied a prompt).
    rig.security(51, "");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(DENIED)
    );
    // An expired token is not sent.
    rig.security(
        0,
        &json!({"claudeAiOauth": {"accessToken": SENTINEL, "expiresAt": 1000}}).to_string(),
    );
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(EXPIRED)
    );
    assert!(!rig.ran("curl"));

    rig.security(
        0,
        &json!({"claudeAiOauth": {"accessToken": SENTINEL, "expiresAt": FUTURE_MS}}).to_string(),
    );
    rig.curl(401, 22, "{\"error\":\"nope\"}");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(REFUSED)
    );
    rig.curl(500, 22, "");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some("Anthropic answered HTTP 500")
    );
    rig.curl(0, 28, "");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some("Anthropic did not answer in time")
    );
    rig.curl(200, 0, "<html>not json</html>");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(BAD_ANSWER)
    );
    rig.curl(200, 0, "{\"limits\":[{\"kind\":\"other\"}]}");
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(BAD_ANSWER)
    );
    assert!(
        !rig.home.join("claude-limits.json").exists(),
        "a failed refresh kept numbers"
    );
    assert!(rig.extras().is_empty());
    // An unknown account is refused before the Keychain.
    fs::remove_file(rig.tools.join("security.args")).unwrap();
    assert!(owner_read(&rig.home, "nope").is_err());
    assert!(!rig.ran("security"));
}

/// Fix1 (Astra R1 #2): the item's account is the login name of the process uid, never `USER`.
#[test]
fn the_keychain_account_is_the_uid_login_name_never_user() {
    let rig = Rig::new(true);
    let me = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .unwrap();
    let me = String::from_utf8(me.stdout).unwrap().trim().to_string();
    assert!(!me.is_empty());
    for user in [None, Some(""), Some("someone-else")] {
        let core = |k: &str| match k {
            "USER" => user.map(OsString::from),
            _ => None,
        };
        let _ = read_token("Claude Code-credentials", core);
        let sargs = rig.rec("security.args").unwrap();
        let lines: Vec<&str> = sargs.lines().collect();
        assert_eq!(
            lines,
            [
                "find-generic-password",
                "-a",
                me.as_str(),
                "-s",
                "Claude Code-credentials",
                "-w"
            ],
            "USER={user:?}"
        );
    }
}

#[test]
fn no_login_name_means_no_keychain_read_and_no_request() {
    let rig = Rig::new(true);
    LOGIN_FAILS.with(|c| c.set(true));
    let got = owner_read(&rig.home, accounts::OWN);
    LOGIN_FAILS.with(|c| c.set(false));
    assert_eq!(got.err().as_deref(), Some(NO_LOGIN));
    assert!(!rig.ran("security") && !rig.ran("curl"));
}

/// Fix1 (Astra R1 #3): `expiresAt` is a JSON integer of milliseconds in the future, or nothing is sent.
#[test]
fn expires_at_must_be_a_future_integer() {
    let with = |exp: Value| {
        let mut o = json!({"claudeAiOauth": {"accessToken": SENTINEL}});
        if !exp.is_null() {
            o["claudeAiOauth"]["expiresAt"] = exp;
        }
        o.to_string()
    };
    for exp in [
        json!(FUTURE_MS.to_string()),
        json!("1000"),
        json!(FUTURE_MS as f64),
        json!(1000.0),
        Value::Null,
        json!(-1),
        json!(1000),
        json!(true),
    ] {
        let err = token_of(with(exp.clone()).as_bytes(), 100).err();
        let err = err.unwrap_or_else(|| panic!("expiresAt {exp} was accepted"));
        assert!(!err.contains(SENTINEL));
        assert!(err == EXPIRED || err == UNREADABLE, "{exp}: {err}");
    }
    let rig = Rig::new(true);
    for exp in [
        json!("4102444800000"),
        json!(4_102_444_800_000.0),
        Value::Null,
    ] {
        rig.security(0, &with(exp.clone()));
        assert!(owner_read(&rig.home, accounts::OWN).is_err(), "{exp}");
        assert!(!rig.ran("curl"), "sent with expiresAt {exp}");
    }
}

/// Fix1 (Astra R1 #4): a window whose reset does not parse is dropped; none left is an error and nothing is kept.
#[test]
fn bad_reset_dates_are_dropped_and_none_left_is_an_error() {
    let v = parse(
        br#"{"five_hour":{"utilization":5,"resets_at":"soon"},"seven_day":{"utilization":10,"resets_at":"2099-12-22T03:00:00Z"},
        "limits":[{"kind":"weekly_scoped","scope":{"model":{"display_name":"Fable"}},"percent":50,"resets_at":"not a date"}]}"#,
    )
    .unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["seven_day"]);

    let rig = Rig::new(true);
    rig.curl(
        200,
        0,
        r#"{"five_hour":{"utilization":5,"resets_at":"soon"},"seven_day":{"utilization":10,"resets_at":"2099-13-45T99:00:00Z"},
        "limits":[{"kind":"weekly_scoped","scope":{"model":{"display_name":"Fable"}},"percent":50,"resets_at":"x"}]}"#,
    );
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(BAD_ANSWER)
    );
    assert!(!rig.home.join("claude-limits.json").exists());
}

#[test]
fn a_store_failure_is_an_error_not_an_ack() {
    let rig = Rig::new(true);
    // A folder where the record goes: the write cannot replace it.
    fs::create_dir(rig.home.join("claude-limits.json")).unwrap();
    assert_eq!(
        owner_read(&rig.home, accounts::OWN).err().as_deref(),
        Some(NOT_KEPT)
    );
}

/// Fix1 (Astra NIT): at most `MODELS_MAX` model lines, with or without the 5 h and week windows.
#[test]
fn model_lines_are_capped_without_base_windows() {
    let limits: Vec<Value> = (0..8)
        .map(|i| json!({"kind": "weekly_scoped", "scope": {"model": {"display_name": format!("M{i}")}}, "percent": i, "resets_at": RESET}))
        .collect();
    let only = parse(json!({ "limits": limits }).to_string().as_bytes()).unwrap();
    assert_eq!(only.as_object().unwrap().len(), MODELS_MAX);
    let with_base = parse(
        json!({"five_hour": {"utilization": 1, "resets_at": RESET}, "limits": limits})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(with_base.as_object().unwrap().len(), 1 + MODELS_MAX);
}

/// Fix2 (Astra R2 #2): the item is read in place: no copy of the token is made while it is parsed, so none is freed
/// unzeroed, also on a duplicate field, a cut-off item, trailing bytes or an escaped token (which is refused). The
/// probe looks in every block this thread frees (the test binary's allocator, test_alloc.rs).
#[test]
fn reading_the_item_frees_no_copy_of_the_token() {
    use crate::test_alloc::freed_holding;
    let ok = json!({"claudeAiOauth": {"accessToken": SENTINEL, "refreshToken": "rt", "expiresAt": FUTURE_MS}, "other": [1]})
        .to_string();
    let hex: String = ok.bytes().map(|b| format!("{b:02x}")).collect();
    let refused = [
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"{SENTINEL}","accessToken":"other-token","expiresAt":{FUTURE_MS}}}}}"#
        ),
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"{SENTINEL}","expiresAt":{FUTURE_MS}}},"claudeAiOauth":{{}}}}"#
        ),
        format!(r#"{{"claudeAiOauth":{{"accessToken":"{SENTINEL}","expiresAt":"#),
        format!(r#"{{"claudeAiOauth":{{"accessToken":"{SENTINEL}","expiresAt":{FUTURE_MS}}}}} x"#),
        // The last letter escaped: a parser that unescapes it writes the whole token into a buffer of its own.
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"{}\u{:04x}","expiresAt":{FUTURE_MS}}}}}"#,
            &SENTINEL[..SENTINEL.len() - 1],
            SENTINEL.as_bytes()[SENTINEL.len() - 1]
        ),
    ];
    for item in &refused {
        let mut err = None;
        let leaked = freed_holding(SENTINEL.as_bytes(), || {
            err = token_of(item.as_bytes(), 100).err();
        });
        assert!(!leaked, "a copy of the token was freed unzeroed: {item}");
        assert_eq!(err.as_deref(), Some(UNREADABLE), "{item}");
    }
    for item in [&ok, &hex] {
        let leaked = freed_holding(SENTINEL.as_bytes(), || {
            assert_eq!(
                token_of(item.as_bytes(), 100).unwrap().0,
                SENTINEL.as_bytes()
            );
        });
        assert!(!leaked, "a copy of the token was freed unzeroed: {item}");
    }
    // Errors carry no token text.
    for item in [
        json!({"claudeAiOauth": {"accessToken": SENTINEL, "expiresAt": 1}}),
        json!({"claudeAiOauth": {"accessToken": format!("{SENTINEL}\n"), "expiresAt": FUTURE_MS}}),
    ] {
        let err = token_of(item.to_string().as_bytes(), 100).err().unwrap();
        assert!(!err.contains(SENTINEL));
    }
}

/// Fix2 (Astra R2 #3): an entry larger than the first buffer is read again with one twice as large, up to 1 MiB; still
/// too small there, or any other error, is no name (no Keychain read).
#[test]
fn the_login_lookup_grows_its_buffer_on_erange_up_to_a_cap() {
    let real = growing_buffer(4096, &mut uid_name).expect("this uid has a login name");
    assert_eq!(growing_buffer(1, &mut uid_name).as_ref(), Some(&real));

    let mut sizes = vec![];
    let got = growing_buffer(16, &mut |b| {
        sizes.push(b.len());
        if b.len() < 4096 {
            Err(libc::ERANGE)
        } else {
            Ok(Some("someone".into()))
        }
    });
    assert_eq!(got, Some("someone".into()));
    assert_eq!(sizes, [16, 32, 64, 128, 256, 512, 1024, 2048, 4096]);

    sizes.clear();
    let got = growing_buffer(4096, &mut |b| {
        sizes.push(b.len());
        Err(libc::ERANGE)
    });
    assert_eq!(got, None);
    assert_eq!(sizes.first(), Some(&4096));
    assert_eq!(sizes.last(), Some(&PW_BUF_MAX));
    assert_eq!(sizes.len(), 9);

    sizes.clear();
    let got = growing_buffer(4096, &mut |b| {
        sizes.push(b.len());
        Err(libc::EIO)
    });
    assert_eq!((got, sizes.len()), (None, 1));
    // A first size over the cap starts at the cap.
    sizes.clear();
    let _ = growing_buffer(PW_BUF_MAX * 4, &mut |b| {
        sizes.push(b.len());
        Err(libc::ERANGE)
    });
    assert_eq!(sizes, [PW_BUF_MAX]);
}

/// Fix3 (final review #1): only a JSON object is an item, and only a JSON object is its `claudeAiOauth`: an array (no
/// field names) is unreadable, never read by position and never "not signed in".
#[test]
fn an_item_or_its_oauth_that_is_not_an_object_is_unreadable() {
    let wrong = [
        format!(r#"[["{SENTINEL}", {FUTURE_MS}]]"#),
        format!(r#"[{{"accessToken": "{SENTINEL}", "expiresAt": {FUTURE_MS}}}]"#),
        format!(r#"{{"claudeAiOauth": ["{SENTINEL}", {FUTURE_MS}]}}"#),
        "[]".into(),
        r#"{"claudeAiOauth": []}"#.into(),
    ]
    .iter()
    .filter_map(|item| {
        let got = token_of(item.as_bytes(), 100).map(|t| t.0.len());
        (got.as_ref().err().map(String::as_str) != Some(UNREADABLE))
            .then(|| format!("{item} -> {got:?}"))
    })
    .collect::<Vec<_>>();
    assert!(wrong.is_empty(), "{wrong:#?}");
    // A well-formed item without Claude's sign-in is still "not signed in".
    assert_eq!(
        token_of(br#"{"other": 1}"#, 100).err().as_deref(),
        Some(NOT_SIGNED_IN)
    );
}

/// Fix3 (final review #2): `expiresAt` is read in place too, so a string there is not copied and freed unzeroed.
#[test]
fn a_string_expires_at_frees_no_copy() {
    use crate::test_alloc::freed_holding;
    let item = format!(r#"{{"claudeAiOauth":{{"accessToken":"abc","expiresAt":"{SENTINEL}"}}}}"#);
    let mut err = None;
    let leaked = freed_holding(SENTINEL.as_bytes(), || {
        err = token_of(item.as_bytes(), 100).err();
    });
    assert!(!leaked, "a copy of expiresAt was freed unzeroed");
    assert_eq!(err.as_deref(), Some(EXPIRED));
}
