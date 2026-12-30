//! The portrait of a bot through a real `serve`: each bot without one gets a bundled one, once; a portrait that the user
//! chose or removed stays so; the row of a bot's seat names its portrait for the window of a linked Mac.
#[path = "fixtures/home.rs"]
mod home;
use nunchiro_core::{
    api::*,
    schedule::{Run, Schedules},
    server::call,
    team::{
        Team, Teammate,
        face::{FaceSource, clear, set_drawn, set_image, sha256_hex, strip_png_metadata},
        face_presets::{BUNDLED_PORTRAITS, bundled_png, install_bundled_portrait},
    },
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

fn wait(what: &str, done: impl FnMut() -> bool) {
    home::wait_for(what, Duration::from_secs(15), done)
}
fn mate(name: &str, lead: bool) -> Teammate {
    Teammate {
        id: String::new(),
        name: name.into(),
        job: "Helps.".into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: None,
        lead,
        level: None,
        level_max: None,
        next_level: None,
        agent: None,
    }
}
fn add(home: &Path, name: &str, lead: bool) -> String {
    let all = Team::open(home).save(None, mate(name, lead)).unwrap();
    all.into_iter().find(|t| t.name == name).unwrap().id
}
fn preset(slug: &str) -> (Vec<u8>, String) {
    let png = strip_png_metadata(bundled_png(slug).unwrap()).unwrap();
    let sha = sha256_hex(&png);
    (png, sha)
}
/// The hash that `face.json` names, when the picture beside it is that picture.
fn portrait(home: &Path, id: &str) -> Option<String> {
    let dir = home.join("team").join(id);
    let row: Value = serde_json::from_slice(&fs::read(dir.join("face.json")).ok()?).ok()?;
    let sha = row["sha256"].as_str()?.to_string();
    (sha256_hex(&fs::read(dir.join("face.png")).ok()?) == sha).then_some(sha)
}
fn socket(home: &Path, request: Value) -> Value {
    let token = fs::read_to_string(home.join("core.token")).unwrap();
    let mut sock = std::os::unix::net::UnixStream::connect(home.join("core.sock")).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    writeln!(sock, "{}", json!({"token":token.trim(),"request":request})).unwrap();
    let mut answer = String::new();
    BufReader::new(sock).read_line(&mut answer).unwrap();
    serde_json::from_str(&answer).unwrap()
}
/// One request from the window, as the app sends it over its socket.
fn window(home: &Path, request: Value) -> Value {
    use tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};
    let info: Value = serde_json::to_value(call(home, Request::WindowAuth).unwrap()).unwrap();
    let port = info["port"].as_u64().unwrap() as u16;
    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", HeaderValue::from_static("tauri://localhost"));
    let protocols = format!(
        "nunchiro.v1, nunchiro.token.{}",
        info["token"].as_str().unwrap()
    );
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&protocols).unwrap(),
    );
    let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let (mut ws, _) = tungstenite::client(req, stream).unwrap();
    let frame = json!({"id": 7, "request": request}).to_string();
    ws.send(Message::Text(frame.into())).unwrap();
    loop {
        if let Message::Text(t) = ws.read().unwrap() {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["id"] == 7 {
                return v["response"].clone();
            }
        }
    }
}

#[test]
fn an_existing_bot_without_a_portrait_gets_one_and_a_chosen_one_stays() {
    let home = home::short("facegive");
    let chief = add(&home, "Dalsu", true);
    let plain = add(&home, "Ori", false);
    let named = add(&home, "Deep Researcher", false);
    let template = add(&home, "Bug Investigator", false);
    let other = add(&home, "Bom", false);
    let (png, first) = preset(
        BUNDLED_PORTRAITS
            .iter()
            .find(|p| p.slug != "kuvis")
            .unwrap()
            .slug,
    );
    let chosen = add(&home, "Mina", false);
    set_image(&home, &chosen, &png, &first, FaceSource::Upload, 5).unwrap();
    let drawn = add(&home, "Nuri", false);
    set_drawn(&home, &drawn, "teal", "glasses").unwrap();
    let broken = add(&home, "Sol", false);
    fs::write(home.join("team").join(&broken).join("face.json"), "{").unwrap();
    let file = |id: &str| fs::read(home.join("team").join(id).join("face.json")).unwrap();
    let kept = [&chosen, &drawn, &broken].map(|id| (id.clone(), file(id)));
    let roster = fs::read(home.join("team/bots.json")).unwrap();

    let _core = home::spawn_serve(&home, &[]);
    for id in [&chief, &plain, &named, &template, &other] {
        wait("a bot without a portrait got none", || {
            portrait(&home, id).is_some()
        });
    }
    let has = |id: &str| portrait(&home, id).unwrap();
    assert_eq!(has(&chief), preset("kuvis").1, "the main bot");
    assert_eq!(has(&named), preset("deep-researcher").1, "by its name");
    assert_eq!(
        has(&template),
        preset("bug-investigation").1,
        "by the name of its template"
    );
    let all: BTreeSet<String> = [&chief, &plain, &named, &template, &other, &chosen]
        .map(|id| has(id))
        .into();
    assert_eq!(all.len(), 6, "two bots have one portrait");
    for (id, before) in kept {
        assert_eq!(file(&id), before, "a file of the user was replaced");
    }
    assert_eq!(fs::read(home.join("team/bots.json")).unwrap(), roster);
}

