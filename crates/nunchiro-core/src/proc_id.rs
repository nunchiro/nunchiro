//! ORCH-2 §2.4, K8 (O2-05): a process identity and the only two proofs that it is destroyed.
//!
//! `ProcId { pid, pgid, birth_us }` is taken at launch from the facts the holder already reports (`holder::Record`
//! keeps the holder's own pid and start; the agent's pid and start come with the spawn answer). The agent leads its
//! own session (portable-pty calls `setsid`), so its group id is its pid.
//!
//! A pid alone never proves anything: it may be reused. A process is the pair `(pid, birth_us)`, and the core never
//! signals a pid whose birth does not match. Any lookup that fails gives `Unknown`, never `Destroyed` (fail closed).
use serde::{Deserialize, Serialize};

/// One process as launched: its pid, its process group, and its start time (microseconds since the epoch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProcId {
    pub pid: u32,
    pub pgid: u32,
    pub birth_us: u64,
}

impl ProcId {
    /// The agent of a holder: a session leader, so its group is its own pid. `None` without a start time (a record
    /// from before start times were kept): such a process can never be proved destroyed.
    /// `None` also for a pid outside the POSIX range (`valid_id`).
    pub fn leader(pid: u32, birth_us: Option<u64>) -> Option<Self> {
        let id = Self {
            pid,
            pgid: pid,
            birth_us: birth_us?,
        };
        valid_id(&id).then_some(id)
    }
}

/// An identity the core can reason about: a start time, and a pid and group above 1 that fit a POSIX `pid_t`.
/// Trap: 0 and 1 are no single process to `kill` (0 is the caller's own group, 1 is launchd or init), and a value above
/// `i32::MAX` turns negative as a `pid_t`, which `kill` reads as a whole process group.
pub fn valid_id(id: &ProcId) -> bool {
    let posix = |n: u32| n > 1 && n <= i32::MAX as u32;
    id.birth_us != 0 && posix(id.pid) && posix(id.pgid)
}

/// What the OS said about a pid: `Ok(None)` no process has it, `Ok(Some(birth))` one does, with that start time.
/// A zombie (exited, not yet reaped) reads absent on both OSes: macOS's `proc_pidinfo` has no BSD info for it, and
/// Linux reads its state `Z`. `Err`: the lookup failed.
pub type OsLook = std::io::Result<Option<u64>>;

/// What the launch handle (the holder that spawned and waits on the leader) saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandleSaw {
    /// The leader was reaped by this handle.
    pub leader_reaped: bool,
    /// Whether any member of the group still lives; `None` when the group could not be read.
    pub group_live: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    /// Exit is proved.
    Destroyed,
    /// Not proved: treat the process as live (T1, K8).
    Unknown,
}

/// §2.4: exactly two proofs count.
/// 1. `handle`: the launch handle reaped the leader and the group has no live member.
/// 2. No handle (the core restarted): the launching holder reports no live group (`holder_group_live ==
///    Some(false)`), and the OS shows no process with this pid and this birth.
///
/// Everything else, a failed lookup and an identity that is not `valid_id` included, is `Unknown`.
pub fn fate(
    id: &ProcId,
    handle: Option<HandleSaw>,
    holder_group_live: Option<bool>,
    os: OsLook,
) -> Fate {
    if !valid_id(id) {
        return Fate::Unknown;
    }
    let proved = match handle {
        Some(h) => h.leader_reaped && h.group_live == Some(false),
        // A process on the pid with another birth is not ours; a failed look is no proof of anything.
        None => {
            holder_group_live == Some(false)
                && (matches!(os, Ok(None)) || matches!(os, Ok(Some(b)) if b != id.birth_us))
        }
    };
    if proved {
        Fate::Destroyed
    } else {
        Fate::Unknown
    }
}

/// The core may signal `id` only when the OS shows a process with its pid born at its birth. A reused pid (another
/// birth), a missing one, an identity that is not `valid_id`, or a failed lookup: never.
pub fn may_signal(id: &ProcId, os: OsLook) -> bool {
    valid_id(id) && matches!(os, Ok(Some(b)) if b == id.birth_us)
}

/// The OS's start time of `pid` now (`OsLook`). macOS: `proc_pidinfo` (as `peer::started`); Linux: field 22 of
/// `/proc/<pid>/stat` with the boot time of `/proc/stat`.
pub fn look(pid: u32) -> OsLook {
    #[cfg(target_os = "macos")]
    {
        match crate::peer::started(pid) {
            Ok(birth) => Ok(Some(birth)),
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(None),
            Err(e) => Err(e),
        }
    }
    #[cfg(target_os = "linux")]
    {
        linux_look(pid)
    }
}

#[cfg(target_os = "linux")]
fn linux_look(pid: u32) -> OsLook {
    let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let boot = std::fs::read_to_string("/proc/stat")?
        .lines()
        .find_map(|l| l.strip_prefix("btime ")?.trim().parse::<u64>().ok())
        .ok_or_else(|| std::io::Error::other("no btime"))?;
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 {
        return Err(std::io::Error::other("no clock tick"));
    }
    stat_birth(&stat, boot, hz as u64)
}

