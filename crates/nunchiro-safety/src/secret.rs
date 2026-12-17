//! Whether a saved password or one-time code may go into a field of a Mac app (ADR 0006).
//!
//! The one place that decides it. A `FillPermit` has no public constructor and cannot be copied, so no code reaches the
//! helper's fill without every fact below: the app and the address, the field as it is now, the item's own app and
//! address, the owner's word, and the sign-in lock that was written first.
use crate::hands::{AppIdentity, is_personal_browser};
use crate::step::has_payment_field_hint;
use alloc::string::{String, ToString};
use core::fmt;
use nunchiro_vocab::{FillKind, OriginState, VaultItem, VerifiedPlace};

/// The target field as the helper read it just now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldFacts<'a> {
    /// macOS calls it a secure text field, which shows dots and gives its text to nobody.
    pub secure: bool,
    /// A text field of one line, and not a search field, a text area or a combo box.
    pub single_line: bool,
    pub empty: bool,
    /// All that names it: its title, label, placeholder and identifier.
    pub names: &'a str,
}

/// The owner's word for this one fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// Nobody has asked them yet.
    No,
    /// They clicked on the card for exactly this field.
    Click,
    /// They clicked for another part of this same sign-in a moment ago.
    Attempt,
}

#[derive(Debug, Clone, Copy)]
pub struct FillFacts<'a> {
    pub place: &'a VerifiedPlace,
    pub electron: bool,
    /// The owner let agents use this app although it is a browser.
    pub allow_browser: bool,
    pub field: FieldFacts<'a>,
    pub kind: FillKind,
    /// The item the owner picked. `None` before they did.
    pub item: Option<&'a VaultItem>,
    pub confirm: Confirm,
    /// The sign-in lock of this process is written and every view of the app is gone.
    pub fenced: bool,
}

/// Why nothing may be filled. The first ones hold whatever the owner clicks; the last two only say what is missing yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRefusal {
    Browser,
    /// A web page in an app that is not built with Electron: such a page can drop what accessibility puts into a field.
    EmbeddedPage,
    Address(OriginState),
    NotSecure,
    /// A code field without dots that could be something else: a search, a chat, or one with text in it.
    NotACodeField,
    OtherItem,
    NotConfirmed,
    NotFenced,
}

impl FillRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Browser => "browser_by_hand",
            Self::EmbeddedPage => "embedded_page_by_hand",
            Self::Address(OriginState::Http) => "address_not_encrypted",
            Self::Address(OriginState::FrameOriginMismatch) => "frame_origin_mismatch",
            Self::Address(_) => "address_unread",
            Self::NotSecure => "not_a_secure_field",
            Self::NotACodeField => "not_a_code_field",
            Self::OtherItem => "item_of_another_place",
            Self::NotConfirmed => "not_confirmed",
            Self::NotFenced => "not_fenced",
        }
    }
}

impl fmt::Display for FillRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Browser => "the owner signs in to a browser by hand",
            Self::EmbeddedPage => "the owner signs in to a web page inside this app by hand",
            Self::Address(OriginState::Http) => "this page has no encryption",
            Self::Address(OriginState::FrameOriginMismatch) => {
                "this form comes from another address than the page around it"
            }
            Self::Address(_) => "the address of this page could not be read",
            Self::NotSecure => "this is not a password field",
            Self::NotACodeField => "this field is not an empty one-line field for a code",
            Self::OtherItem => "this sign-in was saved for another app or address",
            Self::NotConfirmed => "the owner has not confirmed it",
            Self::NotFenced => "the app is not locked for agents yet",
        })
    }
}

/// Lets one item's one part go into one field of one place.
#[must_use = "a FillPermit must be consumed by the fill it allows"]
#[derive(Debug, PartialEq, Eq)]
pub struct FillPermit {
    item: String,
    origin: Option<String>,
    kind: FillKind,
    plain: bool,
}

impl FillPermit {
    pub fn item(&self) -> &str {
        &self.item
    }

    /// The address the page must still have when the helper writes. `None`: a screen of the app itself.
    pub fn origin(&self) -> Option<&str> {
        self.origin.as_deref()
    }