#[test]
fn a_removed_portrait_stays_removed_after_a_restart() {
    let home = home::short("faceonce");
    let first = add(&home, "Ori", false);
    let (png, sha) = preset("triage");
    set_image(&home, &first, &png, &sha, FaceSource::Upload, 5).unwrap();
    clear(&home, &first).unwrap();
    assert!(!home.join("team").join(&first).join("face.png").exists());
    let second = add(&home, "Bom", false);
    let _core = home::spawn_serve(&home, &[]);
    // The second bot shows that the start did its work.
    wait("a bot without a portrait got none", || {
        portrait(&home, &second).is_some()
    });
    assert_eq!(portrait(&home, &first), None, "it came back");
}

#[test]
fn a_failed_write_leaves_the_bot_and_tries_the_others() {
    let home = home::short("facefail");
    let first = add(&home, "Ori", false);
    let second = add(&home, "Bom", false);
    // A folder in the place of the picture: the write of this bot's portrait fails.
    let blocked = home.join("team").join(&first).join("face.png");
    fs::create_dir_all(blocked.join("x")).unwrap();
    let roster = fs::read(home.join("team/bots.json")).unwrap();
    let _core = home::spawn_serve(&home, &[]);
    wait("the other bot got no portrait", || {
        portrait(&home, &second).is_some()
    });
    assert!(!home.join("team").join(&first).join("face.json").exists());
    assert!(blocked.join("x").is_dir());
    assert_eq!(fs::read(home.join("team/bots.json")).unwrap(), roster);
}

#[test]
fn a_new_bot_made_without_a_portrait_gets_one() {
    let home = home::short("facenew");
    let _core = home::spawn_serve(&home, &[]);
    for (name, op) in [("Ori", "team_save"), ("Bom", "bot_new")] {
        let mut ask = json!({"op": op, "name": name, "job": "Helps.", "kind": "claude"});
        if op == "team_save" {
            ask["lead"] = json!(false);
        }
        let said = window(&home, ask);
        assert!(said.get("Ok").is_some(), "{said}");
        let bots = Team::open(&home).bots().unwrap();
        let id = &bots.iter().find(|b| b.name == name).unwrap().id;
        assert!(
            portrait(&home, id).is_some(),
            "{op} made a bot without a portrait"
        );
        assert_eq!(said["Ok"]["faces"][id]["kind"], "image", "{said}");
    }
}

#[test]
fn the_row_of_a_seat_names_its_portrait_and_the_socket_reads_it() {
    let home = home::short("facerow");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\nexec cat\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    let bom = add(&home, "Bom", false);
    let (png, sha) = preset("triage");
    set_image(&home, &bom, &png, &sha, FaceSource::Upload, 5).unwrap();
    let place = Team::open(&home).home();
    let mut s = Schedules::load(&home);
    s.add(
        Run {
            kind: AgentKind::Claude,
            project: place.clone(),
            label: "x".into(),
            model: None,
            effort: None,
            task: Some("start".into()),
            teammate: Some(bom.clone()),
            level: None,
        },
        "21:00".into(),
        false,
        None,
        &BTreeSet::from([place.to_string_lossy().into_owned()]),
        0,
        &|_| 0,
    )
    .unwrap();
    drop(s);
    let config = home.join("claude-home");
    let _core = home::spawn_serve(
        &home,
        &[
            ("PATH", path.as_str()),
            ("CLAUDE_CONFIG_DIR", &config.to_string_lossy()),
        ],
    );
    // The linked Mac reads the rows with `list`.
    let row = || {
        let said = socket(&home, json!({"op":"list"}));
        let rows = said["Ok"]["sessions"].as_array().cloned();
        rows.unwrap_or_default()
            .into_iter()
            .find(|r| r["teammate"] == json!(bom))
    };
    wait("the seat did not open", || row().is_some());
    assert_eq!(row().unwrap()["bot_face"], json!(sha), "the row's portrait");

    let said = socket(
        &home,
        json!({"op":"bot_face_get","id":bom,"sha16":&sha[..16]}),
    );
    let data = said["Ok"]["png_b64"].as_str().unwrap_or_default();
    assert!(!data.is_empty(), "the picture was not read: {said}");
    let said = socket(
        &home,
        json!({"op":"bot_face_get","stage":"a-staged-offer","sha16":&sha[..16]}),
    );
    assert!(said.get("Err").is_some(), "a staged offer is read: {said}");

    clear(&home, &bom).unwrap();
    assert!(row().unwrap()["bot_face"].is_null(), "a removed portrait");
}

