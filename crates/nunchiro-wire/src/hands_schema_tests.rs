use super::schema_impl::{HandsRefusalCodeMirror, HandsReplyMirror, HandsReqMirror};
use super::{HandVerb, HandsRefusalCode, HandsReply, HandsReq};
use serde_json::{json, to_string};

fn forget_rule() -> super::MacAppChange {
    super::MacAppChange::Forget {
        rule_id: "rule-1".into(),
    }
}

#[test]
fn real_types_and_schema_mirrors_serialize_byte_equally() {
    let req_pairs = [
        (HandsReq::Ping, HandsReqMirror::Ping),
        (HandsReq::Status, HandsReqMirror::Status),
        (
            HandsReq::Capabilities { target: None },
            HandsReqMirror::Capabilities { target: None },
        ),
        (
            HandsReq::Capabilities {
                target: Some("com.apple.Finder".into()),
            },
            HandsReqMirror::Capabilities {
                target: Some("com.apple.Finder".into()),
            },
        ),
        (HandsReq::TccCheck, HandsReqMirror::TccCheck),
        (
            HandsReq::HelperNext {
                helper_version: Some("0.1.0".into()),
                granted_apps: vec!["com.apple.Notes".into()],
                protocol_version: Some(super::HANDS_PROTOCOL_VERSION),
                kill_switch_ready: Some(true),
                control_only: false,
            },
            HandsReqMirror::HelperNext {
                helper_version: Some("0.1.0".into()),
                granted_apps: vec!["com.apple.Notes".into()],
                protocol_version: Some(super::HANDS_PROTOCOL_VERSION),
                kill_switch_ready: Some(true),
                control_only: false,
            },
        ),
        (
            HandsReq::HelperNext {
                helper_version: None,
                granted_apps: vec![],
                protocol_version: Some(super::HANDS_PROTOCOL_VERSION),
                kill_switch_ready: Some(true),
                control_only: true,
            },
            HandsReqMirror::HelperNext {
                helper_version: None,
                granted_apps: vec![],
                protocol_version: Some(super::HANDS_PROTOCOL_VERSION),
                kill_switch_ready: Some(true),
                control_only: true,
            },
        ),
        (
            HandsReq::HelperDone {
                id: 3,
                ok: true,
                result: Some(json!({"ok": true})),
                error: None,
            },
            HandsReqMirror::HelperDone {
                id: 3,
                ok: true,
                result: Some(json!({"ok": true})),
                error: None,
            },
        ),
        (
            HandsReq::CalendarList {
                from: Some("2026-12-14T00:00:00Z".into()),
                to: None,
                calendar: Some("Home".into()),
            },
            HandsReqMirror::CalendarList {
                from: Some("2026-12-14T00:00:00Z".into()),
                to: None,
                calendar: Some("Home".into()),
            },
        ),
        (
            HandsReq::CalendarGet {
                event_id: "e1".into(),
                calendar: None,
            },
            HandsReqMirror::CalendarGet {
                event_id: "e1".into(),
                calendar: None,
            },
        ),
        (
            HandsReq::RemindersList {
                list: Some("Tasks".into()),
                include_completed: true,
            },
            HandsReqMirror::RemindersList {
                list: Some("Tasks".into()),
                include_completed: true,
            },
        ),
        (
            HandsReq::NotesSearch {
                query: "plan".into(),
                limit: Some(5),
            },
            HandsReqMirror::NotesSearch {
                query: "plan".into(),
                limit: Some(5),
            },
        ),
        (
            HandsReq::NotesRead {
                note_id: "n1".into(),
            },
            HandsReqMirror::NotesRead {
                note_id: "n1".into(),
            },
        ),
        (HandsReq::ShortcutList, HandsReqMirror::ShortcutList),
        (
            HandsReq::BridgeStage {
                op: "reminder_add".into(),
                args: json!({"title": "Milk"}),
                source: Some("chat".into()),
            },
            HandsReqMirror::BridgeStage {
                bridge_op: "reminder_add".into(),
                args: json!({"title": "Milk"}),
                source: Some("chat".into()),
            },
        ),
        (
            HandsReq::BridgeExecute {
                effect_id: "eff-1".into(),
                op: "reminder_add".into(),
                args: json!({"title": "Milk"}),
            },
            HandsReqMirror::BridgeExecute {
                effect_id: "eff-1".into(),
                bridge_op: "reminder_add".into(),
                args: json!({"title": "Milk"}),
            },
        ),
        (
            HandsReq::BridgeReconcile {
                effect_id: "eff-1".into(),
                applied: false,
            },
            HandsReqMirror::BridgeReconcile {
                effect_id: "eff-1".into(),
                applied: false,
            },
        ),
        (
            HandsReq::ShortcutAllow {
                name: "Brief".into(),
                content_sha256: "a".repeat(64),
            },
            HandsReqMirror::ShortcutAllow {
                name: "Brief".into(),
                content_sha256: "a".repeat(64),
            },
        ),
        (
            HandsReq::ShortcutRevoke {
                name: "Brief".into(),
            },
            HandsReqMirror::ShortcutRevoke {
                name: "Brief".into(),
            },
        ),
        (
            HandsReq::ShortcutAllowlist,
            HandsReqMirror::ShortcutAllowlist,
        ),
        (
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: Some("snap-1".into()),
                verb: HandVerb::Press { index: 2 },
            },
            HandsReqMirror::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: Some("snap-1".into()),
                verb: HandVerb::Press { index: 2 },
            },
        ),
        (
            HandsReq::AppAllow {
                bundle_id: "com.apple.TextEdit".into(),
                team_id: "APPLE".into(),
                electron: false,
                allow_browser: false,
            },
            HandsReqMirror::AppAllow {
                bundle_id: "com.apple.TextEdit".into(),
                team_id: "APPLE".into(),
                electron: false,
                allow_browser: false,
            },
        ),
        (
            HandsReq::AppRevoke {
                bundle_id: "com.apple.TextEdit".into(),
            },
            HandsReqMirror::AppRevoke {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (HandsReq::AppAllowlist, HandsReqMirror::AppAllowlist),
        (
            HandsReq::LeaseRequest {
                bundle_id: "com.apple.TextEdit".into(),
                note: Some("format notes".into()),
            },
            HandsReqMirror::LeaseRequest {
                bundle_id: "com.apple.TextEdit".into(),
                note: Some("format notes".into()),
            },
        ),
        (HandsReq::LeaseList, HandsReqMirror::LeaseList),
        (
            HandsReq::LeaseRevoke {
                lease_id: Some("hlease-1".into()),
                session_id: None,
                bundle_id: None,
            },
            HandsReqMirror::LeaseRevoke {
                lease_id: Some("hlease-1".into()),
                session_id: None,
                bundle_id: None,
            },
        ),
        (
            HandsReq::LeaseRevoke {
                lease_id: None,
                session_id: None,
                bundle_id: None,
            },
            HandsReqMirror::LeaseRevoke {
                lease_id: None,
                session_id: None,
                bundle_id: None,
            },
        ),
        (
            HandsReq::LeaseDone {
                bundle_id: "com.apple.TextEdit".into(),
            },
            HandsReqMirror::LeaseDone {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            HandsReq::LeaseAllow {
                card_id: "card-1".into(),
                read_text: true,
            },
            HandsReqMirror::LeaseAllow {
                card_id: "card-1".into(),
                read_text: true,
            },
        ),
        (
            HandsReq::StepAllow {
                card_id: "card-1".into(),
                remember: true,
            },
            HandsReqMirror::StepAllow {
                card_id: "card-1".into(),
                remember: true,
            },
        ),
        (HandsReq::MacApps, HandsReqMirror::MacApps),
        (
            HandsReq::MacAppChange {
                change: forget_rule(),
            },
            HandsReqMirror::MacAppChange {
                change: forget_rule(),
            },
        ),
        (
            HandsReq::MacAppIcon {
                bundle_id: "com.apple.Notes".into(),
            },
            HandsReqMirror::MacAppIcon {
                bundle_id: "com.apple.Notes".into(),
            },
        ),
        (HandsReq::RunningApps, HandsReqMirror::RunningApps),
        (
            HandsReq::CardWait {
                card_id: "card-1".into(),
                wait_ms: Some(30_000),
                left_ms: 45_000,
            },
            HandsReqMirror::CardWait {
                card_id: "card-1".into(),
                wait_ms: Some(30_000),
                left_ms: 45_000,
            },
        ),
        (
            HandsReq::CardWait {
                card_id: "card-1".into(),
                wait_ms: None,
                left_ms: 45_000,
            },
            HandsReqMirror::CardWait {
                card_id: "card-1".into(),
                wait_ms: None,
                left_ms: 45_000,
            },
        ),
        (HandsReq::PaneState, HandsReqMirror::PaneState),
        (HandsReq::Resume, HandsReqMirror::Resume),
        (
            HandsReq::Takeover {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
            HandsReqMirror::Takeover {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            HandsReq::HandBack {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
            HandsReqMirror::HandBack {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            HandsReq::HandoffRequest {
                bundle_id: "com.apple.TextEdit".into(),
                reason: "sign_in".into(),
                note: Some("to read the page".into()),
            },
            HandsReqMirror::HandoffRequest {
                bundle_id: "com.apple.TextEdit".into(),
                reason: "sign_in".into(),
                note: Some("to read the page".into()),
            },
        ),
        (
            HandsReq::SignInPlace {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
            HandsReqMirror::SignInPlace {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            HandsReq::ClearSignInLock {
                bundle_id: "com.apple.TextEdit".into(),
            },
            HandsReqMirror::ClearSignInLock {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            HandsReq::FillRequest {
                bundle_id: "com.example.app".into(),
                snapshot_id: "snap-1".into(),
                index: 4,
                kind: nunchiro_vocab::FillKind::Code,
                note: None,
            },
            HandsReqMirror::FillRequest {
                bundle_id: "com.example.app".into(),
                snapshot_id: "snap-1".into(),
                index: 4,
                kind: nunchiro_vocab::FillKind::Code,
                note: None,
            },
        ),
        (
            HandsReq::FillAllow {
                card_id: "card-1".into(),
                item: "item-1".into(),
            },
            HandsReqMirror::FillAllow {
                card_id: "card-1".into(),
                item: "item-1".into(),
            },
        ),
        (
            HandsReq::SecretSheet {
                session_id: "sess-1".into(),
                bundle_id: "com.example.app".into(),
            },
            HandsReqMirror::SecretSheet {
                session_id: "sess-1".into(),
                bundle_id: "com.example.app".into(),
            },
        ),
        (
            HandsReq::SecretSheetState {
                sheet: "sheet-1".into(),
            },
            HandsReqMirror::SecretSheetState {
                sheet: "sheet-1".into(),
            },
        ),
        (
            HandsReq::CodePanel {
                session_id: "sess-1".into(),
                bundle_id: "com.example.app".into(),
                item: "item-1".into(),
            },
            HandsReqMirror::CodePanel {
                session_id: "sess-1".into(),
                bundle_id: "com.example.app".into(),
                item: "item-1".into(),
            },
        ),
        (
            HandsReq::VaultList { card_id: None },
            HandsReqMirror::VaultList { card_id: None },
        ),
        (
            HandsReq::VaultRemove {
                id: "item-1".into(),
            },
            HandsReqMirror::VaultRemove {
                id: "item-1".into(),
            },
        ),
        (HandsReq::VaultWipe, HandsReqMirror::VaultWipe),
        (
            HandsReq::OwnerStop {
                caller_key: "sess-1".into(),
            },
            HandsReqMirror::OwnerStop {
                caller_key: "sess-1".into(),
            },
        ),
        (
            HandsReq::KillSwitch {
                reason: Some("hotkey".into()),
            },
            HandsReqMirror::KillSwitch {
                reason: Some("hotkey".into()),
            },
        ),
        (
            HandsReq::WitnessShot {
                sha: "a".repeat(64),
            },
            HandsReqMirror::WitnessShot {
                sha: "a".repeat(64),
            },
        ),
        (
            HandsReq::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: Some(42),
            },
            HandsReqMirror::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: Some(42),
            },
        ),
        (
            HandsReq::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: None,
            },
            HandsReqMirror::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: None,
            },
        ),
        (
            HandsReq::LiveStreamStart {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: Some(42),
            },
            HandsReqMirror::LiveStreamStart {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: Some(42),
            },
        ),
        (
            HandsReq::LiveStreamStart {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: None,
            },
            HandsReqMirror::LiveStreamStart {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: None,
            },
        ),
        (
            HandsReq::LiveStreamStop {
                bundle_id: Some("com.apple.TextEdit".into()),
            },
            HandsReqMirror::LiveStreamStop {
                bundle_id: Some("com.apple.TextEdit".into()),
            },
        ),
        (
            HandsReq::LiveStreamStop { bundle_id: None },
            HandsReqMirror::LiveStreamStop { bundle_id: None },
        ),
        (
            HandsReq::LiveFrame {
                bundle_id: Some("com.apple.TextEdit".into()),
            },
            HandsReqMirror::LiveFrame {
                bundle_id: Some("com.apple.TextEdit".into()),
            },
        ),
        (
            HandsReq::LiveFrame { bundle_id: None },
            HandsReqMirror::LiveFrame { bundle_id: None },
        ),
        (
            HandsReq::LiveFramePush {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: "/9j/4AAQ".into(),
                sha256: "b".repeat(64),
                width: 800,
                height: 600,
                seq: 3,
                stopped: false,
            },
            HandsReqMirror::LiveFramePush {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: "/9j/4AAQ".into(),
                sha256: "b".repeat(64),
                width: 800,
                height: 600,
                seq: 3,
                stopped: false,
            },
        ),
        (
            HandsReq::LiveFramePush {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "".into(),
                content_type: "".into(),
                frame_b64: "".into(),
                sha256: "".into(),
                width: 0,
                height: 0,
                seq: 0,
                stopped: true,
            },
            HandsReqMirror::LiveFramePush {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "".into(),
                content_type: "".into(),
                frame_b64: "".into(),
                sha256: "".into(),
                width: 0,
                height: 0,
                seq: 0,
                stopped: true,
            },
        ),
    ];
    for (real, mirror) in req_pairs {
        assert_eq!(to_string(&real).unwrap(), to_string(&mirror).unwrap());
    }

    let reply_pairs = [
        (
            HandsReply::Pong {
                protocol_version: 1,
            },
            HandsReplyMirror::Pong {
                protocol_version: 1,
            },
        ),
        (
            HandsReply::Status {
                available: true,
                helper_version: Some("0.1.0".into()),
                granted_apps: vec!["a".into()],
            },
            HandsReplyMirror::Status {
                available: true,
                helper_version: Some("0.1.0".into()),
                granted_apps: vec!["a".into()],
            },
        ),
        (
            HandsReply::Capabilities {
                protocol_version: 1,
                ops: vec!["hands_ping".into()],
                target: Some("com.apple.TextEdit".into()),
                supported: true,
            },
            HandsReplyMirror::Capabilities {
                protocol_version: 1,
                ops: vec!["hands_ping".into()],
                target: Some("com.apple.TextEdit".into()),
                supported: true,
            },
        ),
        (
            HandsReply::TccCheck {
                warning: true,
                held: vec!["accessibility".into()],
                grants: json!({"accessibility": true}),
            },
            HandsReplyMirror::TccCheck {
                warning: true,
                held: vec!["accessibility".into()],
                grants: json!({"accessibility": true}),
            },
        ),
        (
            HandsReply::HelperJob {
                job: Some(json!({"id": 1})),
            },
            HandsReplyMirror::HelperJob {
                job: Some(json!({"id": 1})),
            },
        ),
        (HandsReply::Ack, HandsReplyMirror::Ack),
        (
            HandsReply::BridgeResult {
                op: "calendar_list".into(),
                data: json!([]),
            },
            HandsReplyMirror::BridgeResult {
                op: "calendar_list".into(),
                data: json!([]),
            },
        ),
        (
            HandsReply::BridgeStaged {
                card_id: "c1".into(),
                effect_id: "e1".into(),
                op: "calendar_create".into(),
                args_hash: "b".repeat(64),
            },
            HandsReplyMirror::BridgeStaged {
                card_id: "c1".into(),
                effect_id: "e1".into(),
                op: "calendar_create".into(),
                args_hash: "b".repeat(64),
            },
        ),
        (
            HandsReply::ShortcutAllowlist {
                entries: vec![json!({"name": "Brief"})],
            },
            HandsReplyMirror::ShortcutAllowlist {
                entries: vec![json!({"name": "Brief"})],
            },
        ),
        (
            HandsReply::VerbResult {
                verb: "apps".into(),
                data: json!({"apps": []}),
            },
            HandsReplyMirror::VerbResult {
                verb: "apps".into(),
                data: json!({"apps": []}),
            },
        ),
        (
            HandsReply::AppAllowlist {
                entries: vec![json!({"bundle_id": "com.apple.TextEdit", "team_id": "APPLE"})],
            },
            HandsReplyMirror::AppAllowlist {
                entries: vec![json!({"bundle_id": "com.apple.TextEdit", "team_id": "APPLE"})],
            },
        ),
        (
            HandsReply::MacApps {
                data: json!({"apps": []}),
            },
            HandsReplyMirror::MacApps {
                data: json!({"apps": []}),
            },
        ),
        (
            HandsReply::LeaseRequested {
                card_id: "card-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
                waiting: "OWNER_ASKED: lease card".into(),
            },
            HandsReplyMirror::LeaseRequested {
                card_id: "card-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
                waiting: "OWNER_ASKED: lease card".into(),
            },
        ),
        (
            HandsReply::LeaseList {
                leases: vec![json!({"lease_id": "hlease-1", "bundle_id": "com.apple.TextEdit"})],
            },
            HandsReplyMirror::LeaseList {
                leases: vec![json!({"lease_id": "hlease-1", "bundle_id": "com.apple.TextEdit"})],
            },
        ),
        (
            HandsReply::PaneState {
                available: true,
                kill_switch_ready: true,
                stopped: false,
                hotkey: "⌃⌥⌘.".into(),
                leases: vec![],
                ax_outline: None,
                latest_witness: None,
                log: vec![],
                takeovers: vec![],
                sign_in_locks: vec![],
            },
            HandsReplyMirror::PaneState {
                available: true,
                kill_switch_ready: true,
                stopped: false,
                hotkey: "⌃⌥⌘.".into(),
                leases: vec![],
                ax_outline: None,
                latest_witness: None,
                log: vec![],
                takeovers: vec![],
                sign_in_locks: vec![],
            },
        ),
        (
            HandsReply::SignInPlace {
                place: nunchiro_vocab::VerifiedPlace {
                    app_name: "Notes".into(),
                    bundle_id: "com.apple.Notes".into(),
                    team_id: "APPLE".into(),
                    signer: Some("Apple".into()),
                    web: Some(nunchiro_vocab::WebPlace::read(
                        Some("https://a.com"),
                        Some("https://a.com"),
                    )),
                },
                moved: false,
                in_control: true,
            },
            HandsReplyMirror::SignInPlace {
                place: nunchiro_vocab::VerifiedPlace {
                    app_name: "Notes".into(),
                    bundle_id: "com.apple.Notes".into(),
                    team_id: "APPLE".into(),
                    signer: Some("Apple".into()),
                    web: Some(nunchiro_vocab::WebPlace::read(
                        Some("https://a.com"),
                        Some("https://a.com"),
                    )),
                },
                moved: false,
                in_control: true,
            },
        ),
        (
            HandsReply::VaultList {
                items: vec![nunchiro_vocab::VaultItem {
                    id: "item-1".into(),
                    label: "Work".into(),
                    app_bundle_id: "com.example.app".into(),
                    team_id: "ABCDE12345".into(),
                    origin: Some("https://a.com".into()),
                    has_password: true,
                    has_totp: true,
                    once: true,
                    created_at_ms: 1,
                    used_at_ms: Some(2),
                }],
            },
            HandsReplyMirror::VaultList {
                items: vec![nunchiro_vocab::VaultItem {
                    id: "item-1".into(),
                    label: "Work".into(),
                    app_bundle_id: "com.example.app".into(),
                    team_id: "ABCDE12345".into(),
                    origin: Some("https://a.com".into()),
                    has_password: true,
                    has_totp: true,
                    once: true,
                    created_at_ms: 1,
                    used_at_ms: Some(2),
                }],
            },
        ),
        (
            HandsReply::SecretSheet {
                sheet: "sheet-1".into(),
                state: "saved".into(),
                item: Some(nunchiro_vocab::VaultItem {
                    id: "item-1".into(),
                    label: "Work".into(),
                    app_bundle_id: "com.example.app".into(),
                    team_id: "ABCDE12345".into(),
                    origin: Some("https://a.com".into()),
                    has_password: true,
                    has_totp: true,
                    once: true,
                    created_at_ms: 1,
                    used_at_ms: Some(2),
                }),
            },
            HandsReplyMirror::SecretSheet {
                sheet: "sheet-1".into(),
                state: "saved".into(),
                item: Some(nunchiro_vocab::VaultItem {
                    id: "item-1".into(),
                    label: "Work".into(),
                    app_bundle_id: "com.example.app".into(),
                    team_id: "ABCDE12345".into(),
                    origin: Some("https://a.com".into()),
                    has_password: true,
                    has_totp: true,
                    once: true,
                    created_at_ms: 1,
                    used_at_ms: Some(2),
                }),
            },
        ),
        (
            HandsReply::SecretSheet {
                sheet: "sheet-1".into(),
                state: "open".into(),
                item: None,
            },
            HandsReplyMirror::SecretSheet {
                sheet: "sheet-1".into(),
                state: "open".into(),
                item: None,
            },
        ),
        (
            HandsReply::KillSwitch {
                leases_ended: 1,
                jobs_aborted: 0,
                cards_retired: 1,
            },
            HandsReplyMirror::KillSwitch {
                leases_ended: 1,
                jobs_aborted: 0,
                cards_retired: 1,
            },
        ),
        (
            HandsReply::WitnessShot {
                png_b64: "iVBORw0KGgo=".into(),
                content_type: "image/png".into(),
            },
            HandsReplyMirror::WitnessShot {
                png_b64: "iVBORw0KGgo=".into(),
                content_type: "image/png".into(),
            },
        ),
        (
            HandsReply::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                png_sha256: "a".repeat(64),
                png_b64: "iVBORw0KGgo=".into(),
                content_type: "image/png".into(),
                width: 800,
                height: 600,
            },
            HandsReplyMirror::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                png_sha256: "a".repeat(64),
                png_b64: "iVBORw0KGgo=".into(),
                content_type: "image/png".into(),
                width: 800,
                height: 600,
            },
        ),
        (
            HandsReply::LiveStreamStatus {
                active: true,
                bundle_id: Some("com.apple.TextEdit".into()),
                window_title: Some("Draft.txt".into()),
                fps: 3.0,
            },
            HandsReplyMirror::LiveStreamStatus {
                active: true,
                bundle_id: Some("com.apple.TextEdit".into()),
                window_title: Some("Draft.txt".into()),
                fps: 3.0,
            },
        ),
        (
            HandsReply::LiveFrame {
                active: true,
                bundle_id: Some("com.apple.TextEdit".into()),
                window_title: Some("Draft.txt".into()),
                content_type: Some("image/jpeg".into()),
                frame_b64: Some("/9j/4AAQ".into()),
                sha256: Some("c".repeat(64)),
                width: 800,
                height: 600,
                seq: 7,
                ts_ms: 1_700_000_000_000,
                fps: 2.5,
                cursor: Some(json!({"x": 120.0, "y": 80.0, "active": true})),
            },
            HandsReplyMirror::LiveFrame {
                active: true,
                bundle_id: Some("com.apple.TextEdit".into()),
                window_title: Some("Draft.txt".into()),
                content_type: Some("image/jpeg".into()),
                frame_b64: Some("/9j/4AAQ".into()),
                sha256: Some("c".repeat(64)),
                width: 800,
                height: 600,
                seq: 7,
                ts_ms: 1_700_000_000_000,
                fps: 2.5,
                cursor: Some(json!({"x": 120.0, "y": 80.0, "active": true})),
            },
        ),
    ];
    for (real, mirror) in reply_pairs {
        assert_eq!(to_string(&real).unwrap(), to_string(&mirror).unwrap());
    }

    let codes = [
        (
            HandsRefusalCode::HelperOffline,
            HandsRefusalCodeMirror::HelperOffline,
        ),
        (
            HandsRefusalCode::LocalOnly,
            HandsRefusalCodeMirror::LocalOnly,
        ),
        (
            HandsRefusalCode::PermissionDenied,
            HandsRefusalCodeMirror::PermissionDenied,
        ),
        (
            HandsRefusalCode::AppNotAllowed,
            HandsRefusalCodeMirror::AppNotAllowed,
        ),
        (
            HandsRefusalCode::UnsupportedOp,
            HandsRefusalCodeMirror::UnsupportedOp,
        ),
        (
            HandsRefusalCode::ReachDenied,
            HandsRefusalCodeMirror::ReachDenied,
        ),
        (
            HandsRefusalCode::ShortcutRevoked,
            HandsRefusalCodeMirror::ShortcutRevoked,
        ),
        (
            HandsRefusalCode::EffectBlocked,
            HandsRefusalCodeMirror::EffectBlocked,
        ),
        (
            HandsRefusalCode::PeerUntrusted,
            HandsRefusalCodeMirror::PeerUntrusted,
        ),
        (
            HandsRefusalCode::AppDenied,
            HandsRefusalCodeMirror::AppDenied,
        ),
        (HandsRefusalCode::Handoff, HandsRefusalCodeMirror::Handoff),
    ];
    for (real, mirror) in codes {
        assert_eq!(to_string(&real).unwrap(), to_string(&mirror).unwrap());
    }
}
