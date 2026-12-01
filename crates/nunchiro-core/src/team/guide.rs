//! The coordinator's guide lines that hold in every place: one writer per task (its own line of a coordinator's brief,
//! after the place's rules), and how its Reviewer is picked (with the place's rules, `ledger::rule_sentences`).

/// One writer per task; four checks before work is split among parallel writers. Read-only seats run freely.
pub(crate) const ONE_WRITER: &str = "One writer per task. Before you split work among parallel writers, check all four: \
the parts are independent, each part has its own tests, the parts touch different files, and no part needs another's \
result; otherwise keep one writer. Read-only scouts, reviewers and verifiers may run in parallel freely.";

/// The place's "Reviewer from another model family" in words.
pub(crate) fn reviewer_family(on: bool) -> &'static str {
    if on {
        "The Reviewer the core starts runs on another model family than the task's writer when one is signed in and already trusted in the folder, else a fresh session of the same family; a writer never reviews its own task."
    } else {
        "The Reviewer the core starts runs on the Reviewer role's own agent; a writer never reviews its own task."
    }
}