#[test]
fn a_portrait_that_came_first_is_not_replaced_by_a_bundled_one() {
    let home = home::short("facefirst");
    let bot = add(&home, "Ori", false);
    fs::remove_file(home.join("team").join(&bot).join("face.json")).ok();
    let (png, sha) = preset("triage");
    set_image(&home, &bot, &png, &sha, FaceSource::Upload, 5).unwrap();
    // A new bot's own portrait arrives after the upload of another window.
    install_bundled_portrait(&home, &bot, "docs-sync", 6).unwrap();
    assert_eq!(portrait(&home, &bot), Some(sha), "the upload was replaced");
}

#[test]
fn bots_made_at_the_same_time_get_different_portraits() {
    let home = home::short("facerace");
    let _core = home::spawn_serve(&home, &[]);
    for round in 0..3 {
        std::thread::scope(|s| {
            for n in 0..4 {
                let home = &home;
                s.spawn(move || {
                    let name = format!("Bot {round} {n}");
                    let said = window(
                        home,
                        json!({"op":"bot_new","name":name,"job":"Helps.","kind":"claude"}),
                    );
                    assert!(said.get("Ok").is_some(), "{said}");
                });
            }
        });
    }
    let bots = Team::open(&home).bots().unwrap();
    let shown: Vec<_> = bots
        .iter()
        .map(|b| portrait(&home, &b.id).unwrap())
        .collect();
    assert_eq!(shown.len(), 12);
    let different: BTreeSet<_> = shown.iter().collect();
    assert_eq!(different.len(), 12, "two bots share a portrait");
}

#[test]
fn a_picture_and_its_data_file_are_replaced_together_or_not_at_all() {
    let home = home::short("facepair");
    let (png, sha) = preset("triage");
    let old = preset("docs-sync").0;
    for earlier in [Some(&old), None] {
        let bot = add(&home, if earlier.is_some() { "Ori" } else { "Bom" }, false);
        let dir = home.join("team").join(&bot);
        fs::create_dir_all(&dir).unwrap();
        let _ = fs::remove_file(dir.join("face.json"));
        let _ = fs::remove_file(dir.join("face.png"));
        if let Some(old) = earlier {
            fs::write(dir.join("face.png"), old).unwrap();
        }
        // A folder in the place of the data file: only the second write fails.
        fs::create_dir_all(dir.join("face.json/x")).unwrap();
        assert!(set_image(&home, &bot, &png, &sha, FaceSource::Upload, 5).is_err());
        assert_eq!(
            fs::read(dir.join("face.png")).ok().as_ref(),
            earlier,
            "the picture changed alone"
        );
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("face.") && name != "face.png" && name != "face.json")
            .collect();
        assert_eq!(left, Vec::<String>::new(), "files left behind");
    }
}

#[test]
fn a_replacement_that_the_core_did_not_finish_is_taken_back_at_the_start() {
    let home = home::short("facehalf");
    let bot = add(&home, "Ori", false);
    let (png, sha) = preset("triage");
    set_image(&home, &bot, &png, &sha, FaceSource::Upload, 5).unwrap();
    // The new picture is in its place, its data file is not: the core stopped there.
    let dir = home.join("team").join(&bot);
    fs::rename(dir.join("face.png"), dir.join("face.old.png")).unwrap();
    fs::write(dir.join("face.png"), preset("docs-sync").0).unwrap();
    let _core = home::spawn_serve(&home, &[]);
    wait("the earlier picture did not come back", || {
        portrait(&home, &bot).as_ref() == Some(&sha)
    });
    wait("the copy stayed", || !dir.join("face.old.png").exists());
}

/// The window shows each preset under a label; a bot of that name gets that preset.
#[test]
fn a_bot_with_the_shown_name_of_a_preset_gets_that_preset() {
    let home = home::short("facelabel");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/bots/s01Avatars.ts");
    let source = fs::read_to_string(source).unwrap();
    let mut bots = Vec::new();
    for line in source.lines().filter(|l| l.contains("{ slug: '")) {
        let word = |key: &str| {
            let rest = line.split_once(&format!("{key}: '")).unwrap().1;
            rest.split_once('\'').unwrap().0.to_string()
        };
        let (slug, label) = (word("slug"), word("label"));
        if slug != "kuvis" {
            bots.push((add(&home, &label, false), slug, label));
        }
    }
    assert_eq!(bots.len(), BUNDLED_PORTRAITS.len() - 1);
    let _core = home::spawn_serve(&home, &[]);
    for (id, slug, label) in &bots {
        wait("a bot without a portrait got none", || {
            portrait(&home, id).is_some()
        });
        assert_eq!(portrait(&home, id), Some(preset(slug).1), "{label}");
    }
}

