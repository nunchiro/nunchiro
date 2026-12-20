use super::*;
use crate::accounts::billing;

// A sign-in on an account that is already there may sign in another account: what the last status check said about
// its billing is dropped when the attempt starts, so a failed or unanswered check cannot leave it a plan.
#[test]
fn a_new_sign_in_on_an_added_account_forgets_its_billing() {
    let home = std::env::temp_dir().join(format!("ns-signin-again-{}", store::new_id().unwrap()));
    let id = "again1234";
    fs::create_dir_all(home.join("accounts/claude").join(id)).unwrap();
    let home = fs::canonicalize(&home).unwrap();
    fs::write(
        home.join("accounts.toml"),
        format!(
            "version = 1\n[[accounts]]\nagent = \"claude\"\nid = \"{id}\"\nlabel = \"Again\"\n"
        ),
    )
    .unwrap();
    let folder = home.join("accounts/claude").join(id);
    let method = billing::SignIn::Subscription;
    billing::record(Agent::Claude, id.into(), SignedIn::Yes, method);
    // An account in use starts no sign-in: its answer stays.
    start(&home, Agent::Claude, "", Some(id), |_| true).unwrap_err();
    assert_eq!(billing::sign_in_of(Agent::Claude, id), method);
    REFUSE_SPAWN.set(true);
    let err = start(&home, Agent::Claude, "", Some(id), |_| false).unwrap_err();
    assert!(err.starts_with("could not start the sign-in"), "{err}");
    assert_eq!(
        billing::sign_in_of(Agent::Claude, id),
        billing::SignIn::Unknown
    );
    let none = std::collections::BTreeMap::new();
    assert_ne!(
        billing::of(&none, Agent::Claude, id, Some(&folder), None),
        nunchiro_vocab::Billing::Plan
    );
    fs::remove_dir_all(home).unwrap();
}
