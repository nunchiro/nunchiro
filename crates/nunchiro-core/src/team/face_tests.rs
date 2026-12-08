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

    let (png, sha) = sanitize_bytes(&make_png(16, 16, &[])).unwrap();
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
    let (png, sha) = sanitize_bytes(&make_png(16, 16, &[])).unwrap();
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
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    let err = sanitize_bytes(svg).unwrap_err();
    assert!(err.contains("SVG"), "unexpected error: {err}");

    let xml_svg = br#"  <?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"></svg>"#;
    assert!(sanitize_bytes(xml_svg).is_err());

    let html = b"<!DOCTYPE html><html><body>hi</body></html>";
    assert!(sanitize_bytes(html).is_err());

    // Over 10 MiB input is refused before invoking sips.
    let mut big = make_png(4, 4, &[]);
    big.resize((MAX_INPUT_BYTES as usize) + 1, 0);
    let err = sanitize_bytes(&big).unwrap_err();
    assert!(err.contains("10 MiB"), "unexpected error: {err}");
}

#[test]
fn exif_is_gone_after_sanitise() {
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

    let (clean, sha) = sanitize_bytes(&input).unwrap();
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
}

#[test]
fn agent_face_needs_owner_yes() {
    let home = test_home("owner-yes");
    let bot_id = add_bot(&home, "Designer");
    let mut sessions = Sessions::open(&home).unwrap();
    let (caller, _launch) = sessions.seed_face_test_seat(&bot_id, Team::open(&home).home());

    let src_file = home.join("concept.png");
    fs::write(&src_file, make_png(20, 20, &[])).unwrap();

    sessions
        .handle_agent(
            &caller,
            Request::BotFacePropose {
                bot: bot_id.clone(),
                file: Some(src_file.to_string_lossy().into_owned()),
                accent: None,
                extra: None,
            },
        )
        .unwrap();

    // Nothing written to team/<bot-id>/ before owner approval!
    assert!(!home.join("team").join(&bot_id).join("face.png").exists());
    assert!(!home.join("team").join(&bot_id).join("face.json").exists());
    assert!(read(&home, &bot_id).is_none());

    // Pending owner card exists with FaceOffer and staged preview.
    let items = sessions.queue.owner_items();
    let card = items
        .iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::FaceOffer { bot, .. }) if bot == &bot_id))
        .expect("FaceOffer owner card should be enqueued");
    let Some(OwnerAsk::FaceOffer { stage, sha256, .. }) = &card.owner else {
        unreachable!();
    };
    let stage_id = stage.as_deref().expect("stage id");
    let sha = sha256.as_deref().expect("sha256");
    assert!(read_staged_png_checked(&home, stage_id, &sha[..16]).is_some());

    // Owner No discards staging and leaves bot sidecar untouched.
    sessions
        .handle(Request::Answer {
            item: card.id.clone(),
            answer: Answer::Deny,
            confirmed: true,
        })
        .unwrap();
    assert!(read(&home, &bot_id).is_none());
    assert!(read_staged_png_checked(&home, stage_id, &sha[..16]).is_none());

    // Propose again and answer Yes -> commits atomically and cleans staging.
    sessions
        .handle_agent(
            &caller,
            Request::BotFacePropose {
                bot: bot_id.clone(),
                file: Some(src_file.to_string_lossy().into_owned()),
                accent: None,
                extra: None,
            },
        )
        .unwrap();
    let card2 = sessions
        .queue
        .owner_items()
        .into_iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::FaceOffer { bot, .. }) if bot == &bot_id))
        .expect("second FaceOffer card");
    let Some(OwnerAsk::FaceOffer { stage: stage2, .. }) = &card2.owner else {
        unreachable!();
    };
    let stage2_id = stage2.clone().unwrap();
    sessions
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

    let _ = sessions.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn no_url_is_fetched() {
    for url in [
        "https://example.com/avatar.png",
        "http://127.0.0.1:9/avatar.png",
        "file:///etc/passwd",
        "ftp://example.com/a.png",
        "data:image/png;base64,iVBORw0KGgo=",
        "javascript:alert(1)",
        "custom+scheme://host/file.png",
    ] {
        let err = sanitize_file(url).unwrap_err();
        assert!(
            err.contains("URL"),
            "expected URL refusal for {url}, got: {err}"
        );
    }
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
    let (png, sha) = sanitize_bytes(&make_png(8, 8, &[])).unwrap();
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

    // Direct owner call succeeds.
    let reply = sessions
        .handle(Request::BotFaceSet {
            id: bot_id.clone(),
            file: None,
            image_b64: None,
            accent: Some("mint".into()),
            extra: Some("hat".into()),
        })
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
    let (png, sha) = sanitize_bytes(&make_png(16, 16, &[])).unwrap();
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