/// The core stopped after both files were in place, before the copy was gone; then a file cannot be read at the start.
#[test]
fn a_picture_that_cannot_be_read_at_the_start_is_not_replaced_by_its_copy() {
    for unreadable in ["face.json", "face.png"] {
        let home = home::short("faceread");
        let bot = add(&home, "Ori", false);
        let other = add(&home, "Bom", false);
        let (png, sha) = preset("triage");
        set_image(&home, &bot, &png, &sha, FaceSource::Upload, 5).unwrap();
        let dir = home.join("team").join(&bot);
        let old = preset("docs-sync").0;
        fs::write(dir.join("face.old.png"), &old).unwrap();
        let mode =
            |bits| fs::set_permissions(dir.join(unreadable), fs::Permissions::from_mode(bits));
        mode(0o000).unwrap();
        let _core = home::spawn_serve(&home, &[]);
        wait("a bot without a portrait got none", || {
            portrait(&home, &other).is_some()
        });
        assert!(dir.join("face.old.png").exists(), "the copy is gone");
        mode(0o600).unwrap();
        assert_eq!(portrait(&home, &bot), Some(sha), "the copy replaced it");
        assert_eq!(fs::read(dir.join("face.old.png")).unwrap(), old);
    }
}

/// A replacement stopped between its two files: `face.json` names the first picture, which only the copy holds.
fn stopped_halfway(home: &Path) -> (String, PathBuf, String) {
    let bot = add(home, "Ori", false);
    let (png, sha) = preset("triage");
    set_image(home, &bot, &png, &sha, FaceSource::Upload, 5).unwrap();
    let dir = home.join("team").join(&bot);
    fs::rename(dir.join("face.png"), dir.join("face.old.png")).unwrap();
    fs::write(dir.join("face.png"), preset("docs-sync").0).unwrap();
    (bot, dir, sha)
}

#[test]
fn a_replacement_waits_while_an_earlier_one_cannot_be_checked() {
    let (png, sha) = preset("morning-chief");
    for unreadable in ["face.json", "face.png", "face.old.png"] {
        let home = home::short("facewait");
        let (bot, dir, first) = stopped_halfway(&home);
        let files = ["face.json", "face.png", "face.old.png"].map(|name| dir.join(name));
        let before = files.clone().map(|path| fs::read(path).ok());
        let mode =
            |bits| fs::set_permissions(dir.join(unreadable), fs::Permissions::from_mode(bits));
        mode(0o000).unwrap();
        let said = set_image(&home, &bot, &png, &sha, FaceSource::Upload, 6);
        let _ = mode(0o600);
        assert_eq!(
            files.map(|path| fs::read(path).ok()),
            before,
            "{unreadable}"
        );
        let said = said.unwrap_err();
        assert!(said.contains("cannot be read"), "{unreadable}: {said}");
        // It can be read again: the next replacement goes through.
        assert_eq!(portrait(&home, &bot), None, "{first} is not in its place");
        set_image(&home, &bot, &png, &sha, FaceSource::Upload, 7).unwrap();
        assert_eq!(portrait(&home, &bot).as_ref(), Some(&sha));
        assert!(!dir.join("face.old.png").exists(), "the copy stayed");
    }
}

#[test]
fn a_replacement_that_fails_first_brings_the_earlier_picture_back() {
    let home = home::short("faceagain");
    let (bot, dir, first) = stopped_halfway(&home);
    // A folder in the place of the new data file: this replacement fails.
    fs::create_dir_all(dir.join("face.new.json/x")).unwrap();
    let (png, sha) = preset("morning-chief");
    assert!(set_image(&home, &bot, &png, &sha, FaceSource::Upload, 6).is_err());
    assert_eq!(portrait(&home, &bot), Some(first), "the earlier picture");
}

/// A removed portrait leaves nothing to bring back.
#[test]
fn a_copy_that_no_data_file_names_does_not_stop_a_new_portrait() {
    let home = home::short("facecopy");
    let (bot, dir, _) = stopped_halfway(&home);
    clear(&home, &bot).unwrap();
    assert!(dir.join("face.old.png").exists());
    let (png, sha) = preset("morning-chief");
    set_image(&home, &bot, &png, &sha, FaceSource::Upload, 6).unwrap();
    assert_eq!(portrait(&home, &bot), Some(sha));
    assert!(!dir.join("face.old.png").exists());
}