    pub const fn kind(&self) -> FillKind {
        self.kind
    }

    /// The owner clicked for a field that shows what is in it.
    pub const fn plain(&self) -> bool {
        self.plain
    }
}

/// Words of a field that takes free text. A code put there could be sent to somebody.
const FREE_TEXT: &[&str] = &[
    "search",
    "find",
    "comment",
    "chat",
    "message",
    "reply",
    "subject",
    "note",
    "post",
    "title",
    "검색",
    "댓글",
    "채팅",
    "메시지",
    "답장",
    "제목",
    "메모",
    "検索",
    "コメント",
    "チャット",
    "メッセージ",
    "返信",
    "件名",
    "メモ",
    "搜索",
    "搜尋",
    "评论",
    "評論",
    "聊天",
    "消息",
    "訊息",
    "回复",
    "回覆",
    "suche",
    "kommentar",
    "nachricht",
    "antwort",
    "betreff",
    "recherche",
    "commentaire",
    "répondre",
    "objet",
    "buscar",
    "comentario",
    "mensaje",
    "responder",
    "asunto",
];

fn takes_free_text(names: &str) -> bool {
    let names = names.to_lowercase();
    FREE_TEXT.iter().any(|word| names.contains(word))
}

/// The address an item must have been saved for to be good at `place`. `Err`: no item is good there.
fn origin_of(place: &VerifiedPlace, electron: bool) -> Result<Option<&str>, FillRefusal> {
    let Some(web) = &place.web else {
        return if electron {
            // An Electron window is a page. One without an address was not read to its end.
            Err(FillRefusal::Address(OriginState::Unread))
        } else {
            Ok(None)
        };
    };
    if !electron {
        return Err(FillRefusal::EmbeddedPage);
    }
    match (&web.site, web.state) {
        (Some(site), OriginState::Ok)
            if web.outer.is_none() && site.origin.starts_with("https://") =>
        {
            Ok(Some(&site.origin))
        }
        (_, OriginState::Ok) => Err(FillRefusal::Address(OriginState::Unread)),
        (_, state) => Err(FillRefusal::Address(state)),
    }
}

/// Whether the field can take this part at all.
fn check_field(field: &FieldFacts<'_>, kind: FillKind) -> Result<(), FillRefusal> {
    if field.secure {
        return Ok(());
    }
    if kind == FillKind::Password {
        return Err(FillRefusal::NotSecure);
    }
    let code_field = field.single_line
        && field.empty
        && !takes_free_text(field.names)
        && !has_payment_field_hint(field.names);
    if code_field {
        Ok(())
    } else {
        Err(FillRefusal::NotACodeField)
    }
}

pub fn decide_fill(facts: &FillFacts<'_>) -> Result<FillPermit, FillRefusal> {
    let place = facts.place;
    let browser = is_personal_browser(&AppIdentity {
        bundle_id: Some(&place.bundle_id),
        team_id: Some(&place.team_id),
        app_name: Some(&place.app_name),
        ..AppIdentity::default()
    });
    if browser || facts.allow_browser {
        return Err(FillRefusal::Browser);
    }
    let origin = origin_of(place, facts.electron)?;
    check_field(&facts.field, facts.kind)?;
    let plain = !facts.field.secure;
    let confirmed = match facts.confirm {
        Confirm::Click => true,
        // A field that shows its text gets nothing without a click of its own.
        Confirm::Attempt => !plain,
        Confirm::No => false,
    };
    let Some(item) = facts.item.filter(|_| confirmed) else {
        return Err(FillRefusal::NotConfirmed);
    };
    let holds = match facts.kind {
        FillKind::Password => item.has_password,
        FillKind::Code => item.has_totp,
    };
    let same_place = item.app_bundle_id.eq_ignore_ascii_case(&place.bundle_id)
        && item.team_id == place.team_id
        && item.origin.as_deref() == origin;
    if !holds || !same_place {
        return Err(FillRefusal::OtherItem);
    }
    if !facts.fenced {
        return Err(FillRefusal::NotFenced);
    }
    Ok(FillPermit {
        item: item.id.clone(),
        origin: origin.map(ToString::to_string),
        kind: facts.kind,
        plain,
    })
}
