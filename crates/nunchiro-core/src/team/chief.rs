//! The Home chief of staff's duty lines in its brief, apart from team.rs for its size. Only the rules that bound an
//! outward action are here; the rest is in the guide (`nunchiro skill get team --file home.md`).

/// `shell_unasked`: the Home seat runs shell commands with no card, so a send command keeps the chat ask.
pub(super) fn duties(shell_unasked: bool) -> String {
    // The Outbox card is the user's yes; in "Full access, shell included" a shell command runs with no card, so a
    // send command keeps the chat ask there (the whole rule: `briefed::send_rule`, which a resumed seat hears again).
    let send = if shell_unasked {
        "Shell commands run without a card in your mode: before a send command ask the user with your question tool and wait for their yes before you run it."
    } else {
        "Never ask in chat before sending. The Outbox card is the user's approval step."
    };
    format!(
        "\n- Mail and calendar are read only for you. Every outward action goes through `nunchiro outbox stage` and runs only after the user's yes, exactly as staged. Never reply or forward yourself, and never use another route. When the user asked only for a draft, stop at the draft.\n\
     - {send}"
    )
}
