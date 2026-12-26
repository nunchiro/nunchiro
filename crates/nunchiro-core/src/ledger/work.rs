//! The kind of work on a task: the words, and who may set which.
use super::{Diff, Place, Task, TaskAsk, Who, changed, under};
use serde::{Deserialize, Serialize};

pub const KINDS: [(&str, &str); 13] = [
    ("code", "build or refactor code"),
    ("small", "a clear small fix, or tests"),
    ("review", "review code that another agent wrote"),
    (
        "security",
        "build or change something that protects data, access or secrets",
    ),
    ("security_review", "review a security change"),
    ("screens", "design or build screens"),
    ("web", "a small fix on a web page"),
    ("writing", "documents, guides and other text"),
    ("research", "research, or work through long documents"),
    ("read", "read and summarize"),
    ("stuck", "a problem that an earlier attempt did not solve"),
    ("apps", "use apps or the browser"),
    ("other", "none of these"),
];

/// `Task.work`. `Task.kind` is another thing: the files that the task touched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Work {
    /// Text, not an enum: a word of a newer app must survive a write of this one.
    pub row: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_owner: bool,
}

/// What a request says about the kind (`ItemParams.work`). No word: a program older than the field, or the core itself. An empty word: a
/// present program that got none.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Named<'a> {
    pub word: Option<&'a str>,
    pub owner: bool,
}

fn list() -> String {
    let line = |(kind, means): &(&str, &str)| format!("\n  {kind}: {means}");
    KINDS.iter().map(line).collect()
}

pub(crate) fn check(word: &str) -> Result<(), String> {
    if KINDS.iter().any(|(kind, _)| *kind == word) {
        return Ok(());
    }
    Err(format!(
        "no kind of work \"{word}\"; the kinds are:{}",
        list()
    ))
}

impl Work {
    fn is_security(&self) -> bool {
        self.row.starts_with("security")
    }

    /// Up to security is free. Down from it, and away from the user's own word, is the user's alone: an agent can be
    /// talked into a harmless word by a page that it read. `above` is the kind of the parent now.
    pub(super) fn change(
        from: Option<&Self>,
        word: &str,
        owner: bool,
        above: Option<&Self>,
    ) -> Result<Self, String> {
        check(word)?;
        let to = Self {
            row: word.into(),
            by_owner: owner,
        };
        if owner {
            return Ok(to);
        }
        if let Some(from) = from {
            if from.row == to.row {
                return Ok(from.clone());
            }
            let secure = from.is_security();
            if secure && !to.is_security() || from.by_owner && (secure || !to.is_security()) {
                return Err(format!(
                    "the kind of work is {}: only the user may change it to {word}",
                    from.row
                ));
            }
        }
        // Who named the parent's kind does not count: a review of the user's security work is a child too.
        if let Some(above) = above.filter(|a| a.is_security() && !to.is_security()) {
            return Err(format!(
                "the task above is {} work: only the user may name this one {word}",
                above.row
            ));
        }
        Ok(to)
    }
}

/// The change touches a path of `review_paths`. A change that cannot be read counts as one that does.
pub(crate) fn touches_protected(task: &Task, place: &Place) -> bool {
    if place.review_paths.is_empty() {
        return false;
    }
    let seen = task.protected_seen.as_ref();
    if seen.is_some_and(|seen| !seen.files.is_empty()) {
        return true;
    }
    // Work in the project folder itself has no branch to compare.
    if task.worktrees.is_empty() {
        return task.checkout_base.is_some();
    }
    match changed(task, None) {
        Diff::Known { files } => files.iter().any(|f| under(&f.path, &place.review_paths)),
        Diff::Unknown => true,
    }
}

impl Who {
    pub(super) fn work<'a>(&self, ask: &'a TaskAsk) -> Named<'a> {
        Named {
            word: ask.item.as_ref().and_then(|item| item.work.as_deref()),
            owner: self.session.is_none(),
        }
    }
}

impl Named<'_> {
    /// The kind of a new task under `parent`, whose kind it takes when it names none.
    pub(crate) fn for_new(self, parent: Option<&Work>) -> Result<Option<Work>, String> {
        let Some(word) = self.word.filter(|word| !word.is_empty()) else {
            if parent.is_none() && self.word.is_some() && !self.owner {
                return Err(format!(
                    "work_needed: name the kind of work with --work <kind> (in a fanout plan: work = \"<kind>\"); the kinds are:{}",
                    list()
                ));
            }
            // The user named the parent's kind, not this one.
            return Ok(parent.map(|p| Work {
                by_owner: false,
                ..p.clone()
            }));
        };
        Work::change(None, word, self.owner, parent).map(Some)
    }

    /// Sets the kind on a task that the same outcome names again; says whether it changed. Without a word the task stays
    /// as it is, also one without a kind: nothing is made.
    pub(super) fn again(self, task: &mut Task, parent: Option<&Work>) -> Result<bool, String> {
        let Some(word) = self.word.filter(|word| !word.is_empty()) else {
            return Ok(false);
        };
        let work = Work::change(task.work.as_ref(), word, self.owner, parent).map(Some)?;
        let changed = task.work != work;
        task.work = work;
        Ok(changed)
    }
}

pub(super) fn of(tasks: &[Task], id: Option<&str>) -> Option<Work> {
    tasks
        .iter()
        .find(|t| Some(t.id.as_str()) == id)?
        .work
        .clone()
}
