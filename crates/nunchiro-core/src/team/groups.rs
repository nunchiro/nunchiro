//! What the user changed about groups, in `team/groups.json`: the names shown for the six built-in ones, the own groups, and
//! the group of each bot that was moved since it was made. `group.json` of a bot (`team::group`) stays its first group and no
//! change writes it, so a bot of a removed own group is in its first one again. Each change is one atomic write on the
//! `rev` that the window read. A file that this build cannot read is never written over.
use super::{Bot, CHANGE, Team, group, mask_secrets};
use crate::store;
use crate::templates::TemplateGroup;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::{io, path::Path};

const FILE: &str = "groups.json";
const OWN_MAX: usize = 24;
const NAME_MAX: usize = 40;
const BUILT_IN: [(&str, TemplateGroup); 6] = [
    ("work", TemplateGroup::Work),
    ("code", TemplateGroup::Code),
    ("content", TemplateGroup::Content),
    ("research", TemplateGroup::Research),
    ("life", TemplateGroup::Life),
    ("money", TemplateGroup::Money),
];

fn built_in(id: &str) -> Option<TemplateGroup> {
    (BUILT_IN.iter()).find_map(|(word, g)| (*word == id).then_some(*g))
}
fn id_of(group: TemplateGroup) -> &'static str {
    (BUILT_IN.iter())
        .find_map(|(word, g)| (*g == group).then_some(*word))
        .unwrap_or("work")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OwnGroup {
    pub id: String,
    pub name: String,
}

/// An own group as the window saves it; a new one has no id yet.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnEdit {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    v: u32,
    rev: u64,
    names: BTreeMap<String, String>,
    own: Vec<OwnGroup>,
    bots: BTreeMap<String, String>,
    /// The bots whose group was changed here. One stays in it when its own group is removed and it leaves `bots`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    moved: BTreeSet<String>,
}

impl Stored {
    /// A bot of an own group that is gone is in its first group again.
    fn drop_gone(&mut self) {
        (self.bots).retain(|_, g| built_in(g).is_some() || self.own.iter().any(|o| o.id == *g));
    }
}

/// The groups as the window draws them. A bot that is not in `bots` has none and shows in Work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct GroupChoices {
    pub rev: u64,
    /// The changed names, by built-in group.
    pub names: BTreeMap<String, String>,
    pub own: Vec<OwnGroup>,
    /// The group of each bot now: a built-in one or the id of an own one.
    pub bots: BTreeMap<String, String>,
    /// The first group of each bot that is in an own group now: it goes back there when that group is removed. One without a
    /// first group is not here and shows in Work.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub first: BTreeMap<String, String>,
    /// The name of the own group that an imported bot had on its earlier Mac, until its group is changed here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub came_from: BTreeMap<String, String>,
    /// The file cannot be read: no name, no own group, and no change.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

/// Every kind of space is one ordinary space, and none stays at the ends.
fn one_space(name: &str) -> String {
    let space = |c: char| c == '\t' || (c.is_whitespace() && crate::delivery::shown(c));
    let words = name.trim().split(space).filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(" ")
}
fn same(name: &str) -> String {
    one_space(name).to_lowercase()
}
fn has_secret(name: &str) -> bool {
    mask_secrets(name).0 != name
}

/// The one rule for a name that comes in, at a save and at an import: the name as it is stored, or why not. No export has
/// to change such a name.
pub(crate) fn clean_name(name: &str) -> Result<String, String> {
    let name = one_space(name);
    if !valid_name(&name) || !name.chars().any(crate::delivery::visible_non_space) {
        return Err(format!(
            "a group name is one line of 1 to {NAME_MAX} visible characters"
        ));
    }
    if has_secret(&name) {
        return Err("Choose a name without a password or key.".into());
    }
    Ok(name)
}

/// What a stored file may hold: a name that can be drawn on one line. A stricter rule here would lose every group of a file.
pub(super) fn valid_name(name: &str) -> bool {
    name.trim() == name
        && (1..=NAME_MAX).contains(&name.chars().count())
        && !(name.chars()).any(|c| {
            c.is_control() || crate::board::rights::hidden(c) || !crate::delivery::shown(c)
        })
}

