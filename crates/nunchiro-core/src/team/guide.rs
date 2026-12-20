//! The coordinator's guide lines that hold in every place: how its Reviewer is picked (with the place's rules,
//! `ledger::rule_sentences`). One writer per task is in its brief and, with its four checks, in the team guide.

/// The place's "Reviewer from another model family" in words.
pub(crate) fn reviewer_family(on: bool) -> &'static str {
    if on {
        "The Reviewer the core starts runs on another model family than the task's writer when one is signed in and already trusted in the folder, else staffing stops until you sign in to a second provider or turn off cross-family review; a writer never reviews its own task."
    } else {
        "The Reviewer the core starts runs on the Reviewer role's own agent; a writer never reviews its own task."
    }
}
