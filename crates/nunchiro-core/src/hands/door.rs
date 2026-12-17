//! The door a session comes through to use Mac apps, and which apps stay shut behind it.
use nunchiro_wire::HandsRefusalCode;

/// How a session may use Hands. The server works it out for every request, so a Reach the owner takes away counts at
/// once, and nothing of it is written to the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandsDoor {
    #[default]
    Closed,
    /// `hands` Reach, of the chat itself or of its bot.
    ByReach { private: bool },
    /// A plain chat on this Mac. The owner's card is its only permission: it asks for a lease and acts under one.
    ByOwnerCard,
}

impl HandsDoor {
    /// What stays shut whatever the owner's list says. Private data and a browser with the owner's logins never meet in
    /// one caller, and a caller without `private` Reach does not read by Hands what the Layer 1 bridges refuse it.
    pub fn check_app(self, bundle_id: &str, allow_browser: bool) -> Result<(), String> {
        let Self::ByReach { private } = self else {
            return Ok(());
        };
        if private && allow_browser {
            return Err(HandsRefusalCode::ReachDenied
                .format("a chat with private Reach may not use a web browser through Hands"));
        }
        if !private && nunchiro_safety::holds_personal_data(bundle_id) {
            return Err(HandsRefusalCode::ReachDenied
                .format("this app holds personal data, so it needs `private` Reach"));
        }
        Ok(())
    }
}