fn check(s: &Stored) -> Result<(), String> {
    if s.own.len() > OWN_MAX {
        return Err(format!("too many own groups (limit {OWN_MAX})"));
    }
    if s.names.keys().any(|id| built_in(id).is_none()) {
        return Err("unknown group".into());
    }
    if !(s.names.values())
        .chain(s.own.iter().map(|g| &g.name))
        .all(|n| valid_name(n))
    {
        return unread(); // `clean_name` refused it before, so only a file holds one
    }
    let ids: BTreeSet<_> = s.own.iter().map(|g| g.id.as_str()).collect();
    if ids.len() != s.own.len() || ids.iter().any(|id| !id.starts_with("g-")) {
        return Err("unknown group".into());
    }
    let shown = BUILT_IN
        .iter()
        .map(|(id, _)| s.names.get(*id).map_or(*id, String::as_str));
    let mut seen = BTreeSet::new();
    if !(shown.chain(s.own.iter().map(|g| g.name.as_str()))).all(|n| seen.insert(same(n))) {
        return Err("two groups have the same name".into());
    }
    if !(s.bots.values()).all(|g| built_in(g).is_some() || ids.contains(g.as_str())) {
        return Err("unknown group".into());
    }
    Ok(())
}

fn unread<T>() -> Result<T, String> {
    Err("the own groups cannot be read".into())
}
fn load(home: &Path) -> Result<Stored, String> {
    match store::read_regular(&home.join("team").join(FILE)) {
        Ok(bytes) => {
            let read: Option<Stored> = group::strict(&bytes);
            match read.filter(|s| s.v == 1 && check(s).is_ok()) {
                Some(s) => Ok(s),
                None => unread(),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(_) => unread(),
    }
}

/// Every change goes through here. `rev` is what the window read.
fn change(
    home: &Path,
    rev: u64,
    edit: impl FnOnce(&mut Stored) -> Result<(), String>,
) -> Result<(), String> {
    let _one = (CHANGE.lock()).map_err(|_| "team store unavailable".to_string())?;
    let was = load(home)?;
    if rev != was.rev {
        return Err("The groups changed. Look again.".into());
    }
    let mut next = was.clone();
    edit(&mut next)?;
    if next == was {
        return Ok(());
    }
    let team = Team::open(home);
    let live: BTreeSet<String> = team.list()?.into_iter().map(|t| t.id).collect();
    next.bots.retain(|id, _| live.contains(id));
    next.moved.retain(|id| live.contains(id));
    check(&next)?;
    (next.v, next.rev) = (1, was.rev + 1);
    let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
    store::private_dir(&team.dir)?;
    // A write can fail after the file took its place (the folder was not synced): what stands there decides.
    store::atomic_write(&team.dir.join(FILE), &bytes).or_else(|e| match load(home) {
        Ok(now) if now == next => Ok(()),
        _ => Err(e),
    })
}

/// The whole edit of the window: every changed name and every own group. One that is missing is removed.
pub(super) fn save(
    home: &Path,
    rev: u64,
    names: BTreeMap<String, String>,
    own: Vec<OwnEdit>,
) -> Result<(), String> {
    change(home, rev, |s| {
        s.names = (names.into_iter())
            .filter(|(_, name)| !one_space(name).is_empty())
            .map(|(id, name)| clean_name(&name).map(|name| (id, name)))
            .collect::<Result<_, _>>()?;
        let had = std::mem::take(&mut s.own);
        for g in own {
            let id = match g.id {
                Some(id) if had.iter().any(|h| h.id == id) => id,
                Some(_) => return Err("unknown group".into()),
                None => format!("g-{}", store::new_id()?),
            };
            let name = clean_name(&g.name)?;
            s.own.push(OwnGroup { id, name });
        }
        s.drop_gone();
        Ok(())
    })
}

/// The group of one bot from now on: a built-in one or an own one.
pub(super) fn set(home: &Path, rev: u64, bot: &str, group: &str) -> Result<(), String> {
    change(home, rev, |s| {
        if !Team::open(home).list()?.iter().any(|t| t.id == bot) {
            return Err(format!("no teammate {bot}"));
        }
        s.bots.insert(bot.into(), group.into());
        s.moved.insert(bot.into());
        Ok(())
    })
}

pub(super) fn choices(home: &Path, bots: &[Bot]) -> GroupChoices {
    let first = group::read_all(home, bots);
    let mut bots_now: BTreeMap<_, _> = (first.iter())
        .map(|(id, f)| (id.clone(), id_of(f.group).to_string()))
        .collect();
    let Ok(s) = load(home) else {
        return GroupChoices {
            bots: bots_now,
            unread: true,
            ..Default::default()
        };
    };
    let in_own = (s.bots.iter())
        .filter(|(_, g)| built_in(g).is_none())
        .filter_map(|(id, _)| Some((id.clone(), bots_now.get(id)?.clone())))
        .collect();
    let came_from = (first.into_iter())
        .filter(|(id, _)| !s.moved.contains(id))
        .filter_map(|(id, f)| Some((id, f.own?)))
        .collect();
    bots_now.extend((s.bots.into_iter()).filter(|(id, _)| bots.iter().any(|b| b.id == *id)));
    GroupChoices {
        rev: s.rev,
        names: s.names,
        own: s.own,
        bots: bots_now,
        first: in_own,
        came_from,
        unread: false,
    }
}

/// What an export says about a bot: its built-in group, and the name of its own one.
pub(crate) fn exported(home: &Path, bot: &str) -> (Option<TemplateGroup>, Option<String>) {
    let bots: Vec<Bot> = (Team::open(home).bots().unwrap_or_default().into_iter())
        .filter(|b| b.id == bot)
        .collect();
    let first = (group::read_all(home, &bots).remove(bot)).map(|f| f.group);
    let Ok(mut s) = load(home) else {
        return (first, None);
    };
    match s.bots.remove(bot) {
        Some(g) if built_in(&g).is_some() => (built_in(&g), None),
        Some(g) => {
            let own = s.own.into_iter().find(|o| o.id == g);
            // As the window shows it when that group is gone: a bot without a first one is in Work.
            let first = first.unwrap_or(TemplateGroup::Work);
            (Some(first), own.and_then(|o| clean_name(&o.name).ok()))
        }
        None => (first, None),
    }
}

/// For the export of a whole home, which masks each text: a name that it would change is left out, an own group with it, so
/// the new home can read the rest. Gives back how many.
pub(crate) fn leave_out_secrets(rel: &str, file: &mut Value) -> usize {
    if rel.starts_with("team/") && rel.ends_with("/group.json") {
        let own = file["own"].as_str().is_some_and(has_secret);
        let first = file.as_object_mut().filter(|_| own);
        return first.and_then(|f| f.remove("own")).map_or(0, |_| 1);
    }
    let stored = (rel == "team/groups.json").then(|| Stored::deserialize(&*file).ok());
    let Some(mut s) = stored.flatten() else {
        return 0;
    };
    let had = s.names.len() + s.own.len();
    s.names.retain(|_, name| !has_secret(name));
    s.own.retain(|g| !has_secret(&g.name));
    let secrets = had - s.names.len() - s.own.len();
    if secrets == 0 {
        return 0;
    }
    // A built-in group that shows its own name again takes it from another group, which can free the next one.
    loop {
        let renamed: BTreeSet<_> = s.names.keys().cloned().collect();
        let free = |name: &str| built_in(&same(name)).is_none_or(|g| renamed.contains(id_of(g)));
        s.names.retain(|_, name| free(name));
        s.own.retain(|g| free(&g.name));
        if s.names.len() == renamed.len() {
            break;
        }
    }
    s.drop_gone();
    *file = serde_json::json!(s);
    secrets
}

/// The first group of a bot that is being made, and the own group it came from, by name: an import makes no group and puts
/// the bot into none.
pub(crate) fn first(
    home: &Path,
    bot: &str,
    first: TemplateGroup,
    came_from: Option<String>,
) -> Result<(), String> {
    let team = home.join("team");
    store::private_dir(&team)?;
    store::private_dir(&team.join(bot))?;
    group::save(&team.join(bot), first, came_from)
}
