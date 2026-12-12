//! SET-2: typed refusal codes carried over `Response = Result<Reply, String>` via exact `<code>: <message>` prefixes.
use serde::{Deserialize, Serialize};

/// The typed remote/delegation refusal codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RefusalCode {
    Offline,
    UnsupportedVersion,
    ProjectNotAllowed,
    ApprovalRequired,
    CapacityFull,
    ReadOnlyLink,
    LocalOnly,
    NoReadyMachine,
    NeedsUnmet,
    StartOutcomeUnknown,
}

impl RefusalCode {
    pub const ALL: [Self; 10] = [
        Self::Offline,
        Self::UnsupportedVersion,
        Self::ProjectNotAllowed,
        Self::ApprovalRequired,
        Self::CapacityFull,
        Self::ReadOnlyLink,
        Self::LocalOnly,
        Self::NoReadyMachine,
        Self::NeedsUnmet,
        Self::StartOutcomeUnknown,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::UnsupportedVersion => "unsupported_version",
            Self::ProjectNotAllowed => "project_not_allowed",
            Self::ApprovalRequired => "approval_required",
            Self::CapacityFull => "capacity_full",
            Self::ReadOnlyLink => "read_only_link",
            Self::LocalOnly => "local_only",
            Self::NoReadyMachine => "no_ready_machine",
            Self::NeedsUnmet => "needs_unmet",
            Self::StartOutcomeUnknown => "start_outcome_unknown",
        }
    }

    /// Format a refusal message with an exact `<code>: ` prefix (idempotent if already prefixed).
    pub fn format(self, message: &str) -> String {
        let prefix = format!("{}: ", self.as_str());
        if message.starts_with(&prefix) {
            message.to_string()
        } else {
            format!("{prefix}{message}")
        }
    }

    /// Parse an exact leading `<code>: ` prefix. Never scrapes English prose.
    pub fn parse(err: &str) -> Option<Self> {
        for code in Self::ALL {
            let prefix = code.as_str();
            if err.starts_with(prefix) && err[prefix.len()..].starts_with(": ") {
                return Some(code);
            }
        }
        None
    }
}

/// Classify a transport/wire error from a remote machine into a typed SET-2 refusal when it is not already typed.
pub fn classify_remote_error(alias: &str, err: &str) -> String {
    if RefusalCode::parse(err).is_some() {
        return err.to_string();
    }
    let lower = err.to_ascii_lowercase();
    if lower.contains("unknown variant `admit`")
        || lower.contains("unknown variant `machine_start`")
        || lower.contains("unknown variant `machine_settings`")
        || lower.contains("version mismatch")
        || lower.contains("older nunchiro")
        || lower.contains("malformed request")
    {
        return RefusalCode::UnsupportedVersion.format(&format!(
            "{alias} runs an older Nunchiro that cannot enforce this request ({err})"
        ));
    }
    if lower.contains("not mapped")
        || lower.contains("outside remote project mapping")
        || lower.contains("project is not mapped")
    {
        return RefusalCode::ProjectNotAllowed.format(err);
    }
    if lower.contains("access level")
        || lower.contains("approval required")
        || lower.contains("requires higher machine access")
    {
        return RefusalCode::ApprovalRequired.format(err);
    }
    // Only clear pre-send/connect failures become `offline:`. A post-send timeout stays untyped
    // (uncertain) so a Lead never treats a slow worktree start as "nothing started" and spawns a duplicate.
    if is_pre_connect_offline(&lower) {
        return RefusalCode::Offline.format(err);
    }
    err.to_string()
}

fn is_pre_connect_offline(lower: &str) -> bool {
    lower.contains("connection refused")
        || lower.contains("could not resolve")
        || lower.contains("unreachable")
        || lower.contains("channel is down")
        || lower.contains("not listed")
        || lower.contains("machine is being forgotten")
        || lower.contains("host key")
        || lower.contains("closed before")
        || lower.contains("failed to connect")
        || lower.contains("no route to host")
        || lower.contains("permission denied (")
}

fn is_version_mismatch(lower: &str) -> bool {
    lower.contains("unknown variant `admit`")
        || lower.contains("unknown variant `machine_start`")
        || lower.contains("unknown variant `machine_settings`")
        || lower.contains("version mismatch")
        || lower.contains("older nunchiro")
        || lower.contains("malformed request")
}

