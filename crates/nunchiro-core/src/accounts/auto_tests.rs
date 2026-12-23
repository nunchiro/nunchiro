//! The registry's state and the row facts behind the list "Auto may use".
use super::super::{NAME, SignedIn};
use super::*;
use crate::store;
use serde_json::json;
use std::{fs, path::PathBuf};

const TWO: &str = "version = 1\n[[accounts]]\nagent = \"codex\"\nid = \"abc\"\nlabel = \"two\"\n";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("na-{name}-{}", store::new_id().unwrap()));
    fs::create_dir_all(dir.join("accounts/codex/abc")).unwrap();
    fs::canonicalize(dir).unwrap()
}

#[test]
fn the_registry_is_whole_unless_it_was_set_aside_or_cannot_be_read() {
    let home = scratch("whole");
    let registry = home.join(NAME);
    assert_eq!(whole_registry(&home), Some(vec![]), "no file: no account");
    fs::write(&registry, "version = ").unwrap();
    assert_eq!(whole_registry(&home), None);
    // Another version: set aside by this read, and still incomplete at the next one.
    fs::write(&registry, "version = 9\n").unwrap();
    assert_eq!(whole_registry(&home), None);
    assert!(!registry.exists());
    assert_eq!(whole_registry(&home), None);
    // A good file beside the old set-aside one.
    fs::write(&registry, TWO).unwrap();
    assert_eq!(
        whole_registry(&home),
        Some(vec![(Agent::Codex, "abc".to_string())])
    );
}

#[test]
fn a_row_says_how_it_pays_and_whether_its_folder_can_be_read() {
    let home = scratch("rows");
    fs::write(home.join(NAME), TWO).unwrap();
    let stored = json!({"features": {"accounts.metered": ["codex:abc"]}});
    fs::write(home.join("settings.json"), stored.to_string()).unwrap();
    // Without the list's own status checks: they run the installed agents.
    let row = || {
        let own = |agent| super::super::own_row(&home, agent, SignedIn::Unknown, None);
        let mut added = own(Agent::Codex);
        added.id = "abc".into();
        added.folder = home.join("accounts/codex/abc");
        added.default = false;
        let mut rows = [own(Agent::Claude), own(Agent::Codex), added];
        describe(&home, &mut rows);
        assert!(rows.iter().all(|r| r.billing.is_some()));
        assert!(!rows[0].folder_unreadable && !rows[1].folder_unreadable);
        let [_, _, added] = rows;
        added
    };
    assert_eq!(row().billing, Some(nunchiro_vocab::Billing::Metered));
    assert!(!row().folder_unreadable);
    fs::remove_dir(home.join("accounts/codex/abc")).unwrap();
    assert!(row().folder_unreadable);
}

#[test]
fn only_an_entry_that_has_its_account_counts_as_on() {
    let home = scratch("on");
    let off = |list: Value| nothing_on(&home, &BTreeMap::from([("accounts.auto".into(), list)]));
    fs::write(home.join(NAME), TWO).unwrap();
    assert!(!nothing_on(&home, &BTreeMap::new()), "the defaults");
    assert!(!off(json!(["codex:abc"])));
    assert!(!off(json!(["claude:own"])));
    for list in [
        json!([]),
        json!("broken"),
        json!(["claude:abc", "codex:gone", "openrouter", "acp:antigravity"]),
    ] {
        assert!(off(list.clone()), "{list}");
    }
    // Not every account is known: the entry may have its account, so the refusal is not "everything is off".
    fs::write(home.join(NAME), "version = ").unwrap();
    assert!(!off(json!(["codex:gone"])));
}

#[test]
fn the_accounts_reply_says_when_the_stored_list_cannot_be_read() {
    let home = scratch("reply");
    let said = |list: Value| {
        let stored = json!({"features": {"accounts.auto": list}});
        fs::write(home.join("settings.json"), stored.to_string()).unwrap();
        let reply = super::super::probe_reply(&home, crate::api::Request::AccountList).unwrap();
        serde_json::to_value(reply).unwrap()["auto_unreadable"] == true
    };
    for bad in [
        json!("broken"),
        json!(["acp:BAD"]),
        json!(["acp:two words"]),
        json!(["claude:own", "claude:own"]),
        json!([1]),
    ] {
        assert!(said(bad.clone()), "{bad}");
    }
    for good in [
        json!(null),
        json!([]),
        json!(["claude:own", "acp:antigravity", "openrouter"]),
    ] {
        assert!(!said(good.clone()), "{good}");
    }
}