/// The birth (microseconds since the epoch) a `/proc/<pid>/stat` line gives with the boot time `boot_s` (seconds) and
/// `hz` clock ticks per second; `Ok(None)` for a zombie, as macOS reads one. Field 22 (`starttime`) is in ticks after
/// boot. The command name (field 2) may hold spaces and parentheses, so the fields are counted after its last `)`.
pub fn stat_birth(stat: &str, boot_s: u64, hz: u64) -> OsLook {
    let bad = || std::io::Error::other("unreadable /proc stat");
    let (_, named) = stat.split_once('(').ok_or_else(bad)?;
    let (_, rest) = named.rsplit_once(')').ok_or_else(bad)?;
    let mut fields = rest.split_whitespace();
    // Field 3, the state: a zombie has exited and only waits to be reaped.
    if fields.next().ok_or_else(bad)? == "Z" {
        return Ok(None);
    }
    // Fields 4 to 21 come before it, so field 22 is the 19th word after the state.
    let ticks: u64 = fields.nth(18).ok_or_else(bad)?.parse().map_err(|_| bad())?;
    // Wide math: a malformed line must fail, never overflow.
    let us = (boot_s as u128 * 1_000_000)
        .checked_add(ticks as u128 * 1_000_000 / hz.max(1) as u128)
        .ok_or_else(bad)?;
    u64::try_from(us).map(Some).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    const ID: ProcId = ProcId {
        pid: 4242,
        pgid: 4242,
        birth_us: 1_700_000_000_123_456,
    };

    fn failed() -> OsLook {
        Err(Error::new(ErrorKind::PermissionDenied, "EPERM"))
    }

    #[test]
    fn proc_id_leader_needs_a_birth_and_leads_its_group() {
        assert_eq!(ProcId::leader(7, None), None);
        assert_eq!(ProcId::leader(7, Some(0)), None);
        assert_eq!(
            ProcId::leader(7, Some(9)),
            Some(ProcId {
                pid: 7,
                pgid: 7,
                birth_us: 9
            })
        );
    }

    #[test]
    fn proc_id_handle_proof_needs_reaped_leader_and_an_empty_group() {
        let saw = |leader_reaped, group_live| {
            Some(HandleSaw {
                leader_reaped,
                group_live,
            })
        };
        assert_eq!(
            fate(&ID, saw(true, Some(false)), None, failed()),
            Fate::Destroyed
        );
        assert_eq!(
            fate(&ID, saw(true, Some(true)), None, Ok(None)),
            Fate::Unknown
        );
        assert_eq!(
            fate(&ID, saw(false, Some(false)), None, Ok(None)),
            Fate::Unknown
        );
        // The group could not be read: not proved.
        assert_eq!(
            fate(&ID, saw(true, None), Some(false), Ok(None)),
            Fate::Unknown
        );
    }

    #[test]
    fn proc_id_core_restart_needs_the_holder_and_the_os_to_agree() {
        // The holder says the group is empty and no process has this pid: destroyed.
        assert_eq!(fate(&ID, None, Some(false), Ok(None)), Fate::Destroyed);
        // The OS still shows this very process: not destroyed, whatever the holder says.
        assert_eq!(
            fate(&ID, None, Some(false), Ok(Some(ID.birth_us))),
            Fate::Unknown
        );
        // The holder sees live members, or cannot be asked: not proved.
        assert_eq!(fate(&ID, None, Some(true), Ok(None)), Fate::Unknown);
        assert_eq!(fate(&ID, None, None, Ok(None)), Fate::Unknown);
    }

    #[test]
    fn proc_id_reused_pid_is_not_ours_and_never_signalled_but_pid_alone_proves_nothing() {
        let reused: OsLook = Ok(Some(ID.birth_us + 1));
        assert!(!may_signal(&ID, Ok(Some(ID.birth_us + 1))));
        // Another process on our pid means ours is gone, once the holder also reports no live group.
        assert_eq!(fate(&ID, None, Some(false), reused), Fate::Destroyed);
        // Without the holder's word the pid's state proves nothing, either way.
        assert_eq!(
            fate(&ID, None, None, Ok(Some(ID.birth_us + 1))),
            Fate::Unknown
        );
        assert_eq!(fate(&ID, None, None, Ok(None)), Fate::Unknown);
    }

    #[test]
    fn proc_id_lookup_failure_is_unknown_and_never_signals() {
        assert_eq!(fate(&ID, None, Some(false), failed()), Fate::Unknown);
        assert!(!may_signal(&ID, failed()));
        assert!(!may_signal(&ID, Ok(None)));
        assert!(may_signal(&ID, Ok(Some(ID.birth_us))));
        let unborn = ProcId { birth_us: 0, ..ID };
        assert!(!may_signal(&unborn, Ok(Some(0))));
    }

    #[test]
    fn proc_id_this_process_is_found_with_its_birth_and_a_free_pid_is_absent() {
        let me = std::process::id();
        let birth = look(me).expect("own lookup").expect("present");
        let id = ProcId::leader(me, Some(birth)).unwrap();
        assert!(may_signal(&id, look(me)));
        // pid 99999 is above macOS's kern.maxproc range in practice; absent, never a failure.
        assert!(
            matches!(look(99_999_999), Ok(None)),
            "{:?}",
            look(99_999_999)
        );
    }

    #[test]
    fn proc_id_no_birth_is_never_destroyed_and_never_signalled() {
        let unborn = ProcId { birth_us: 0, ..ID };
        let reaped = Some(HandleSaw {
            leader_reaped: true,
            group_live: Some(false),
        });
        // The handle reaped it, the pid is free, or another process holds it: none of it is about a process with
        // no birth.
        assert_eq!(fate(&unborn, reaped, None, Ok(None)), Fate::Unknown);
        assert_eq!(fate(&unborn, None, Some(false), Ok(None)), Fate::Unknown);
        assert_eq!(
            fate(&unborn, None, Some(false), Ok(Some(ID.birth_us))),
            Fate::Unknown
        );
        assert!(!may_signal(&unborn, Ok(Some(ID.birth_us))));
    }

    #[test]
    fn proc_id_pid_or_group_outside_the_posix_range_is_no_identity() {
        let reaped = Some(HandleSaw {
            leader_reaped: true,
            group_live: Some(false),
        });
        for bad in [0, 1, i32::MAX as u32 + 1, u32::MAX] {
            assert_eq!(ProcId::leader(bad, Some(9)), None, "{bad}");
            let pid = ProcId {
                pid: bad,
                pgid: bad,
                ..ID
            };
            let group = ProcId { pgid: bad, ..ID };
            for id in [pid, group] {
                assert_eq!(fate(&id, reaped, None, Ok(None)), Fate::Unknown, "{id:?}");
                assert_eq!(
                    fate(&id, None, Some(false), Ok(None)),
                    Fate::Unknown,
                    "{id:?}"
                );
                assert!(!may_signal(&id, Ok(Some(ID.birth_us))), "{id:?}");
            }
        }
        assert!(ProcId::leader(2, Some(9)).is_some());
        assert!(ProcId::leader(i32::MAX as u32, Some(9)).is_some());
    }

    const STAT: &str =
        "123 (a b) c) S 1 123 123 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 98765 1000 10";

    #[test]
    fn proc_id_a_zombie_child_reads_absent_on_this_os() {
        let mut child = std::process::Command::new("/usr/bin/true")
            .spawn()
            .expect("spawn");
        let pid = child.id();
        // Exited and not yet reaped: a zombie until `wait` below.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !matches!(look(pid), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let seen = look(pid);
        child.wait().expect("reap");
        assert!(matches!(seen, Ok(None)), "{seen:?}");
    }

    #[test]
    fn proc_id_linux_stat_birth_is_boot_plus_start_ticks() {
        assert_eq!(
            stat_birth(STAT, 1_000, 100).unwrap(),
            Some(1_000_000_000 + 987_650_000)
        );
    }

    #[test]
    fn proc_id_linux_stat_zombie_reads_absent() {
        let zombie = STAT.replace(") S ", ") Z ");
        assert_eq!(stat_birth(&zombie, 1_000, 100).unwrap(), None);
    }

    #[test]
    fn proc_id_linux_stat_without_a_name_is_unreadable() {
        let no_open = STAT.replace("(a b) c)", "a b) c)");
        assert!(stat_birth(&no_open, 1_000, 100).is_err());
        assert!(stat_birth("123 (x) S 1", 1_000, 100).is_err());
        assert!(stat_birth("garbage", 1_000, 100).is_err());
    }

    #[test]
    fn proc_id_linux_stat_huge_ticks_fail_instead_of_overflowing() {
        let huge = STAT.replace("98765", &u64::MAX.to_string());
        assert!(stat_birth(&huge, 1_000, 100).is_err());
        assert!(stat_birth(STAT, u64::MAX, 1).is_err());
    }

    #[test]
    fn proc_id_live_record_round_trips_and_old_records_load_without_it() {
        let old = r#"{"token_sha256":"ab","holder":null}"#;
        let live: crate::store::Live = serde_json::from_str(old).expect("old record loads");
        assert_eq!(live.proc_id, None);
        let new = crate::store::Live {
            proc_id: Some(ID),
            ..live
        };
        let text = serde_json::to_string(&new).unwrap();
        assert!(text.contains("\"birth_us\":1700000000123456"), "{text}");
        let back: crate::store::Live = serde_json::from_str(&text).unwrap();
        assert_eq!(back.proc_id, Some(ID));
        // A record with no identity writes nothing, so its bytes stay as before.
        let none = crate::store::Live {
            proc_id: None,
            ..back
        };
        assert!(!serde_json::to_string(&none).unwrap().contains("proc_id"));
    }
}