fn is_ssh_pre_connect_offline(ssh_prefix: &str, lower: &str) -> bool {
    lower.contains("ssh: connect to host")
        || lower.contains("ssh: could not resolve hostname")
        || lower.contains("kex_exchange_identification:")
        || lower.contains("host key verification failed")
        || (lower.starts_with(ssh_prefix) && lower.contains("permission denied ("))
        || lower.contains("channel is down")
}

fn is_midstream_transport_loss(lower: &str) -> bool {
    lower.contains("ssh_dispatch_run_fatal")
        || lower.contains("client_loop:")
        || lower.contains("invalid or oversized remote reply")
        || lower.contains("timed out")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("unexpected eof")
        || lower.contains("channel closed")
        || lower.contains("closed while waiting")
}

/// Classify a transport/wire error for a dispatched remote `Start` / `StartAnyway`.
/// Only anchored pre-exec SSH connect/handshake failures become `offline:`; mid-session drops,
/// timeouts, truncated replies, and unknown non-zero SSH exits become `start_outcome_unknown:`
/// so balanced placement NEVER retries another machine. Decoded remote application errors
/// (such as `worktree start failed` or holder socket errors) are NEVER rewritten to `offline:`
/// or `start_outcome_unknown:`.
pub fn classify_remote_start_error(alias: &str, err: &str) -> String {
    if RefusalCode::parse(err).is_some() {
        return err.to_string();
    }
    let lower = err.to_ascii_lowercase();
    if is_version_mismatch(&lower) {
        return RefusalCode::UnsupportedVersion.format(&format!(
            "{alias} runs an older Nunchiro that cannot enforce this request ({err})"
        ));
    }
    let ssh_prefix = format!("machine {}: ssh ", alias.to_ascii_lowercase());
    if is_midstream_transport_loss(&lower) && !lower.contains("worktree start failed") {
        return RefusalCode::StartOutcomeUnknown.format(err);
    }
    if is_ssh_pre_connect_offline(&ssh_prefix, &lower) {
        return RefusalCode::Offline.format(err);
    }
    if lower.starts_with(&ssh_prefix) {
        return RefusalCode::StartOutcomeUnknown.format(err);
    }
    err.to_string()
}

/// True ONLY for definite pre-side-effect refusals (`capacity_full`, `offline`) after which a
/// balanced start may safely try the next eligible candidate. Lost/ambiguous replies
/// (`start_outcome_unknown`) and post-side-effect failures (`worktree start failed`) ALWAYS
/// return `false`.
pub fn is_definite_pre_side_effect_refusal(err: &str) -> bool {
    matches!(
        RefusalCode::parse(err),
        Some(RefusalCode::CapacityFull | RefusalCode::Offline)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_exact_prefix_for_all_codes() {
        for code in RefusalCode::ALL {
            let msg = code.format("something happened");
            assert_eq!(RefusalCode::parse(&msg), Some(code));
            // Idempotent formatting
            assert_eq!(code.format(&msg), msg);
        }
        // Prose containing the words without exact prefix does not parse
        assert_eq!(RefusalCode::parse("machine is offline"), None);
        assert_eq!(RefusalCode::parse("capacity_full"), None);
        assert_eq!(RefusalCode::parse("capacity_full:no-space"), None);
        assert_eq!(RefusalCode::parse("unknown_code: msg"), None);
    }

    #[test]
    fn classify_maps_wire_and_transport_errors_to_typed_codes() {
        let v = classify_remote_error("mbp", "unknown variant `admit`, expected one of ...");
        assert_eq!(
            RefusalCode::parse(&v),
            Some(RefusalCode::UnsupportedVersion)
        );

        let o = classify_remote_error("mbp", "connection refused by mbp");
        assert_eq!(RefusalCode::parse(&o), Some(RefusalCode::Offline));
        // Post-send timeout stays untyped (uncertain)
        let t = classify_remote_error("mbp", "ssh transport timed out after 6s");
        assert_eq!(RefusalCode::parse(&t), None);

        let p = classify_remote_error("mbp", "remote project is not mapped for this caller");
        assert_eq!(RefusalCode::parse(&p), Some(RefusalCode::ProjectNotAllowed));

        let c = RefusalCode::CapacityFull.format("worker cap reached");
        assert_eq!(classify_remote_error("mbp", &c), c);
    }
}
