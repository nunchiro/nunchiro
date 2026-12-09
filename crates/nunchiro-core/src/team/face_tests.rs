//! Tests for per-bot sidecar portraits (`team/face.rs`, `http/face.rs`, `sessions/face.rs`).
use super::*;
use crate::{
    api::{AgentKind, Reply, Request},
    queue::{Answer, OwnerAsk},
    sessions::Sessions,
    team::{Team, Teammate},
};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

fn test_home(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nunchiro-face-{tag}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn add_bot(home: &Path, name: &str) -> String {
    let team = Team::open(home);
    let list = team
        .save(
            None,
            Teammate {
                id: String::new(),
                name: name.into(),
                job: "Helps with daily notes.".into(),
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
        .unwrap();
    list.into_iter().find(|t| t.name == name).unwrap().id
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in bytes {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(kind);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
    out
}

/// Builds a small valid RGB PNG with optional extra chunks (such as `eXIf` / `tEXt`).
fn make_png(w: u32, h: u32, extra_chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut out = PNG_SIG.to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    for (kind, data) in extra_chunks {
        out.extend_from_slice(&png_chunk(kind, data));
    }
    let mut row = Vec::with_capacity(w as usize * 3 + 1);
    row.push(0); // filter 0
    for _ in 0..w {
        row.extend_from_slice(&[0x55, 0x88, 0xCC]);
    }
    let mut raw = Vec::with_capacity(row.len() * h as usize);
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    // Uncompressed zlib stream (stored deflate block) for tiny test images.
    assert!(raw.len() <= u16::MAX as usize);
    let len = raw.len() as u16;
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.len() >= 24 && &bytes[..8] == PNG_SIG && &bytes[12..16] == b"IHDR");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h)
}

#[test]
fn bots_json_bytes_unchanged_with_a_portrait() {
    let home = test_home("unchanged");
    let bot_id = add_bot(&home, "Morning");
    let bots_path = home.join("team/bots.json");
    let before = fs::read(&bots_path).unwrap();

    let (png, sha) = sanitize_bytes(&home, &make_png(16, 16, &[])).unwrap();
    let sidecar = set_image(
        &home,
        &bot_id,
        &png,
        &sha,
        FaceSource::Upload,
        1_700_000_000,
    )
    .unwrap();
    assert!(matches!(sidecar, FaceSidecar::Image { v: 1, .. }));

    let after_img = fs::read(&bots_path).unwrap();
    assert_eq!(
        before, after_img,
        "bots.json must stay byte-identical after image portrait"
    );

    set_drawn(&home, &bot_id, "teal", "glasses").unwrap();
    let after_drawn = fs::read(&bots_path).unwrap();
    assert_eq!(
        before, after_drawn,
        "bots.json must stay byte-identical after drawn portrait"
    );

    clear(&home, &bot_id).unwrap();
    let after_clear = fs::read(&bots_path).unwrap();
    assert_eq!(
        before, after_clear,
        "bots.json must stay byte-identical after clearing portrait"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn older_reader_loads_roster_with_sidecar_present() {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyFace {
        shape: String,
        tile: String,
    }
    #[allow(dead_code)]
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyBot {
        id: String,
        name: String,
        job: String,
        face: LegacyFace,
        seat: serde_json::Value,
        agent: String,
        model: serde_json::Value,
        #[serde(default)]
        v1: serde_json::Value,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyStored {
        version: u32,
        bots: Vec<LegacyBot>,
    }

    let home = test_home("older-reader");
    let bot_id = add_bot(&home, "Briefing");
    let (png, sha) = sanitize_bytes(&home, &make_png(16, 16, &[])).unwrap();
    set_image(
        &home,
        &bot_id,
        &png,
        &sha,
        FaceSource::Upload,
        1_700_000_000,
    )
    .unwrap();

    assert!(home.join("team").join(&bot_id).join("face.png").is_file());
    assert!(home.join("team").join(&bot_id).join("face.json").is_file());

    let raw = fs::read(home.join("team/bots.json")).unwrap();
    let stored: LegacyStored = serde_json::from_slice(&raw).unwrap();
    assert_eq!(stored.version, 1);
    assert_eq!(stored.bots.len(), 1);
    assert_eq!(stored.bots[0].id, bot_id);
    assert!(!stored.bots[0].face.shape.is_empty() && !stored.bots[0].face.tile.is_empty());

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn svg_and_oversize_are_refused() {
    let home = test_home("svg-oversize");
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    let err = sanitize_bytes(&home, svg).unwrap_err();
    assert!(err.contains("SVG"), "unexpected error: {err}");

    let xml_svg = br#"  <?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"></svg>"#;
    assert!(sanitize_bytes(&home, xml_svg).is_err());

    let html = b"<!DOCTYPE html><html><body>hi</body></html>";
    assert!(sanitize_bytes(&home, html).is_err());

    // Over 10 MiB input is refused before invoking sips.
    let mut big = make_png(4, 4, &[]);
    big.resize((MAX_INPUT_BYTES as usize) + 1, 0);
    let err = sanitize_bytes(&home, &big).unwrap_err();
    assert!(err.contains("10 MiB"), "unexpected error: {err}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn exif_is_gone_after_sanitise() {
    let home = test_home("exif");
    let secret_gps = b"Exif\0\0GPSLatitude=37.7749N;GPSLongitude=122.4194W;OwnerSecret";
    let secret_text = b"Comment\0PrivateCameraSerial99999";
    let input = make_png(
        32,
        24,
        &[
            (b"eXIf", secret_gps),
            (b"tEXt", secret_text),
            (b"iTXt", b"Author\0\0\0\0\0HiddenAuthor"),
        ],
    );

    let (clean, sha) = sanitize_bytes(&home, &input).unwrap();
    assert_eq!(png_dimensions(&clean), (PORTRAIT_PX, PORTRAIT_PX));
    assert!(clean.len() <= MAX_OUTPUT_BYTES);
    assert_eq!(sha256_hex(&clean), sha);
    assert!(
        !clean
            .windows(4)
            .any(|w| matches!(w, b"eXIf" | b"tEXt" | b"iTXt" | b"zTXt")),
        "metadata chunk survived sanitization"
    );
    assert!(
        !clean
            .windows(b"GPSLatitude".len())
            .any(|w| w == b"GPSLatitude"),
        "EXIF payload survived sanitization"
    );
    assert!(
        !clean
            .windows(b"PrivateCameraSerial".len())
            .any(|w| w == b"PrivateCameraSerial"),
        "tEXt payload survived sanitization"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn agent_face_needs_owner_yes() {
    let home = test_home("owner-yes");
    let bot_id = add_bot(&home, "Designer");
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (caller, _launch) = registry
        .lock()
        .unwrap()
        .seed_face_test_seat(&bot_id, Team::open(&home).home());

    let src_file = home.join("concept.png");
    fs::write(&src_file, make_png(20, 20, &[])).unwrap();
    let src_str = src_file.to_string_lossy().into_owned();

    // On-lock handle_agent refuses to run sips under lock.
    let on_lock_err = registry
        .lock()
        .unwrap()
        .handle_agent(
            &caller,
            Request::BotFacePropose {
                bot: bot_id.clone(),
                file: Some(src_str.clone()),
                accent: None,
                extra: None,
            },
        )
        .unwrap_err();
    assert!(on_lock_err.contains("off the registry lock"));

    // Off-lock proposal stages image and raises FaceOffer card.
    Sessions::propose_face_off_lock(&registry, &caller, &bot_id, Some(&src_str), None, None)
        .unwrap();

    // Nothing written to team/<bot-id>/ before owner approval!
    assert!(!home.join("team").join(&bot_id).join("face.png").exists());
    assert!(!home.join("team").join(&bot_id).join("face.json").exists());
    assert!(read(&home, &bot_id).is_none());

    // Pending owner card exists with FaceOffer and staged preview.
    let card = registry
        .lock()
        .unwrap()
        .queue
        .owner_items()
        .into_iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::FaceOffer { bot, .. }) if bot == &bot_id))
        .expect("FaceOffer owner card should be enqueued");
    let Some(OwnerAsk::FaceOffer { stage, sha256, .. }) = &card.owner else {
        unreachable!();
    };
    let stage_id = stage.as_deref().expect("stage id");
    let sha = sha256.as_deref().expect("sha256");
    assert!(read_staged_png_checked(&home, stage_id, &sha[..16]).is_some());

    // Owner No discards staging and leaves bot sidecar untouched.
    registry
        .lock()
        .unwrap()
        .handle(Request::Answer {
            item: card.id.clone(),
            answer: Answer::Deny,
            confirmed: true,
        })
        .unwrap();
    assert!(read(&home, &bot_id).is_none());
    assert!(read_staged_png_checked(&home, stage_id, &sha[..16]).is_none());

    // Propose again and answer Yes -> commits atomically and cleans staging.
    Sessions::propose_face_off_lock(&registry, &caller, &bot_id, Some(&src_str), None, None)
        .unwrap();
    let card2 = registry
        .lock()
        .unwrap()
        .queue
        .owner_items()
        .into_iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::FaceOffer { bot, .. }) if bot == &bot_id))
        .expect("second FaceOffer card");
    let Some(OwnerAsk::FaceOffer { stage: stage2, .. }) = &card2.owner else {
        unreachable!();
    };
    let stage2_id = stage2.clone().unwrap();
    registry
        .lock()
        .unwrap()
        .handle(Request::Answer {
            item: card2.id,
            answer: Answer::AllowOnce,
            confirmed: true,
        })
        .unwrap();

    assert!(matches!(
        read(&home, &bot_id),
        Some(FaceSidecar::Image {
            v: 1,
            source: FaceSource::Generated,
            ..
        })
    ));
    assert!(read_staged_png_checked(&home, &stage2_id, &sha[..16]).is_none());

    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn no_url_is_fetched() {
    let home = test_home("no-url");
    for url in [
        "https://example.com/avatar.png",
        "http://127.0.0.1:9/avatar.png",
        "file:///etc/passwd",
        "ftp://example.com/a.png",
        "data:image/png;base64,iVBORw0KGgo=",
        "javascript:alert(1)",
        "custom+scheme://host/file.png",
    ] {
        let err = sanitize_file(&home, url).unwrap_err();
        assert!(
            err.contains("URL"),
            "expected URL refusal for {url}, got: {err}"
        );
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn closed_drawn_words_validation() {
    let home = test_home("drawn-words");
    let bot_id = add_bot(&home, "Sketch");

    let ok = set_drawn(&home, &bot_id, "sky", "glasses").unwrap();
    assert_eq!(
        ok,
        FaceSidecar::Drawn {
            v: 1,
            accent: "sky".into(),
            extra: "glasses".into(),
        }
    );
    assert_eq!(read(&home, &bot_id), Some(ok));

    for (accent, extra) in [
        ("<svg onload=alert(1)>", "glasses"),
        ("sky", "<path d='M0 0'/>"),
        ("neon-custom", "none"),
        ("sky", "cape"),
        ("", "none"),
    ] {
        assert!(
            set_drawn(&home, &bot_id, accent, extra).is_err(),
            "should reject ({accent}, {extra})"
        );
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn path_traversal_on_bot_id_refused() {
    let home = test_home("traversal");
    let (png, sha) = sanitize_bytes(&home, &make_png(8, 8, &[])).unwrap();
    for bad in ["../outside", "a/b", "a\\b", "..", "", "bad\0id"] {
        assert!(validate_bot_id(bad).is_err(), "accepted {bad:?}");
        assert!(set_image(&home, bad, &png, &sha, FaceSource::Upload, 1).is_err());
        assert!(set_drawn(&home, bad, "sky", "none").is_err());
        assert!(clear(&home, bad).is_err());
        assert!(read(&home, bad).is_none());
        assert!(read_png_checked(&home, bad, &sha[..16]).is_none());
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn session_cannot_call_bot_face_set_directly() {
    let home = test_home("session-refusal");
    let bot_id = add_bot(&home, "Guard");
    let mut sessions = Sessions::open(&home).unwrap();
    let (caller, _launch) = sessions.seed_face_test_seat(&bot_id, Team::open(&home).home());

    let err_set = sessions
        .handle_agent(
            &caller,
            Request::BotFaceSet {
                id: bot_id.clone(),
                file: None,
                image_b64: None,
                accent: Some("mint".into()),
                extra: Some("hat".into()),
            },
        )
        .unwrap_err();
    assert!(!err_set.is_empty());

    let err_clear = sessions
        .handle_agent(&caller, Request::BotFaceClear { id: bot_id.clone() })
        .unwrap_err();
    assert!(!err_clear.is_empty());
    assert!(read(&home, &bot_id).is_none());

    assert!(
        sessions
            .handle_agent(
                &caller,
                Request::BotFaceUpload(UploadPiece {
                    id: bot_id.clone(),
                    upload: "upload-12345678".into(),
                    offset: 0,
                    chunk_b64: String::new(),
                    last: true,
                    sha256: "0".repeat(64),
                }),
            )
            .is_err()
    );
    assert!(
        sessions
            .handle_agent(
                &caller,
                Request::BotFaceGet(GetQuery {
                    id: Some(bot_id.clone()),
                    stage: None,
                    sha16: "0".repeat(16),
                }),
            )
            .is_err()
    );

    // Direct owner call runs off-lock via face::handle_request and succeeds.
    let reply = handle_request(
        &home,
        Request::BotFaceSet {
            id: bot_id.clone(),
            file: None,
            image_b64: None,
            accent: Some("mint".into()),
            extra: Some("hat".into()),
        },
    )
    .unwrap();
    assert!(matches!(
        reply,
        Reply::BotFace {
            sidecar: Some(_),
            ..
        }
    ));

    let _ = sessions.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn http_face_route_serves_verified_png_and_refuses_bad_hash_or_traversal() {
    let home = test_home("http-face");
    let bot_id = add_bot(&home, "Portrait");
    let (png, sha) = sanitize_bytes(&home, &make_png(16, 16, &[])).unwrap();
    set_image(
        &home,
        &bot_id,
        &png,
        &sha,
        FaceSource::Upload,
        1_700_000_000,
    )
    .unwrap();
    let stage_id = stage_image(&home, &png, &sha).unwrap();

    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, _token) = crate::http::spawn(&home, sessions, stopping.clone()).unwrap();

    let get = |path: &str| -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let req =
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).unwrap();
        let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (
            String::from_utf8_lossy(&resp[..split]).into_owned(),
            resp[split + 4..].to_vec(),
        )
    };

    let sha16 = &sha[..16];
    let (head, body) = get(&format!("/face/{bot_id}-{sha16}.png"));
    assert!(head.starts_with("HTTP/1.1 200 OK"), "head: {head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: image/png")
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("x-content-type-options: nosniff")
    );
    assert_eq!(body, png);

    // Staged offer preview works too.
    let (offer_head, offer_body) = get(&format!("/face/offer-{stage_id}-{sha16}.png"));
    assert!(
        offer_head.starts_with("HTTP/1.1 200 OK"),
        "head: {offer_head}"
    );
    assert_eq!(offer_body, png);

    // Wrong hash -> 404.
    let (bad_head, _) = get(&format!("/face/{bot_id}-0000000000000000.png"));
    assert!(bad_head.starts_with("HTTP/1.1 404"), "head: {bad_head}");

    // Path traversal -> 404.
    let (trav_head, _) = get(&format!("/face/..%2f{bot_id}-{sha16}.png"));
    assert!(trav_head.starts_with("HTTP/1.1 404"), "head: {trav_head}");
    let (trav2_head, _) = get(&format!("/face/../{bot_id}-{sha16}.png"));
    assert!(trav2_head.starts_with("HTTP/1.1 404"), "head: {trav2_head}");

    stopping.store(true, Ordering::SeqCst);
    let _ = fs::remove_dir_all(&home);
}

/// Builds a valid RGB PNG of any dimension (using multiple uncompressed deflate blocks if > 65535 B).
fn make_large_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = PNG_SIG.to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    let row_len = w as usize * 3 + 1;
    let mut raw = Vec::with_capacity(row_len * h as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend_from_slice(&[(x % 251) as u8, (y % 251) as u8, ((x + y) % 251) as u8]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut pos = 0usize;
    while pos < raw.len() {
        let take = (raw.len() - pos).min(65535);
        let is_last = pos + take == raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len = take as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + take]);
        pos += take;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

#[cfg(target_os = "macos")]
#[test]
fn sips_sandbox_denies_home_secrets_and_outside_writes() {
    let home = test_home("sandbox-hard");
    let token_file = home.join("core.token");
    let secret_file = home.join("secret.txt");
    fs::write(&token_file, "top-secret-token").unwrap();
    fs::write(&secret_file, "private-home-data").unwrap();

    let scratch = std::env::temp_dir().join(format!("nunchiro-sbx-{}", store::new_id().unwrap()));
    fs::create_dir_all(&scratch).unwrap();
    let outside = std::env::temp_dir().join(format!("nunchiro-out-{}", store::new_id().unwrap()));
    fs::create_dir_all(&outside).unwrap();

    let profile = sips_profile(&home, &scratch).unwrap();
    assert!(!profile.contains("(subpath \"/private/var/folders\")"));
    assert!(profile.contains(".ssh"));
    assert!(profile.contains("Library/Keychains"));

    // Reading core.token or any file inside Nunchiro home fails under the profile.
    let read_secret = Command::new("/usr/bin/sandbox-exec")
        .env_clear()
        .arg("-p")
        .arg(&profile)
        .arg("/bin/cat")
        .arg(&secret_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(
        !read_secret.success(),
        "sandbox must deny reading Nunchiro home"
    );

    let read_token = Command::new("/usr/bin/sandbox-exec")
        .env_clear()
        .arg("-p")
        .arg(&profile)
        .arg("/bin/cat")
        .arg(&token_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(
        !read_token.success(),
        "sandbox must deny reading core.token"
    );

    // Writing to a sibling directory in temp/var/folders outside scratch fails.
    let escape_file = outside.join("escaped.txt");
    let write_outside = Command::new("/usr/bin/sandbox-exec")
        .env_clear()
        .arg("-p")
        .arg(&profile)
        .arg("/usr/bin/touch")
        .arg(&escape_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(
        !write_outside.success(),
        "sandbox must deny writes outside scratch"
    );
    assert!(!escape_file.exists());

    // Writing inside scratch succeeds, and sips itself converts an image cleanly.
    let ok_file = scratch.join("ok.txt");
    let write_inside = Command::new("/usr/bin/sandbox-exec")
        .env_clear()
        .arg("-p")
        .arg(&profile)
        .arg("/usr/bin/touch")
        .arg(&ok_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(
        write_inside.success(),
        "sandbox must allow writes inside scratch"
    );

    let (clean, _) = sanitize_bytes(&home, &make_png(24, 24, &[])).unwrap();
    assert_eq!(png_dimensions(&clean), (PORTRAIT_PX, PORTRAIT_PX));

    let _ = fs::remove_dir_all(&scratch);
    let _ = fs::remove_dir_all(&outside);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn ws_chunked_upload_over_1mb_succeeds_and_over_10mb_refused() {
    use tungstenite::client::IntoClientRequest;

    let home = test_home("ws-chunked");
    let bot_id = add_bot(&home, "BigPhoto");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = crate::http::spawn(&home, sessions, stopping.clone()).unwrap();

    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    req.headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    let (mut ws, _) = tungstenite::connect(req).unwrap();

    let call_ws = |ws: &mut tungstenite::WebSocket<_>,
                   id: u64,
                   request: serde_json::Value|
     -> serde_json::Value {
        let frame = serde_json::json!({ "id": id, "request": request });
        ws.send(tungstenite::Message::Text(frame.to_string().into()))
            .unwrap();
        loop {
            if let tungstenite::Message::Text(txt) = ws.read().unwrap() {
                let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
                if v.get("id").and_then(|x| x.as_u64()) == Some(id) {
                    return v["response"].clone();
                }
            }
        }
    };

    // Build a real > 1.5 MiB valid PNG (720x720 uncompressed RGB = ~1.55 MiB).
    let big_png = make_large_png(720, 720);
    assert!(big_png.len() > 1_500_000, "got {} bytes", big_png.len());
    let sha256 = sha256_hex(&big_png);
    let upload_id = store::new_id().unwrap();
    let piece = 192 * 1024usize;
    let mut seq = 1u64;
    let mut final_sidecar = None;
    let mut offset = 0usize;
    while offset < big_png.len() {
        let end = (offset + piece).min(big_png.len());
        let last = end == big_png.len();
        let chunk_b64 = crate::images::encode(&big_png[offset..end]);
        let resp = call_ws(
            &mut ws,
            seq,
            serde_json::json!({
                "op": "bot_face_upload",
                "id": bot_id,
                "upload": upload_id,
                "offset": offset,
                "chunk_b64": chunk_b64,
                "last": last,
                "sha256": sha256,
            }),
        );
        seq += 1;
        assert!(resp.get("Ok").is_some(), "chunk upload failed: {resp}");
        if last {
            final_sidecar = resp["Ok"]["sidecar"].as_object().cloned();
        }
        offset = end;
    }
    let sidecar = final_sidecar.expect("final chunk should return committed sidecar");
    let committed_sha = sidecar["sha256"].as_str().unwrap().to_string();

    // Same WebSocket stays open and serves the sanitized PNG via authenticated BotFaceGet!
    let get_resp = call_ws(
        &mut ws,
        seq,
        serde_json::json!({
            "op": "bot_face_get",
            "id": bot_id,
            "sha16": &committed_sha[..16],
        }),
    );
    seq += 1;
    let png_b64 = get_resp["Ok"]["png_b64"].as_str().expect("png_b64");
    let got_png = crate::images::decode(png_b64).unwrap();
    assert_eq!(png_dimensions(&got_png), (PORTRAIT_PX, PORTRAIT_PX));
    assert_eq!(sha256_hex(&got_png), committed_sha);

    // Over 10 MiB upload is refused cleanly without dropping the WS and cleans up any part file.
    let over_id = store::new_id().unwrap();
    let over_resp = call_ws(
        &mut ws,
        seq,
        serde_json::json!({
            "op": "bot_face_upload",
            "id": bot_id,
            "upload": over_id,
            "offset": MAX_INPUT_BYTES,
            "chunk_b64": crate::images::encode(b"x"),
            "last": true,
            "sha256": "0".repeat(64),
        }),
    );
    seq += 1;
    let err = over_resp["Err"].as_str().expect("over 10 MiB must error");
    assert!(err.contains("10 MiB"), "got {err}");
    assert!(
        !home
            .join("team/.face-upload")
            .join(format!(".part-{over_id}"))
            .exists()
    );

    // WS is STILL alive after rejection.
    let ping = call_ws(
        &mut ws,
        seq,
        serde_json::json!({
            "op": "bot_face_get",
            "id": bot_id,
            "sha16": &committed_sha[..16],
        }),
    );
    assert!(ping.get("Ok").is_some(), "WS must remain open: {ping}");

    stopping.store(true, Ordering::SeqCst);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn removing_bot_cleans_portrait_and_refuses_reads() {
    let home = test_home("remove-bot");
    let bot_id = add_bot(&home, "Ephemeral");
    let (png, sha) = sanitize_bytes(&home, &make_png(16, 16, &[])).unwrap();
    set_image(
        &home,
        &bot_id,
        &png,
        &sha,
        FaceSource::Upload,
        1_700_000_000,
    )
    .unwrap();

    assert!(home.join("team").join(&bot_id).join("face.png").is_file());
    assert!(home.join("team").join(&bot_id).join("face.json").is_file());
    assert!(read_png_checked(&home, &bot_id, &sha[..16]).is_some());

    Team::open(&home).remove(&bot_id).unwrap();
    assert!(!home.join("team").join(&bot_id).join("face.png").exists());
    assert!(!home.join("team").join(&bot_id).join("face.json").exists());
    assert!(read(&home, &bot_id).is_none());
    assert!(read_png_checked(&home, &bot_id, &sha[..16]).is_none());

    // Even if orphaned files are manually recreated for the deleted bot, reads refuse them.
    let dir = home.join("team").join(&bot_id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("face.png"), &png).unwrap();
    fs::write(
        dir.join("face.json"),
        serde_json::to_vec(&FaceSidecar::Image {
            v: 1,
            sha256: sha.clone(),
            source: FaceSource::Upload,
            at: 1,
        })
        .unwrap(),
    )
    .unwrap();
    assert!(read(&home, &bot_id).is_none());
    assert!(read_png_checked(&home, &bot_id, &sha[..16]).is_none());
    assert!(
        get_png_b64(
            &home,
            &GetQuery {
                id: Some(bot_id.clone()),
                stage: None,
                sha16: sha[..16].to_string(),
            }
        )
        .is_err()
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn http_face_refuses_bad_host_and_origin_with_403_and_delays_read_done() {
    let home = test_home("http-403-readdone");
    let bot_id = add_bot(&home, "Gate");
    let (png, sha) = sanitize_bytes(&home, &make_png(16, 16, &[])).unwrap();
    set_image(&home, &bot_id, &png, &sha, FaceSource::Upload, 1).unwrap();
    let sha16 = &sha[..16];

    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, _) = crate::http::spawn(&home, sessions, stopping.clone()).unwrap();

    let send_raw = |raw: &str| -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).unwrap();
        String::from_utf8_lossy(&resp).into_owned()
    };

    // Bad Host -> 403
    let bad_host = send_raw(&format!(
        "GET /face/{bot_id}-{sha16}.png HTTP/1.1\r\nHost: evil.example:1234\r\nConnection: close\r\n\r\n"
    ));
    assert!(bad_host.starts_with("HTTP/1.1 403"), "got: {bad_host}");

    // Bad Origin -> 403
    let bad_origin = send_raw(&format!(
        "GET /face/{bot_id}-{sha16}.png HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nConnection: close\r\n\r\n"
    ));
    assert!(bad_origin.starts_with("HTTP/1.1 403"), "got: {bad_origin}");

    // read_done() must NOT fire after just 10 bytes ("GET /face/"), only after complete head!
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let lport = listener.local_addr().unwrap().port();
    let mut client = TcpStream::connect(("127.0.0.1", lport)).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    let done_flag = Arc::new(AtomicBool::new(false));
    let done_clone = done_flag.clone();
    let home_clone = home.clone();
    let origins = vec!["tauri://localhost".to_string()];
    let handle = std::thread::spawn(move || {
        crate::http::face::try_serve_window(&mut server, lport, &origins, &home_clone, &|| {
            done_clone.store(true, Ordering::SeqCst);
        })
    });
    // Send only 10 bytes, hold connection open.
    client.write_all(b"GET /face/").unwrap();
    client.flush().unwrap();
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        !done_flag.load(Ordering::SeqCst),
        "read_done must NOT be called before the complete HTTP head arrives"
    );
    // Now finish the request head.
    let rest = format!(
        "{bot_id}-{sha16}.png HTTP/1.1\r\nHost: 127.0.0.1:{lport}\r\nConnection: close\r\n\r\n"
    );
    client.write_all(rest.as_bytes()).unwrap();
    client.flush().unwrap();
    let mut out = Vec::new();
    client.read_to_end(&mut out).unwrap();
    handle.join().unwrap().unwrap().unwrap();
    assert!(done_flag.load(Ordering::SeqCst));
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 200 OK"));

    stopping.store(true, Ordering::SeqCst);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn face_offer_replacement_discards_old_stage_and_drawn_yes_commits() {
    let home = test_home("replace-drawn");
    let bot_id = add_bot(&home, "Artist");
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (caller, _launch) = registry
        .lock()
        .unwrap()
        .seed_face_test_seat(&bot_id, Team::open(&home).home());

    let src1 = home.join("v1.png");
    let src2 = home.join("v2.png");
    fs::write(&src1, make_png(16, 16, &[])).unwrap();
    fs::write(&src2, make_png(24, 24, &[])).unwrap();

    // First proposal stages stage1.
    Sessions::propose_face_off_lock(
        &registry,
        &caller,
        &bot_id,
        Some(&src1.to_string_lossy()),
        None,
        None,
    )
    .unwrap();
    let stage1 = registry
        .lock()
        .unwrap()
        .queue
        .owner_items()
        .into_iter()
        .find_map(|d| match d.owner {
            Some(OwnerAsk::FaceOffer { bot, stage, .. }) if bot == bot_id => stage,
            _ => None,
        })
        .unwrap();
    assert!(stage_path(&home, &stage1).unwrap().is_file());

    // Second proposal replaces card and discards stage1 on disk.
    Sessions::propose_face_off_lock(
        &registry,
        &caller,
        &bot_id,
        Some(&src2.to_string_lossy()),
        None,
        None,
    )
    .unwrap();
    assert!(
        !stage_path(&home, &stage1).unwrap().exists(),
        "old staged PNG must be discarded when FaceOffer is replaced"
    );
    let card2 = registry
        .lock()
        .unwrap()
        .queue
        .owner_items()
        .into_iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::FaceOffer { bot, .. }) if bot == &bot_id))
        .unwrap();
    registry
        .lock()
        .unwrap()
        .handle(Request::Answer {
            item: card2.id,
            answer: Answer::AllowOnce,
            confirmed: true,
        })
        .unwrap();
    assert!(home.join("team").join(&bot_id).join("face.png").is_file());

    // Now propose a drawn portrait and accept Yes -> commits drawn sidecar & removes face.png.
    Sessions::propose_face_off_lock(
        &registry,
        &caller,
        &bot_id,
        None,
        Some("sky"),
        Some("glasses"),
    )
    .unwrap();
    let drawn_card = registry
        .lock()
        .unwrap()
        .queue
        .owner_items()
        .into_iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::FaceOffer { bot, .. }) if bot == &bot_id))
        .unwrap();
    registry
        .lock()
        .unwrap()
        .handle(Request::Answer {
            item: drawn_card.id,
            answer: Answer::AllowOnce,
            confirmed: true,
        })
        .unwrap();
    assert_eq!(
        read(&home, &bot_id),
        Some(FaceSidecar::Drawn {
            v: 1,
            accent: "sky".into(),
            extra: "glasses".into(),
        })
    );
    assert!(!home.join("team").join(&bot_id).join("face.png").exists());

    // read_all reads metadata without hashing PNGs (smoke check on roster).
    let bots = Team::open(&home).bots().unwrap();
    let all = read_all(&home, &bots);
    assert_eq!(all.get(&bot_id), read(&home, &bot_id).as_ref());

    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}
