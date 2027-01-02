//! A prepared launch (`Launch`): the folder, args, env and permission reach a start is checked for.
pub(crate) use super::launch_args::*;
use super::start::limit::Words;
use super::*;
use std::time::{Duration, Instant};

/// Shared deadline across all git reads in `Launch::prepare_checkout_keys` (writer `checkout_key` +
/// open-task `open_worktree_keys`, or read-only `ReadOnlyCheckout::discover`) so launch prep stays
/// bounded and fails closed on exhaustion rather than skipping unread worktree keys.
pub(crate) const CHECKOUT_KEYS_BUDGET: Duration = Duration::from_secs(10);

/// The launch args a Codex restart may pass again: Codex 0.161.0 `resume` options that neither name a model
/// or effort nor carry a prompt. Anything else (`--`, a positional, an unknown flag) refuses the switch.
pub(super) fn carried_codex_args(args: Option<&[String]>) -> Result<Vec<String>, String> {
    let args = args.ok_or(
        "this Codex session was resumed or restored, so its launch arguments are not known; restart it by hand",
    )?;
    let refuse = || {
        format!(
            "the session's launch arguments ({}) cannot be passed to a restart: only -s, -a, --add-dir, \
             --enable, --disable, -c without model keys and the sandbox, approval and search flags carry \
             over; restart it by hand",
            args.join(" ")
        )
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg.as_str(), None),
        };
        let flag = [
            "--search",
            "--no-alt-screen",
            "--approve-for-me",
            "--dangerously-bypass-approvals-and-sandbox",
            "--no-daemon",
        ];
        if flag.contains(&name) && inline.is_none() {
            continue;
        }
        let value = match name {
            "-s" | "--sandbox" | "-a" | "--ask-for-approval" | "-c" | "--config" | "--add-dir"
            | "--enable" | "--disable" => inline
                .or(rest.next().map(String::as_str))
                .ok_or_else(refuse)?,
            _ => return Err(refuse()),
        };
        let ok = match name {
            "-s" | "--sandbox" => {
                ["read-only", "workspace-write", "danger-full-access"].contains(&value)
            }
            "-a" | "--ask-for-approval" => ["on-request", "never"].contains(&value),
            // A model, or a profile that may name one; TOML quotes around the key do not hide it.
            "-c" | "--config" => value.split_once('=').is_some_and(|(key, _)| {
                let key = key.trim().trim_matches(['"', '\'']);
                !key.starts_with("model") && !key.starts_with("profile")
            }),
            _ => !value.is_empty() && !value.starts_with('-'),
        };
        if !ok {
            return Err(refuse());
        }
    }
    Ok(args.to_vec())
}
#[derive(Default)]
pub(super) enum WorktreeCreated {
    #[default]
    None,
    /// Worktree creation started; `branch` is `Some` only when this launch created the branch itself.
    Created { branch: Option<String> },
}
impl WorktreeCreated {
    pub(super) fn is_created(&self) -> bool {
        matches!(self, Self::Created { .. })
    }
    fn branch(&self) -> Option<&str> {
        match self {
            Self::Created { branch } => branch.as_deref(),
            Self::None => None,
        }
    }
}
pub struct Launch {
    pub(super) routing: Option<super::launch_plan::Reservation>,
    pub(super) home: PathBuf,
    pub(super) settings: Settings,
    pub(super) start: StartSession,
    pub(super) id: String,
    pub(super) project: PathBuf,
    pub(crate) cwd: PathBuf,
    pub(super) version: Option<String>,
    // V1A-89: a `--version` probe that outlived `VERSION_WAIT`; `start` hands it to the session's entry.
    pub(super) version_probe: std::cell::Cell<Option<VersionProbe>>,
    pub(super) worktree_created: WorktreeCreated,
    pub(super) folder: Option<PathBuf>, // V2-8f: an existing managed worktree, not a new checkout
    pub(super) resume_cwd: Option<PathBuf>,
    pub(super) start_commit: Option<crate::diff::Base>, // v1b-11
    // v2-2a: (variable, account folder) for a login tab; v2-2b: or an agent session on an account.
    pub(super) config: Option<(&'static str, PathBuf)>,
    // v2-2b: the account folder of the run a resume continues (inner None: "Your own"); None when nothing is resumed.
    pub(super) resume_config: Option<Option<PathBuf>>,
    /// Ticket 451: the account folder a resumed conversation ran on, when the resume names another (None: "Your own").
    pub(super) carry_from: Option<Option<PathBuf>>,
    // v2-2b: the label of the account `config` names for an agent session.
    pub(super) account: Option<String>,
    // V2-5b: "Start without Nunchiro hooks" (this launch only; the setting stays).
    pub(super) without_hooks: bool,
    // Round 3: a sign-in tab; its output is never saved as scrollback (`Session::no_history`).
    pub(super) no_history: bool,
    pub(super) account_tab: bool,
    /// Ticket 362: started by the owner in the app (`owner_start`).
    pub(super) owner: bool,
    /// Ticket 1008 round 2: started from the owner's own terminal (the socket without a session token).
    pub(super) owner_terminal: bool,
    /// Started by another Mac's owner through its relay (`machine_start`), under that machine's access ceiling.
    pub(super) machine: Option<crate::machines::MachineAccess>,
    /// Machine access ceiling inherited from prior runs (resume/restart/failover). Caps permissions and
    /// carries onto `Session.machine_access` without granting remote-owner authority.
    pub(super) inherited_machine_cap: Option<crate::machines::MachineAccess>,
    /// Ticket 1002 lane 1: this start carries the Home seat lock whatever its folder: it resumes a locked run, is a side
    /// chat of one, or a locked session starts it (`launch_as`). `prepare` also sets it for a Claude start in Home.
    pub(super) home_lock: bool,
    /// Ticket 1002 lane 1: the lock's mode for this start (`home_lock::effective`), set by `prepare`; the hook gets it.
    pub(super) home_mode: Option<crate::home_lock::Mode>,
    /// Started with no MCP server of the owner's (`Session::no_mcp`): asked by `NO_MCP_ARG`, or kept from the session a
    /// resume or restart continues; `prepare` settles it and `spawn` records it.
    pub(super) no_mcp: bool,
    /// True only when explicit `NO_MCP_ARG` (`--no-mcp`) was passed on this launch (never set by
    /// `without_owner_mcp` for `private = false` bots or by non-Home side chat).
    pub(super) explicit_no_mcp: bool,
    pub(crate) read_only: bool,
    pub(super) keep_open: bool,
    /// Explicit `HANDS_ARG` (`--nunchiro-hands`) requested on this start (or resumed Hands run).
    pub(super) hands_requested: bool,
    /// `hands` carried from an existing local seat across restart, failover, or handoff.
    pub(super) hands_carried: bool,
    pub(super) permission: Vec<String>,
    /// Look 11-17 N2: the mode a resumed Claude row last showed (`Session::ran_mode`).
    pub(super) ran_mode: Option<String>,
    pub(super) bypass_disabled: bool,
    /// Ticket 1018: a Claude start's Ultracode as its settings and arguments start it, read by `prepare` off the lock.
    pub(super) ultracode: Option<bool>,
    // Ticket 358: the approved command read by `prepare`, and the arguments this start takes from it.
    pub(super) command: Option<crate::approval::CommandProof>,
    pub(super) approved_args: Vec<String>,
    pub(super) env: BTreeMap<String, String>, // ticket 573: never stored with the session
    /// Ticket 573: the token the caller of this start acts for (round 6: its stored origin); its settings keep the
    /// agent out of the Nunchiro folder.
    pub(super) origin: Option<String>,
    pub committed: bool,
    /// Q9 en-b-J7-1: a Codex start's sandbox is read-only (`codex_sandbox::read_only`), read by `prepare` off the
    /// registry lock; None when this launch was not prepared, and `spawn` reads it then.
    pub(super) codex_read_only: Option<bool>,
    /// Q9 en-b-J7-2: `codex_hooks_exclusive` for a plain Codex start (no args), read with the sandbox.
    pub(super) codex_hooks_clear: Option<bool>,
    /// Codex's config lists this start's folder as trusted (`codex_sandbox::listed`), read with the sandbox.
    pub(super) codex_listed: Option<bool>,
    /// Ticket 1150: the question this Codex start's Codex answered yes to (`ask_codex`, off the registry lock): it
    /// runs the outward hook. `spawn` starts a Codex only as exactly that one.
    pub(super) codex_asked: Option<crate::outward::CodexAsk>,
    /// ORCH-2 K4 (§3.4): physical checkout key computed outside both registry and ledger locks.
    pub(super) checkout_key: Option<Result<crate::ledger::CheckoutKey, String>>,
    /// ORCH-2 K4 (§3.4): open tasks' worktree checkout keys precomputed outside both locks.
    pub(super) worktree_keys: BTreeMap<PathBuf, crate::ledger::CheckoutKey>,
    /// ORCH-2 Amendment 1 (§1.4): bounded macOS Seatbelt read-only checkout spec for read-only seats.
    pub(crate) readonly_sandbox: Option<crate::sandbox::ReadOnlyCheckout>,
    /// Bounded macOS Seatbelt write-confinement spec for Codex and ACP seats running in Home.
    pub(crate) daily_sandbox: Option<crate::sandbox::DailyLock>,
    /// Existing session ids whose granted folders carry into this launch on resume or restart.
    pub(super) grant_source_ids: Vec<String>,
    /// Inherited granted folder paths from prior session metadata on resume or restart.
    pub(super) inherited_folders: Vec<PathBuf>,
    /// The artifacts key of the run a resume continues, which names a confined Codex seat's own Codex home.
    pub(super) codex_seat_key: Option<String>,
    /// A resume whose conversation still runs (`spawn` refuses it too); checked before anything is copied.
    pub(super) conversation_running: bool,
    /// The key of a seat Codex home this launch made (none was there): removed at once when the launch does not start.
    pub(super) seat_home_made: Option<String>,
    /// Teammate (bot) id when this launch opens or resumes a bot seat, used to resolve Named Bot Profile bindings.
    pub(crate) teammate: Option<String>,
    pub(crate) hat: Option<crate::team::hat::Hat>,
    pub(super) runtime: super::launch_plan::Runtime,
    /// Effective bot id resolved from session lineage (child/side-chat/resumed child of a bot) for
    /// grants policy without granting teammate-seat ownership.
    pub(super) grants_bot: Option<String>,
    /// Parent seat's resolved effective grants for monotonic child attenuation.
    pub(super) parent_grants: Option<crate::api::EffectiveGrants>,
    /// Resolved read-only launch grants computed by `nunchiro_safety::grants::resolve_launch_grants`.
    pub(crate) effective_grants: Option<crate::api::EffectiveGrants>,
    /// Per-seat isolated `CODEX_HOME` for non-Home Codex seats requiring `native_mcp == Off`.
    pub(super) isolated_codex_home: Option<PathBuf>,
    /// Optional session-start preset MCP server names (intersected with verified sealed servers).
    pub(crate) session_preset_mcp: Vec<String>,
    /// Source row's recorded skills ceiling carried only on hand-off so teammate hand-off never
    /// widens skills while plain resume/restart of a lead-opened teammate keeps its own skills.
    pub(super) handoff_skills_cap: Option<Vec<String>>,
    /// Strict ACP live-mode ceiling enforced for clamped hand-off launches (`ceiling < FullAccess`),
    /// requiring verified live reported ACP mode `<= ceiling` before releasing prompts.
    pub(super) strict_acp_mode_ceiling: Option<crate::api::CanonicalMode>,
    /// True only when a fresh worker was started by `launch_as_inner` (false for hand-off, resume, restart, failover, side chat).
    pub(super) own_auto_fresh: bool,
    /// What holds the mode down: the start never runs above it (`Launch::settled`).
    pub(crate) limit: super::start::limit::Held,
}
/// Takes the choice of a stored row; that nobody could read its rights stays.
pub(super) fn choose(runtime: &mut super::launch_plan::Runtime, row: crate::api::SkillSeat) {
    let unread = runtime.unread.take();
    *runtime = super::launch_plan::runtime_from_row(Some(row));
    runtime.unread = unread;
}
/// The runtime of a launch that continues `prior`.
pub(super) fn runtime_of_prior(
    home: &Path,
    prior: Option<&Session>,
) -> super::launch_plan::Runtime {
    let mut runtime =
        super::launch_plan::runtime_from_row(prior.and_then(|row| row.skill_seat.clone()));
    runtime.managed = prior.is_some_and(|row| managed_row(home, row));
    runtime
}

/// Whether a receipt names a task role, in the exact form staffing makes it: a person's own `--receipt` may start with
/// the same word. `staff-core-` does not count: the core gives it to every start it counts as a worker, also to the
/// owner's own session from another Mac once that session is replaced.
fn staffed(receipt: Option<&str>) -> bool {
    receipt.is_some_and(|r| {
        r.starts_with("route-")
            || r.strip_prefix("staff-")
                .is_some_and(crate::ledger::redact::is_uuid)
    })
}

/// Whether `row` ran as a delegated worker, or leads a place now.
pub(super) fn managed_row(home: &Path, row: &Session) -> bool {
    row.parent.is_some()
        || staffed(row.start_receipt.as_deref())
        || crate::ledger::Ledger::open(home)
            .coordinated_by(&row.id)
            .is_some()
        || row.teammate.as_ref().is_some_and(|id| {
            let team = crate::team::Team::open(home).list();
            team.is_ok_and(|all| all.iter().any(|t| t.lead && t.id == *id))
        })
}

pub(super) fn managed_start_folder(
    home: &Path,
    settings: &Settings,
    project: &Path,
    folder: &Path,
) -> Result<PathBuf, String> {
    let root = settings.legacy_worktree_root(home);
    let mut plan = WorktreePlan::owner(home, &root, "list", None);
    plan.project = Some(project.to_path_buf());
    let (worktrees, _, _) = plan.run()?;
    worktrees
        .into_iter()
        .find(|w| w.path == folder && !w.missing)
        .map(|w| w.path)
        .ok_or_else(|| "start folder is not a managed worktree of this project".into())
}

impl Launch {
    /// Ticket 362 (owner 11-09): a start the owner made in the app runs with the owner's stored permission (`prepare`).
    /// Opt-in per call site, so a scheduled run, a widget act, a session caller or a remote one never gets it.
    /// Full access is same-user trust: an agent under it can edit Nunchiro's settings file, and no file guard is claimed.
    pub(crate) fn owner_start(mut self) -> Self {
        self.owner = true;
        self
    }
    /// A start of the user, in the window or in a terminal, or a schedule of a lead bot, keeps the role of an ended Lead
    /// (`resumed_lead`).
    pub(crate) fn pressed(mut self, pressed: bool) -> Self {
        self.runtime.pressed = pressed;
        self
    }
    /// Ticket 1008 round 2: a start from the owner's own terminal (the socket without a session token; an agent or remote
    /// caller never has this). A shell's environment depends on it, and so do `ask_codex` and an ACP start's model and
    /// effort (`handoff_acp.rs` `spawn_acp`): keep it owner-only.
    pub(crate) fn owner_terminal(mut self) -> Self {
        self.owner_terminal = true;
        self
    }
    /// A start another Mac's owner sent with that machine's access (`machine_start`); `prepare` keeps it under it.
    pub(crate) fn on_machine(mut self, access: Option<crate::machines::MachineAccess>) -> Self {
        self.machine = match (self.machine, access) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self
    }
    /// Machine access ceiling inherited from prior runs (resume/restart/failover) without granting remote-owner authority.
    pub(crate) fn with_inherited_machine_cap(
        mut self,
        access: Option<crate::machines::MachineAccess>,
    ) -> Self {
        self.inherited_machine_cap = match (self.inherited_machine_cap, access) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self
    }
    /// Effective machine access ceiling across both an active remote-owner relay (`machine`) and any
    /// inherited cap from prior runs (`inherited_machine_cap`).
    pub(super) fn effective_machine_access(&self) -> Option<crate::machines::MachineAccess> {
        match (self.machine, self.inherited_machine_cap) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
    /// Ticket 322: a login or logout tab the core starts for an account; the window files it on Settings > Accounts.
    pub(crate) fn with_account_tab(mut self) -> Self {
        self.account_tab = true;
        self
    }
    /// Round 3: a sign-in tab keeps no saved scrollback, whatever the Terminal History setting says.
    pub(crate) fn without_history(mut self) -> Self {
        self.no_history = true;
        self
    }
    pub(crate) fn with_teammate(mut self, id: &str) -> Self {
        self.teammate = Some(id.into());
        self.grants_bot = Some(id.into());
        self
    }
    pub(crate) fn without_owner_mcp(mut self) -> Self {
        self.no_mcp = true;
        self
    }
    pub(crate) fn with_folder(mut self, folder: Option<PathBuf>) -> Self {
        self.folder = folder;
        self
    }
    pub(crate) fn for_teammate(mut self, teammate: impl Into<String>) -> Self {
        self.teammate = Some(teammate.into());
        self
    }
    /// A teammate's seat. One that keeps a parent still reports to the Lead that opened it. One that opens with a
    /// turnover's note takes over as the coordinator, a role it gets only once it runs. The seats of a teammate are one
    /// line: a seat that goes on from the one before has its parent, any other has the lead that opens it now.
    pub(crate) fn for_seat(
        mut self,
        sessions: &Sessions,
        mate: &crate::team::Teammate,
        opener: &crate::team::Opener<'_>,
        parent: Option<&str>,
    ) -> Self {
        use crate::team::Opener;
        let takes_over = matches!(opener, Opener::Fresh(_, Some(_)));
        // A seat in another project limits this start as an ended one does, but its Lead is not the Lead of this start.
        let here = self.start.project.as_path();
        let last = super::seats::last_seat(sessions, &mate.id, Some(here));
        let goes_on = matches!(opener, Opener::Fresh(..)) && last.is_some();
        let last = last
            .or_else(|| super::seats::last_seat(sessions, &mate.id, None))
            .map(|m| m.id.clone());
        let old = sessions.seat_in(&mate.id, here);
        if old.is_some() {
            self.limit.named = None;
        } else if !goes_on && self.start.resume.is_none() && !matches!(opener, Opener::Lead(_)) {
            self.name(sessions, parent);
        }
        if let Some(last) = old.or(last) {
            self.limit.anew = self.limit.named.is_some();
            self.follow(sessions, &last);
        }
        self.for_teammate(mate.id.clone())
            .managed(mate.lead || parent.is_some() || takes_over)
            .pressed(matches!(
                opener,
                Opener::Window | Opener::WindowAnyway | Opener::Schedule(..)
            ))
    }
    /// A task role's seat, by the receipt its start came with; also when the owner pressed the button.
    pub(crate) fn for_role(self, receipt: Option<&str>) -> Self {
        self.managed(staffed(receipt))
    }
    /// A Lead or a delegated worker when `on` (`Runtime::managed`); false changes nothing.
    pub(crate) fn managed(mut self, on: bool) -> Self {
        self.runtime.managed |= on;
        self
    }
    /// The stored choice of skills, servers and bot of `old`, also an empty one, as a resume of `old` takes it: with its
    /// hashes, so a skill that is gone or changed refuses the start. Without the row nobody knows the choice.
    pub(crate) fn with_choice_of(mut self, sessions: &Sessions, old: &str) -> Result<Self, String> {
        if let Some(scope) = sessions.session_meta(old)?.skill_seat {
            choose(&mut self.runtime, scope);
        }
        Ok(self)
    }
    pub(super) fn effective_grants_bot(&self) -> Option<String> {
        self.teammate.clone().or_else(|| self.grants_bot.clone())
    }
    /// Ticket 573: `agent start --env`, checked here so every caller (socket, window, forwarded) gets one rule.
    pub(crate) fn with_env(mut self, env: BTreeMap<String, String>) -> Result<Self, String> {
        // `spawn_acp` never reads it: refused, not dropped without a word.
        if self.start.kind == AgentKind::Acp && !env.is_empty() {
            return Err(
                "--env: an ACP agent does not take --env yet; set its environment in agents.toml"
                    .into(),
            );
        }
        check_start_env(&env)?;
        self.env = env;
        Ok(self)
    }
    pub(crate) fn prepare_existing(self, path: &Path) -> Result<Self, String> {
        let mut launch = self.prepare()?;
        launch.cwd = fs::canonicalize(path).map_err(|e| e.to_string())?;
        launch.start_commit = Some(crate::diff::start(&launch.cwd)); // v1b-11
        launch.read_codex_sandbox(); // for this folder
        launch.ask_codex()?; // and in it
        launch.readonly_sandbox = None;
        launch.prepare_checkout_keys()?;
        Ok(launch)
    }
    /// V1A-89: Start waits `VERSION_WAIT` for `--version`; a slower probe goes on under `VERSION_CEILING` and
    /// `refresh` fills the version in, so host load alone never fails a start.
    fn version_of(&mut self, program: &str) -> Result<Option<String>, String> {
        #[cfg(test)]
        if NO_AGENT.take() {
            return Err("claude --version: No such file or directory (os error 2)".into());
        }
        let probe = version_probe(program, VERSION_CEILING)?;
        match probe.recv_timeout(VERSION_WAIT) {
            Ok(version) => version.map(Some),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                self.version_probe = std::cell::Cell::new(Some(probe));
                Ok(None)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(format!(
                "{program} --version: probe ended without an answer"
            )),
        }
    }
    /// An internal launch asks for no MCP server (`NO_MCP_ARG`); its flags go in at `settle_no_mcp`, once its account
    /// folder is known. In the permission, not the arguments: a plain Codex start keeps Nunchiro's hooks (`spawn`).
    pub(crate) fn take_no_mcp_arg(&mut self) {
        let asked = self.start.args.len();
        self.start.args.retain(|arg| arg != crate::api::NO_MCP_ARG);
        let had_no_mcp_arg = self.start.args.len() != asked;
        // Or kept from the session this resume or restart continues (`Sessions::launch`).
        self.no_mcp |= had_no_mcp_arg;
        self.explicit_no_mcp |= had_no_mcp_arg;
        let ro_before = self.start.args.len();
        self.start
            .args
            .retain(|arg| arg != crate::api::READ_ONLY_ARG);
        // Read-only enforcement (FINAL-SPEC §1.4 & §8.6): Claude receives `--permission-mode plan`,
        // while Codex/ACP `--read-only` is soft-enforced (tracked via `grants.read_only` for ledger
        // `writes = false` and K5 verdict authority) until O2-08's Seatbelt probe lands.
        self.read_only |= self.start.args.len() != ro_before;
        if self.read_only
            && self.start.kind == AgentKind::Claude
            && !crate::caps::launched_read_only(self.start.kind, &self.start.args)
        {
            let mut ro = crate::caps::read_only_args(AgentKind::Claude);
            ro.append(&mut self.start.args);
            self.start.args = ro;
        }
        let ko_before = self.start.args.len();
        self.start
            .args
            .retain(|arg| arg != crate::api::KEEP_OPEN_ARG);
        self.keep_open |= self.start.args.len() != ko_before;
        let hands_before = self.start.args.len();
        self.start.args.retain(|arg| arg != crate::api::HANDS_ARG);
        self.hands_requested |= self.start.args.len() != hands_before;
    }

    #[cfg(test)]
    pub(crate) fn start_args(&self) -> &[String] {
        &self.start.args
    }
    /// Synced `Allow Full access` master unlock, honoring `settings.json` first and legacy `machine-meta.v2.json`.
    fn allow_full_access(&self) -> bool {
        !self.runtime.vaulted && super::settings::allow_full_access(&self.settings, &self.home)
    }
    /// Checks temporary Side chat launch invariants and enforces `Allow Full access` OFF against bypass and widening flags.
    fn check_start_args(&self) -> Result<(), String> {
        if self.start.permission_mode.is_some() {
            if self.start.kind == AgentKind::Shell {
                return Err("operation not granted".into());
            }
            if self.read_only && self.named_mode() != Some(crate::api::CanonicalMode::Plan) {
                return Err("read-only session cannot use writable sandbox flags".into());
            }
        }
        if !self.allow_full_access() {
            if self.named_mode() == Some(crate::api::CanonicalMode::FullAccess) {
                return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
            }
            if crate::caps::names_bypass(&self.start.args).is_some()
                || crate::caps::names_bypass(&self.permission).is_some()
                || crate::caps::names_bypass(&self.approved_args).is_some()
            {
                return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
            }
            if widens_above_auto(self.start.kind, &self.start.args) {
                return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
            }
            if widens_above_auto(self.start.kind, &self.approved_args) {
                return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
            }
        }
        self.check_side_chat()
    }
    /// A temporary Side chat starts only in its fixed read-only mode, never as a resume.
    fn check_side_chat(&self) -> Result<(), String> {
        if self.start.args.iter().any(|arg| arg == SIDE_CHAT_ARG) {
            if self.start.resume.is_some() || self.start.permission_mode.is_some() {
                return Err("invalid temporary Side chat launch".into());
            }
            let valid = match self.start.kind {
                AgentKind::Claude => {
                    matches!(self.start.args.len(), 3..=5)
                        && self.start.args[..3] == ["--permission-mode", "plan", SIDE_CHAT_ARG]
                }
                AgentKind::Codex => {
                    matches!(self.start.args.len(), 3..=5)
                        && self.start.args[..3] == ["--sandbox", "read-only", SIDE_CHAT_ARG]
                }
                AgentKind::Acp => {
                    self.read_only
                        && matches!(self.start.args.len(), 2..=4)
                        && !self.start.args[0].is_empty()
                        && !self.start.args[0].starts_with('-')
                        && self.start.args[1] == SIDE_CHAT_ARG
                }
                AgentKind::Shell => {
                    return Err("Side chat requires Claude, Codex, or an ACP agent".into());
                }
            };
            if !valid {
                return Err("invalid temporary Side chat launch".into());
            }
        }
        Ok(())
    }
    fn check_preconditions(&self) -> Result<(), String> {
        self.check_start_args()?;
        if self.start.label.len() > 256 {
            return Err("label exceeds 256 bytes".into());
        }
        crate::agent_update::check_not_updating_start(&self.home, &self.start)
    }
    pub fn prepare(mut self) -> Result<Self, String> {
        super::launch_plan::take_scope(&mut self)?;
        self.take_no_mcp_arg();
        if self.read_only
            && self.start.kind == AgentKind::Codex
            && !crate::caps::codex_sandbox_stays_read_only(&self.start.args)
        {
            return Err("read-only session cannot use writable sandbox flags".into());
        }
        self.check_preconditions()?;
        #[cfg(test)]
        if let Some(hook) = IN_PREPARE.take() {
            hook();
        }
        // Ticket 358: refused here, before any worktree exists; `start` reads it again under the lock.
        self.command = crate::approval::check_command(&self.home, self.start.kind)?;
        check_picks(&self.start)?;
        // v25f F10: a shell needs no project; none given starts it in the user's home (the window does not know $HOME).
        if self.start.kind == AgentKind::Shell && self.start.project.as_os_str().is_empty() {
            self.start.project = std::env::var_os("HOME").ok_or("no HOME")?.into();
        }
        self.project = fs::canonicalize(&self.start.project).map_err(|e| e.to_string())?;
        if !self.project.is_dir() {
            return Err("project is not a directory".into());
        }
        // Ticket 990: a start in a recorded worktree (`agent start --project <worktree>`, the orchestration guide's way)
        // belongs to that worktree's project, as one the window starts there with `folder`. Without this the tree drew
        // the worker as a project of its own, named by the worktree's folder.
        // The record is read without worktrees.lock, so a start never waits on a create that holds it (v1a-23).
        let mut recorded = false;
        if self.folder.is_none()
            && !self.start.worktree
            && self.start.resume.is_none()
            && self.config.is_none()
            && let Some(project) =
                recorded_worktree_project(&self.home, &self.settings, &self.project)
        {
            self.folder = Some(std::mem::replace(&mut self.project, project));
            self.start.project = self.project.clone();
            recorded = true;
        }
        // v2-2a: the folder the override names is the one the tab runs in (a link swapped in since is refused).
        if let Some((_, folder)) = &self.config
            && (self.start.kind != AgentKind::Shell
                || self.start.worktree
                || &self.project != folder)
        {
            return Err("invalid account login launch".into());
        }
        // v2-2b: an account by label from the registry only; a resumed conversation keeps the account it ran on.
        if self.config.is_none() {
            let agent = crate::accounts::agent_of(self.start.kind);
            let chosen = match (&self.start.account, agent) {
                (None, _) => None,
                (Some(_), None) => {
                    return Err("an account is only for claude or codex sessions".into());
                }
                // Ticket 451: "Your own", named (absent keeps a resumed conversation's account).
                (Some(label), Some(_)) if label.is_empty() => None,
                (Some(label), Some(agent)) => {
                    Some(crate::accounts::folder_by_label(&self.home, agent, label)?)
                }
            };
            let folder = match (self.resume_config.take(), agent) {
                // Ticket 451 step 2: a resume that names another account continues the conversation there. Its record
                // is copied below, once the conversation id has been checked.
                (Some(prior), Some(_))
                    if self.start.account.is_some()
                        && prior.as_ref() != chosen.as_ref().map(|(folder, _)| folder) =>
                {
                    self.carry_from = Some(prior);
                    chosen
                }
                (Some(Some(prior)), Some(agent)) => {
                    Some(crate::accounts::folder_again(&self.home, agent, &prior)?)
                }
                _ => chosen,
            };
            if let Some(((folder, label), agent)) = folder.zip(agent) {
                self.config = Some((crate::accounts::variable(agent), folder));
                self.account = Some(label);
            }
        } else if self.start.account.is_some() {
            return Err("invalid account login launch".into());
        }
        if self
            .start
            .resume
            .as_deref()
            .is_some_and(|s| !store::valid_id(s))
        {
            return Err("invalid resume session id".into());
        }
        if let Some(prior) = self.carry_from.take().filter(|_| !self.runtime.vaulted) {
            if self.start.kind != AgentKind::Claude {
                return Err("continuing on another account is for Claude sessions for now".into());
            }
            let id = self
                .start
                .resume
                .as_deref()
                .ok_or("no conversation to continue")?;
            let from = crate::accounts::config_home(self.start.kind, prior.as_deref())
                .ok_or("HOME missing")?;
            let to = crate::accounts::config_home(
                self.start.kind,
                self.config.as_ref().map(|(_, folder)| folder.as_path()),
            )
            .ok_or("HOME missing")?;
            crate::account_carry::claude(&from, &to, id)?;
        }
        super::launch_plan::metered::prepare(&mut self)?;
        self.cwd = self.project.clone();
        if let Some(folder) = &self.folder {
            if self.start.worktree || self.start.resume.is_some() {
                return Err("folder cannot be combined with worktree or resume".into());
            }
            self.cwd = if recorded {
                folder.clone()
            } else {
                managed_start_folder(&self.home, &self.settings, &self.project, folder)?
            };
        } else if let Some(cwd) = self.resume_cwd.clone() {
            self.cwd = cwd;
        } else if self.start.worktree {
            self.prepare_worktree()?;
        }
        self.version = match self.start.kind {
            AgentKind::Shell => None,
            AgentKind::Claude => {
                let program = agent_program("claude", self.command.as_ref());
                self.version_of(&program)?
            }
            AgentKind::Codex => {
                let program = agent_program("codex", self.command.as_ref());
                self.version_of(&program)?
            }
            AgentKind::Acp => None, // V2-4a
        };
        // v1b-11: HEAD of the folder the agent runs in, read here because prepare runs off the lock.
        self.start_commit = Some(crate::diff::start(&self.cwd));
        // Ticket 362: read here, off the lock. The row's reason needs it for every Claude session, owner's or not.
        let limits = self.claude_limits();
        self.bypass_disabled = limits.bypass_disabled;
        if self.start.kind == AgentKind::Claude {
            let config = self.config.as_ref().map(|(_, folder)| folder.as_path());
            self.ultracode = claude_modes::launched_ultracode(&self.start)
                .then_some(true)
                .or_else(|| crate::agent_permission::claude_ultracode(config, &self.cwd));
        }
        // Ticket 991 (B6 chip): a Codex or ACP start says its own mode below; a resumed row's earlier one is not this start's.
        if matches!(self.start.kind, AgentKind::Codex | AgentKind::Acp) {
            self.ran_mode = None;
        }
        // Ticket 1002 lane 1 (owner E1, E2): a Claude seat in the Home folder, or a start that carries the lock, runs in the
        // Settings > Permissions & Approvals mode with the lock's deny list and hook, on every path (window, resume, schedule, lead,
        // a session's child). A resume takes the chosen mode, never the footer's last one.
        let in_home = crate::home_lock::in_home(&self.home, &self.cwd);
        self.home_lock |= matches!(
            self.start.kind,
            AgentKind::Claude | AgentKind::Codex | AgentKind::Acp
        ) && in_home;
        if self.home_lock && !in_home {
            return Err("a session the chief of staff starts stays in the Home folder".into());
        }
        if self.home_lock && self.capped().is_some() {
            return Err(
                "Home sessions start only on their own Mac unless the machine has Full access"
                    .into(),
            );
        }
        super::launch_plan::prepare_scope(&mut self)?;
        self.settle_grants_and_lock(limits)?;
        super::launch_plan::apply_scope(&mut self)?;
        self.read_codex_sandbox();
        self.ask_codex()?;
        self.prepare_checkout_keys()?;
        Ok(self)
    }
    fn claude_limits(&self) -> crate::agent_permission::ClaudeLimits {
        let config = self.config.as_ref().map(|(_, folder)| folder.as_path());
        match self.start.kind {
            AgentKind::Claude => crate::agent_permission::claude_limits(config, &self.cwd),
            _ => Default::default(),
        }
    }
    fn settle_grants_and_lock(
        &mut self,
        limits: crate::agent_permission::ClaudeLimits,
    ) -> Result<(), String> {
        let (grants, acp_proved_args) = self.resolve_launch_grants()?;
        super::launch_plan::refresh_source(self, &grants)?;
        if self.home_lock {
            self.prepare_home_lock(limits)?;
        } else if self.permission.is_empty()
            && (self.owner
                || self.machine.is_some()
                || (self.owner_terminal && self.start.permission_mode.is_some()))
        {
            self.apply_permission(limits)?;
        } else if self.start.permission_mode.is_some() {
            return Err("operation not granted".into());
        }
        if self.start.kind == AgentKind::Acp && grants.native_mcp == crate::api::NativeMcp::Off {
            for arg in acp_proved_args {
                if !self.permission.contains(&arg) {
                    self.permission.push(arg);
                }
            }
        }
        self.settle_no_mcp(limits, &grants)?;
        self.read_own(limits);
        self.lower_to_starter();
        Ok(())
    }
    fn read_own(&mut self, limits: crate::agent_permission::ClaudeLimits) {
        let (kind, config) = (self.start.kind, self.own_config());
        let mode = crate::caps::resolve_own(kind, config.as_deref(), Some(&self.cwd));
        let args = [&self.permission[..], &self.approved_args, &self.start.args].concat();
        let args = without_mode_words(kind, &args);
        let read_only = kind == AgentKind::Codex
            && crate::codex_sandbox::read_only(&args, &self.cwd, config.as_deref());
        self.limit.own = Some((limits, mode, read_only));
        if kind == AgentKind::Claude {
            self.limit.below = crate::caps::below_ask(config.as_deref(), &self.cwd);
        }
    }
    /// The last step of a child's permission: the core's own words are taken out and written again, at most at the
    /// starter's mode, so that neither they nor the agent's own configuration put it above. A tighter result of the steps
    /// before stays. An agent's own words above it were refused before (`set_starter`); recorded and staffed ones go.
    fn lower_to_starter(&mut self) {
        let words = self.words(&self.start.args, self.limit.cap);
        (self.start.args, self.permission) = (words.args, words.permission);
        (self.approved_args, self.ran_mode) = (words.approved_args, words.ran_mode);
        self.home_mode = words.home_mode;
    }
    /// The words of this start with `args`, at most at `cap`.
    pub(super) fn words(&self, args: &[String], cap: PermissionChoice) -> Words {
        use crate::caps::{meet, ran_choice, rank, stated_mode};
        use PermissionChoice::Ask;
        let kind = self.start.kind;
        let mut to = Words {
            args: args.to_vec(),
            permission: self.permission.clone(),
            approved_args: self.approved_args.clone(),
            ran_mode: self.ran_mode.clone(),
            home_mode: self.home_mode,
            begins: None,
            previous: None,
        };
        if cap == PermissionChoice::FullAccess {
            return to;
        }
        if kind == AgentKind::Acp {
            // Its words are the agent's own: `spawn_acp` holds them, and the running agent, to `cap`.
            if rank(ran_choice(to.ran_mode.as_deref())) > rank(cap) {
                to.ran_mode = crate::agent_permission::acp_mode_name(cap).map(String::from);
            }
            return to;
        }
        super::start::limit::strip_above(kind, &mut to.args, cap);
        // A Home seat's lock states its mode itself: only its first two words and its hook depend on it.
        if self.home_lock {
            super::start::limit::strip_above(kind, &mut to.approved_args, cap);
            let stated = stated_mode(kind, &[&to.permission]);
            let above = stated.is_some_and(|mode| rank(mode) > rank(cap));
            let mode = self.home_mode.unwrap_or(crate::home_lock::Mode::Full);
            let lower = super::start::limit::home_mode(mode, cap);
            if kind == AgentKind::Codex && above {
                let words = without_mode_words(kind, &to.permission);
                to.permission = [crate::agent_permission::home_codex_args(), words].concat();
                to.ran_mode = Some("ask".into());
            } else if above || self.home_mode.is_some_and(|mode| mode != lower) {
                let mut words = crate::home_lock::args(lower, &[], false);
                words.truncate(2);
                words.extend(without_mode_words(kind, &to.permission));
                to.ran_mode = crate::agent_permission::claude_start_mode(&words).map(String::from);
                (to.permission, to.home_mode) = (words, Some(lower));
            }
            return to;
        }
        let codex = kind == AgentKind::Codex;
        let args = before_prompt(kind, &to.args);
        let core = [&to.permission[..], &to.approved_args[..]].concat();
        let all = [&core[..], args].concat();
        let own = self.limit.own;
        let (limits, own, own_read_only) = own.unwrap_or((Default::default(), Ask, true));
        let stated = crate::codex_sandbox::stated(&all).unwrap_or(own_read_only);
        let read_only = codex && (self.limit.read_only || stated);
        let named = [&core[..], args].map(|words| stated_mode(kind, &[words]));
        let mode = named.into_iter().flatten().reduce(meet).unwrap_or(own);
        // No other mode of Codex keeps a read-only sandbox.
        let mode = meet(if read_only { Ask } else { cap }, mode);
        let mut words = crate::agent_permission::launch_args(kind, mode, &[], false, limits);
        words.retain(|word| word != ALLOW_SKIP);
        if codex {
            // Codex takes each option once: what the caller states already is left out.
            let has = |flag: &str| args.iter().any(|a| a.starts_with(flag));
            let left = |words: &&[String]| match words[0].as_str() {
                "-a" => !has("-a") && !has("--ask-for-approval"),
                "-s" => !has("-s") && !has("--sandbox"),
                "--approve-for-me" => !has("--approve-for-me"),
                _ => true,
            };
            words = words.chunks(2).filter(left).flatten().cloned().collect();
            if read_only && let Some(at) = words.iter().position(|w| w == "workspace-write") {
                words[at] = "read-only".into();
            }
        } else if core.windows(2).any(|w| w == ["--permission-mode", "plan"]) {
            words = vec!["--permission-mode".into(), "plan".into()];
        }
        if rank(ran_choice(to.ran_mode.as_deref())) > rank(mode) {
            let codex_mode = crate::agent_permission::codex_mode(mode, &[]).filter(|_| codex);
            let ran = codex_mode.or_else(|| crate::agent_permission::claude_start_mode(&words));
            to.ran_mode = ran.map(String::from);
        }
        words.extend(without_mode_words(kind, &to.permission));
        to.permission = words;
        to.approved_args = without_mode_words(kind, &to.approved_args);
        to
    }
    /// The mode that the core's own words state. Codex takes each option once, so there the caller's words count when the
    /// core left the mode to them; Claude can read a caller's word as the value of another option.
    #[cfg(test)]
    pub(super) fn stated_mode(&self) -> Option<PermissionChoice> {
        let stated = |parts: &[&[String]]| crate::caps::stated_mode(self.start.kind, parts);
        stated(&[&self.permission, &self.approved_args])
            .or_else(|| stated(&[&self.start.args]).filter(|_| self.start.kind == AgentKind::Codex))
    }
    /// The configuration folder this start's agent reads: its account's, or a paid Codex seat's own.
    fn own_config(&self) -> Option<PathBuf> {
        if self.start.kind == AgentKind::Codex && self.runtime.paid.is_some() {
            return self.effective_codex_home().map(Path::to_owned);
        }
        self.config.as_ref().map(|(_, folder)| folder.clone())
    }
    pub(super) fn resolve_launch_grants(
        &mut self,
    ) -> Result<(crate::api::EffectiveGrants, Vec<String>), String> {
        let (effective, acp_proved_args) = self.resolve_launch_grants_with(&self.settings, true)?;
        self.effective_grants = Some(effective.clone());
        Ok((effective, acp_proved_args))
    }
    pub(super) fn resolve_launch_grants_with(
        &self,
        settings: &Settings,
        allow_probe: bool,
    ) -> Result<(crate::api::EffectiveGrants, Vec<String>), String> {
        let legacy_off = settings
            .features
            .get(crate::home_lock::CONNECTORS_OFF_KEY)
            .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false));
        let side = self.start.args.iter().any(|a| a == SIDE_CHAT_ARG);
        let effective_bot = self.teammate.as_deref().or(self.grants_bot.as_deref());
        let (bot_private, bot_grants, skills) = match effective_bot {
            Some(bid) => {
                let reach = crate::team::reach::load(&self.home, bid)?;
                let grants = crate::team::grants::load(&self.home, bid)?.unwrap_or_default();
                let skills =
                    crate::team::bot_skills::list_bot_skill_names(&self.home.join("team"), bid);
                (reach.map(|r| r.private), grants, skills)
            }
            None => (None, Default::default(), Vec::new()),
        };
        let (mut sealed_servers, project_servers) = if self.home_lock {
            (
                crate::extensions::sealed_home_only_names(&self.home)
                    .into_iter()
                    .collect(),
                Vec::new(),
            )
        } else {
            let project = fs::canonicalize(&self.project).unwrap_or_else(|_| self.project.clone());
            let scoped = crate::extensions::own_server_names_for(&self.home, &project);
            (scoped.clone(), scoped)
        };
        let skills = super::launch_plan::scope_inputs(self, skills, &mut sealed_servers)?;
        let (acp_variant, acp_isolation_proved, acp_proved_args) = if self.start.kind
            == AgentKind::Acp
        {
            let name = self.start.args.first().map(String::as_str).unwrap_or("");
            let variant = crate::acp::isolation::identify_variant(&self.home, name);
            let mut proved = crate::acp::isolation::proved_isolation_args(&self.home, &variant.key);
            if allow_probe
                && proved.is_none()
                && self.home_lock
                && !name.is_empty()
                && let Ok(rec) = crate::acp::isolation::probe_and_record(&self.home, name)
                && rec.proved_mcp_off
            {
                proved = Some(rec.proved_args);
            }
            (variant.label, proved.is_some(), proved.unwrap_or_default())
        } else {
            (String::new(), false, Vec::new())
        };
        let mut parent_grants = self.parent_grants.clone();
        if self.teammate.is_some()
            && let Some(pg) = parent_grants.as_mut()
        {
            // A teammate seat takes skills from its own `team/<bot>/skills` (never intersected
            // with a lead parent's skills); hand-off caps them to the source row's recorded skills.
            pg.skills = match &self.handoff_skills_cap {
                Some(cap) => skills
                    .iter()
                    .filter(|s| cap.contains(*s))
                    .cloned()
                    .collect(),
                None => skills.clone(),
            };
        }
        let input = nunchiro_safety::grants::LaunchGrantsInput {
            kind: self.start.kind,
            home_lock: self.home_lock,
            is_bot: effective_bot.is_some(),
            bot_private,
            bot_mcp: bot_grants.mcp,
            bot_native_mcp: bot_grants.native_mcp,
            bot_home_connectors: bot_grants.home_connectors,
            sealed_servers,
            project_servers,
            session_preset_servers: self.session_preset_mcp.clone(),
            skills,
            legacy_home_connectors_off: legacy_off,
            request_no_mcp: self.no_mcp || (side && !self.home_lock),
            explicit_no_mcp: self.explicit_no_mcp,
            acp_variant,
            acp_isolation_proved,
            parent_grants,
        };
        let resolved =
            nunchiro_safety::grants::resolve_launch_grants(&input).map_err(|e| e.to_string())?;
        let mut grants = resolved.effective;
        super::launch_plan::limit_scope(self, &mut grants)?;
        Ok((grants, acp_proved_args))
    }
    fn prepare_home_lock(
        &mut self,
        limits: crate::agent_permission::ClaudeLimits,
    ) -> Result<(), String> {
        match self.start.kind {
            AgentKind::Claude => self.prepare_claude_home_lock(),
            AgentKind::Codex | AgentKind::Acp => self.prepare_daily_home_lock(limits),
            AgentKind::Shell => Err(
                "a Home seat starts only Claude, Codex, or ACP sessions (they carry its lock)"
                    .into(),
            ),
        }
    }
    pub(super) fn prepare_claude_home_lock(&mut self) -> Result<(), String> {
        let grants = self.effective_grants.clone().unwrap_or_default();
        let side = self.start.args.iter().any(|a| a == SIDE_CHAT_ARG);
        let approved = match &self.command {
            Some(command) if self.owner && !side => command.args().to_vec(),
            _ => vec![],
        };
        if let Some(flag) = crate::home_lock::widening(&approved)
            .or_else(|| crate::home_lock::widening(&self.start.args).filter(|_| !side))
        {
            return Err(format!(
                "{flag}: a Home seat runs with the mode in Settings > Permissions & Approvals and its lock; this argument is not taken"
            ));
        }
        if self.start.permission_mode.is_some() {
            return Err(
                "permission_mode: a Home seat runs with the mode in Settings > Permissions & Approvals and its lock; this argument is not taken"
                    .into(),
            );
        }
        self.approved_args = approved;
        let strict_empty =
            grants.native_mcp == crate::api::NativeMcp::Off && grants.mcp_servers.is_empty();
        let strict_only =
            grants.native_mcp == crate::api::NativeMcp::Off && !grants.mcp_servers.is_empty();
        let servers = home_deny_servers_for_grants(&self.home, &grants);
        let stored = self.settings.features.get(crate::home_lock::MODE_KEY);
        let mode = crate::home_lock::effective(crate::home_lock::mode(stored), self.owner);
        let mode = match side {
            true => crate::home_lock::Mode::Ask, // a side chat's plan mode stays
            false => super::start::limit::home_mode(mode, self.limit.cap),
        };
        if !self.allow_full_access()
            && matches!(
                mode,
                crate::home_lock::Mode::Full | crate::home_lock::Mode::FullShell
            )
        {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        let mut args = crate::home_lock::args(mode, &servers, strict_empty);
        if strict_only {
            args.push("--strict-mcp-config".into());
        }
        self.permission = if side { args[2..].to_vec() } else { args };
        self.home_mode = Some(mode);
        self.ran_mode = (!side)
            .then(|| crate::agent_permission::claude_start_mode(&self.permission))
            .flatten()
            .map(String::from);
        Ok(())
    }
    /// A Home Codex seat's permission, approved and start arguments without any that states a permission.
    pub(super) fn strip_codex_stated_args(&mut self) {
        for args in [
            &mut self.permission,
            &mut self.approved_args,
            &mut self.start.args,
        ] {
            crate::agent_permission::strip_codex_stated(args);
            strip_codex_bypass_args(args);
            strip_codex_auto_args(args);
        }
    }
    pub(super) fn prepare_daily_home_lock(
        &mut self,
        limits: crate::agent_permission::ClaudeLimits,
    ) -> Result<(), String> {
        // A resume of a conversation that still runs changes nothing, the seat's own Codex home included.
        if self.conversation_running {
            return Err("conversation is already running".into());
        }
        if self.start.permission_mode.is_some() {
            return Err(
                "permission_mode: a Home seat runs with its Home lock; a custom permission mode is not taken"
                    .into(),
            );
        }
        crate::sandbox::daily::require_daily_seatbelt().map_err(home_refusal)?;
        if self.start.kind == AgentKind::Codex {
            // Every stated permission goes, so none decides; then the seat's own, whoever starts it. An owner's start
            // reads its approved arguments again (`apply_permission`), so they go once more after it.
            self.strip_codex_stated_args();
            if self.owner || self.machine.is_some() {
                self.apply_permission(limits)?;
                self.strip_codex_stated_args();
            }
            self.permission = crate::agent_permission::home_codex_args();
            self.ran_mode = Some("ask".into());
        }
        if self.start.kind == AgentKind::Acp && (self.owner || self.machine.is_some()) {
            self.apply_acp_permission()?;
        }
        let acp_agent = (self.start.kind == AgentKind::Acp)
            .then(|| self.start.args.first().map(String::as_str))
            .flatten();
        let account_dir = self.config.as_ref().map(|(_, dir)| dir.as_path());
        let granted =
            load_granted_folders(&self.home, &self.grant_source_ids, &self.inherited_folders);
        let mut spec = crate::sandbox::DailyLock::for_home(
            &self.home,
            self.start.kind,
            acp_agent,
            account_dir,
            granted,
        );
        spec.read_only =
            self.read_only || crate::caps::launched_read_only(self.start.kind, &self.start.args);
        if self.start.kind == AgentKind::Codex {
            // Codex opens its SQLite state, installation id and lock folders read-write at its home root, which the
            // lock keeps closed for the shared home: the seat runs on its own copy of the sign-in and config.
            // A locked Home Codex seat ALWAYS loses the owner's own Codex MCP servers; only granted sealed servers
            // are mounted via explicit `-c mcp_servers.*` flags (never touching ~/.codex).
            let key = self.codex_seat_key.as_deref().unwrap_or(&self.id);
            let made = crate::sandbox::daily::seat_codex_home(&self.home, key)
                .is_some_and(|dir| fs::symlink_metadata(dir).is_err());
            let source = self.codex_source_home(account_dir);
            let made_home = crate::sandbox::daily::prepare_seat_codex_home_with_mcp(
                &self.home,
                key,
                source.as_deref(),
                true,
            );
            crate::sandbox::daily::empty_seat_trash(&self.home, key); // off the registry lock
            spec.codex_home = Some(made_home.map_err(home_refusal)?);
            self.seat_home_made = made.then(|| key.to_string());
        }
        // Fail closed off the registry lock: a start whose profile cannot be made or applied is refused.
        crate::sandbox::daily::check_daily_start(&spec, &self.home, &self.id)
            .map_err(home_refusal)?;
        self.daily_sandbox = Some(spec);
        Ok(())
    }
    fn prepare_vault_claude(&self) -> Result<PathBuf, String> {
        let dir = self.runtime.claude_vault_dir(&self.home)?;
        store::private_dir(&self.home.join("vault-seats"))?;
        store::private_dir(&dir)?;
        let state = dir.join(".claude.json");
        if !state
            .try_exists()
            .map_err(|_| "skill_scope_invalid: cannot check Claude settings")?
        {
            store::atomic_write(&state, br#"{"hasCompletedOnboarding":true,"theme":"dark"}"#)?;
        }
        Ok(dir)
    }

    /// ORCH-2 K4 (§3.4) & Amendment 1 (§1.4): computes checkout keys (for writers) or read-only
    /// Seatbelt checkout spec (for read-only seats) outside both registry and ledger locks,
    /// sharing one `CHECKOUT_KEYS_BUDGET` deadline and failing closed on budget exhaustion.
    /// ACP Side chats always enforce read-only Seatbelt fail-closed.
    pub(crate) fn prepare_checkout_keys(&mut self) -> Result<(), String> {
        self.prepare_checkout_keys_within(Instant::now() + CHECKOUT_KEYS_BUDGET)
    }

    pub(crate) fn prepare_checkout_keys_within(&mut self, deadline: Instant) -> Result<(), String> {
        if self.start.kind == AgentKind::Shell {
            return Ok(());
        }
        let is_ro =
            self.read_only || crate::caps::launched_read_only(self.start.kind, &self.start.args);
        if is_ro {
            if let Some(spec) = self.daily_sandbox.as_mut() {
                spec.read_only = true;
                return Ok(());
            }
            if self.runtime.vaulted
                || self.is_acp_side_chat()
                || crate::sandbox::seatbelt_enabled(&self.settings.features)
            {
                let canon_home = fs::canonicalize(&self.home).unwrap_or_else(|_| self.home.clone());
                let canon_cwd = fs::canonicalize(&self.cwd).unwrap_or_else(|_| self.cwd.clone());
                if !canon_home.starts_with(&canon_cwd) {
                    let account_dir = self.config.as_ref().map(|(_, d)| d.as_path());
                    let mut spec = crate::sandbox::ReadOnlyCheckout::discover_within(
                        &self.cwd,
                        &self.home,
                        account_dir,
                        deadline,
                    )?;
                    if self.runtime.vaulted {
                        spec.no_outbound = true;
                        spec.agent_config_dirs.clear();
                        spec.cargo_target_dir = None;
                        let dir = if self.start.kind == AgentKind::Codex {
                            self.effective_codex_home()
                                .ok_or(crate::library::plan::NO_CODEX)?
                                .to_path_buf()
                        } else {
                            self.prepare_vault_claude()?
                        };
                        spec.home_writable.push(dir);
                    } else {
                        spec.home_writable
                            .push(self.home.join("artifacts").join(&self.id));
                    }
                    spec.home_writable
                        .push(super::refresh::ended_marker(&self.home, &self.id));
                    self.readonly_sandbox = Some(spec);
                }
            }
            if self.runtime.vaulted
                && (self.readonly_sandbox.is_none() || !crate::sandbox::seatbelt_available())
            {
                return Err(crate::library::plan::REFUSED.into());
            }
            return self.check_acp_side_chat_sandbox();
        }
        let key = crate::ledger::checkout_key_within(&self.cwd, deadline);
        if let Err(ref e) = key
            && crate::ledger::is_checkout_timeout(e, deadline)
        {
            return Err(e.clone());
        }
        self.checkout_key = Some(key);
        match crate::ledger::Ledger::open(&self.home).list() {
            Ok(all) => {
                self.worktree_keys = crate::ledger::open_worktree_keys_within(&all, deadline)?;
            }
            // Only a start that is checked against the other writers needs them, and it is refused with this.
            Err(e) => self.checkout_key = Some(Err(e)),
        }
        Ok(())
    }
    pub(crate) fn is_acp_side_chat(&self) -> bool {
        self.start.kind == AgentKind::Acp && self.start.args.iter().any(|a| a == SIDE_CHAT_ARG)
    }
    /// Fails closed when an ACP Side chat cannot enforce macOS read-only Seatbelt.
    pub(crate) fn check_acp_side_chat_sandbox(&self) -> Result<(), String> {
        if !self.is_acp_side_chat() || self.daily_sandbox.is_some() {
            return Ok(());
        }
        if !crate::sandbox::seatbelt_available() {
            return Err("ACP Side chat requires macOS Seatbelt read-only enforcement".into());
        }
        let Some(spec) = self.readonly_sandbox.as_ref() else {
            return Err(
                "ACP Side chat cannot run read-only when Nunchiro home is inside the project folder"
                    .into(),
            );
        };
        crate::sandbox::readonly_checkout_policy(spec)?;
        Ok(())
    }
    /// Applies stored `agents.permission` startup mode for an ACP session, respecting `read_only`,
    /// Home lock (`<= AcceptEdits`), machine link caps, and the `Allow Full access` lock.
    pub(super) fn apply_acp_permission(&mut self) -> Result<(), String> {
        let Some(acp_agent) = self.start.args.first().map(String::as_str) else {
            return Ok(());
        };
        let stored = self
            .settings
            .features
            .get(crate::agent_permission::FEATURE_KEY);
        let mut choice = crate::agent_permission::stored_acp_choice(stored, acp_agent);
        if let Some(requested) = self.named_mode() {
            let req = crate::caps::canonical::to_choice(requested);
            choice = if self.names_new_mode() {
                super::launch_plan::permission(self, req)
            } else if choice == PermissionChoice::Own {
                req
            } else if !self.allow_full_access() && choice == PermissionChoice::FullAccess {
                crate::caps::meet(PermissionChoice::Auto, req)
            } else {
                crate::caps::meet(choice, req)
            };
        }
        // The default is no choice: a mode named for this start replaces it, and it gives a Home seat nothing.
        if self.start.permission_mode.is_none() && !self.home_lock {
            choice = crate::agent_permission::starting_acp_choice(stored, acp_agent);
        }
        if self.read_only {
            choice = PermissionChoice::Own;
        } else if self.home_lock {
            let cap = crate::machines::MachineAccess::AutoAcceptEdits;
            if choice != PermissionChoice::Own {
                choice = crate::agent_permission::capped_choice(cap, choice);
            }
        } else if let Some(access) = self.capped()
            && choice != PermissionChoice::Own
        {
            choice = crate::agent_permission::capped_choice(access, choice);
        }
        if choice == PermissionChoice::FullAccess && !self.allow_full_access() {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        let supports_skip = crate::acp::supports_skip_permissions_for_name(&self.home, acp_agent);
        if choice == PermissionChoice::FullAccess && !supports_skip {
            choice = PermissionChoice::Auto;
        }
        // Auto for a new Gemini chat is not a limit on an existing chat.
        self.limit.restore_full = supports_skip
            && crate::agent_permission::default_acp(acp_agent) == PermissionChoice::Auto
            && matches!(choice, PermissionChoice::Auto | PermissionChoice::Own)
            && self.start.permission_mode.is_none()
            && !self.home_lock
            && !self.read_only
            && self.capped().is_none()
            && self.allow_full_access();
        self.permission = crate::agent_permission::acp_launch_args(choice, &[], supports_skip);
        let plan = Some(crate::api::CanonicalMode::Plan);
        self.ran_mode = if choice == PermissionChoice::Ask && self.named_mode() == plan {
            plan.map(crate::api::CanonicalMode::as_str) // a choice has no Plan
        } else {
            crate::agent_permission::acp_mode_name(choice)
        }
        .map(String::from);
        Ok(())
    }
    fn named_mode(&self) -> Option<crate::api::CanonicalMode> {
        self.start.permission_mode.map(crate::api::StartMode::mode)
    }
    /// Whether the user picked a mode for a new conversation on this Mac. The setting is its start value then, no limit.
    /// It stays one for a start from another Mac, for a mode that the window only keeps, and for words of the agent,
    /// typed or saved, which can continue an earlier conversation. A Lead takes other words (`starts_lead`).
    fn names_new_mode(&self) -> bool {
        let (kind, lead) = (self.start.kind, self.limit.starts_lead);
        let typed = self.start.args.iter().skip((kind == AgentKind::Acp).into());
        (self.owner || self.owner_terminal)
            && self.machine.is_none()
            && (lead || self.start.resume.is_none())
            && (self.start.permission_mode).is_some_and(crate::api::StartMode::is_picked)
            && typed.chain(&self.approved_args).all(|word| match lead {
                true => !continues_word(kind, word),
                false => word.starts_with("--nunchiro-"),
            })
    }
    /// The permission of an owner's start (ticket 362), or of a start another Mac's owner sent (`machine_start`): the
    /// stored choice at Full access, else capped by the machine's access (`agent_permission::capped_args`). Approved
    /// command arguments go to the owner's starts only (the relay is that Mac's owner); a forwarded agent never gets them.
    fn apply_permission(
        &mut self,
        mut limits: crate::agent_permission::ClaudeLimits,
    ) -> Result<(), String> {
        if self.start.kind == AgentKind::Acp {
            return self.apply_acp_permission();
        }
        let Some(agent) = crate::agent_permission::agent_key(self.start.kind) else {
            return Ok(());
        };
        // An internal Codex session keeps the Ask mode `settle_no_mcp` gives, also when the owner resumes it; a capped
        // machine's start is capped all the same.
        if self.no_mcp && self.start.kind == AgentKind::Codex {
            if self.start.permission_mode.is_some() {
                return Err(
                    "permission_mode: an internal no-MCP Codex session runs in Ask mode; a custom permission mode is not taken"
                        .into(),
                );
            }
            if self.capped().is_none() {
                return Ok(());
            }
        }
        let side = self.start.args.iter().any(|a| a == SIDE_CHAT_ARG);
        // Owner starts only, as with the stored permission: an approved argument may be a skip flag, which a session
        // caller's child must not reach (`reaches_skip`), and a side chat stays read-only.
        if !side
            && (self.owner || (self.machine.is_some() && self.owner_terminal))
            && let Some(command) = &self.command
        {
            self.approved_args = command.args().to_vec();
            self.limit.typed |= !self.approved_args.is_empty(); // before a step folds them into the permission
            self.picks_over_saved_mode();
        }
        let allow_full = self.allow_full_access();
        if !allow_full
            && (crate::caps::names_bypass(&self.approved_args).is_some()
                || widens_above_auto(self.start.kind, &self.approved_args))
        {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        if self.runtime.vaulted && self.start.kind == AgentKind::Claude {
            return super::launch_plan::clamp_vault_claude(self);
        }
        let stored = self
            .settings
            .features
            .get(crate::agent_permission::FEATURE_KEY);
        let explicit = crate::agent_permission::has_stored_choice(stored, agent);
        let stored_choice = crate::agent_permission::stored_choice(stored, agent);
        let mut choice = super::launch_plan::permission(self, stored_choice);
        // A Codex Home seat runs at Accept edits or lower: a stored Full access, Auto or Codex's own setting comes
        // down to it; Ask stays Ask.
        if self.home_lock && self.start.kind == AgentKind::Codex {
            let cap = crate::machines::MachineAccess::AutoAcceptEdits;
            choice = crate::agent_permission::capped_choice(cap, choice);
        }
        let user = [&self.approved_args[..], &self.start.args[..]].concat();
        if !side && let Some(requested) = self.named_mode() {
            return self.apply_typed_permission(requested, choice, &user, limits);
        }
        if let Some(access) = self.capped() {
            self.permission = crate::agent_permission::capped_args(
                self.start.kind,
                access,
                choice,
                &user,
                limits,
            )?;
            self.ran_mode = match self.start.kind {
                AgentKind::Codex => crate::agent_permission::codex_mode(
                    crate::agent_permission::capped_choice(access, choice),
                    &[],
                ),
                _ => crate::agent_permission::claude_start_mode(&self.permission),
            }
            .map(String::from);
            return Ok(());
        }
        if !allow_full && !side {
            let resuming_bypass = self.start.kind == AgentKind::Claude
                && self.ran_mode.as_deref() == Some("bypass permissions");
            if resuming_bypass {
                return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
            }
            if choice == PermissionChoice::FullAccess {
                if explicit {
                    return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
                }
                // Absent stored choice defaults to Full access when unlocked; step down cleanly to Auto when locked.
                choice = PermissionChoice::Auto;
            } else if choice == PermissionChoice::Own {
                // Own passes no flag, so the agent's own config decides; `resolve_own` reads `Ask` on any doubt (a
                // profile, `dontAsk`, an unreadable layer), which fails open here. Explicit Auto flags instead.
                choice = PermissionChoice::Auto;
            }
            // Keep `--allow-dangerously-skip-permissions` out of Claude's cycle while Allow Full access is off.
            limits.bypass_disabled = true;
        }
        self.set_launch_permission(choice, &user, side, limits);
        Ok(())
    }
    fn set_launch_permission(
        &mut self,
        choice: PermissionChoice,
        user: &[String],
        side: bool,
        limits: crate::agent_permission::ClaudeLimits,
    ) {
        let resumed = self
            .ran_mode
            .as_deref()
            .filter(|_| self.start.kind == AgentKind::Claude && !side)
            .and_then(|ran| crate::agent_permission::claude_resume_args(ran, choice, user, limits));
        self.permission = resumed.unwrap_or_else(|| {
            crate::agent_permission::launch_args(self.start.kind, choice, user, side, limits)
        });
        if self.start.kind == AgentKind::Codex && !side {
            self.ran_mode = crate::agent_permission::codex_mode(choice, user).map(String::from);
        }
        // Look 1117 v9 N-S3-3: a new Claude start names its mode before the first footer (a trust question, then a
        // turn, can hide it for the whole first turn).
        if self.start.kind == AgentKind::Claude && !side && self.ran_mode.is_none() {
            self.ran_mode =
                crate::agent_permission::claude_start_mode(&self.permission).map(String::from);
        }
    }
    /// Applies a typed `StartSession.permission_mode` without raw CLI flags in `start.args`,
    /// preserving `ran_mode`, handoff ceilings, and Nunchiro's Codex hooks while enforcing
    /// `Allow Full access` and machine caps, and the stored choice where it is a limit (`names_new_mode`).
    fn apply_typed_permission(
        &mut self,
        requested: crate::api::CanonicalMode,
        choice: PermissionChoice,
        user: &[String],
        mut limits: crate::agent_permission::ClaudeLimits,
    ) -> Result<(), String> {
        use crate::api::CanonicalMode;
        let allow_full = self.allow_full_access();
        let most = match self.names_new_mode() {
            true => super::launch_plan::permission(self, PermissionChoice::FullAccess),
            false => choice,
        };
        if !allow_full && requested == CanonicalMode::FullAccess {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        if let Some(access) = self.capped() {
            // Verify user args do not also state their own permission past the cap.
            let _ = crate::agent_permission::capped_args(
                self.start.kind,
                access,
                choice,
                user,
                limits,
            )?;
            let cap = crate::agent_permission::capped_choice(access, most);
            let req_choice = crate::caps::canonical::to_choice(requested);
            if requested == CanonicalMode::FullAccess
                || crate::caps::rank(req_choice) > crate::caps::rank(cap)
            {
                return Err(
                    "this machine is capped below Full access; the requested permission mode exceeds its cap"
                        .into(),
                );
            }
            limits.bypass_disabled = true;
            self.bypass_disabled = true;
            match self.start.kind {
                AgentKind::Codex => {
                    self.permission = crate::agent_permission::codex_canonical_args(requested, &[]);
                    self.ran_mode = crate::agent_permission::codex_canonical_mode(requested, &[])
                        .map(String::from);
                }
                AgentKind::Claude => {
                    let mut args = crate::agent_permission::claude_canonical_args(
                        requested,
                        choice,
                        &[],
                        limits,
                    );
                    args.retain(|a| a != crate::agent_permission::ALLOW_SKIP);
                    self.permission = args;
                    self.ran_mode = crate::agent_permission::claude_start_mode(&self.permission)
                        .map(String::from);
                }
                _ => {}
            }
            return Ok(());
        }
        if !allow_full {
            limits.bypass_disabled = true;
            self.bypass_disabled = true;
        }
        let cap = match most {
            PermissionChoice::Ask => CanonicalMode::Manual,
            PermissionChoice::AcceptEdits if self.start.kind == AgentKind::Codex => {
                CanonicalMode::Manual
            }
            PermissionChoice::AcceptEdits => CanonicalMode::AcceptEdits,
            PermissionChoice::Auto => CanonicalMode::Auto,
            PermissionChoice::FullAccess | PermissionChoice::Own if !allow_full => {
                CanonicalMode::Auto
            }
            PermissionChoice::FullAccess | PermissionChoice::Own => CanonicalMode::FullAccess,
        };
        let effective = crate::caps::canonical::stricter(requested, cap);
        match self.start.kind {
            AgentKind::Codex => {
                self.permission = crate::agent_permission::codex_canonical_args(effective, user);
                self.ran_mode = crate::agent_permission::codex_canonical_mode(effective, user)
                    .map(String::from);
            }
            AgentKind::Claude => {
                self.permission =
                    crate::agent_permission::claude_canonical_args(effective, choice, user, limits);
                self.ran_mode =
                    crate::agent_permission::claude_start_mode(&self.permission).map(String::from);
            }
            _ => {}
        }
        Ok(())
    }
    /// The machine's access when it is below Full access (or clamped from Full access to Auto while locked): then the cap applies.
    pub(super) fn capped(&self) -> Option<crate::machines::MachineAccess> {
        self.effective_machine_access().and_then(|a| {
            let eff =
                if a == crate::machines::MachineAccess::FullAccess && !self.allow_full_access() {
                    crate::machines::MachineAccess::Auto
                } else {
                    a
                };
            (eff != crate::machines::MachineAccess::FullAccess).then_some(eff)
        })
    }
    /// A side chat outside Home and every launch requiring `native_mcp == Off` isolates native MCPs:
    /// Claude via `--strict-mcp-config`, Codex via a per-seat `CODEX_HOME` with `[mcp_servers]`
    /// stripped (never fragile `-c` server deletion or editing `~/.codex/config.toml`).
    fn settle_no_mcp(
        &mut self,
        limits: crate::agent_permission::ClaudeLimits,
        grants: &crate::api::EffectiveGrants,
    ) -> Result<(), String> {
        let side = self.start.args.iter().any(|a| a == SIDE_CHAT_ARG);
        let asked_mode = self.no_mcp;
        if !self.home_lock
            && self.explicit_no_mcp
            && self.start.kind == AgentKind::Acp
            && grants.native_mcp != crate::api::NativeMcp::Off
        {
            return Err(
                "this ACP runtime does not support --no-mcp isolation (native MCP isolation is not proved)"
                    .into(),
            );
        }
        let explicit_no_mcp = !self.home_lock
            && (self.no_mcp || side)
            && (self.start.kind != AgentKind::Acp
                || grants.native_mcp == crate::api::NativeMcp::Off);
        let isolate_native =
            explicit_no_mcp || (!self.home_lock && grants.native_mcp == crate::api::NativeMcp::Off);
        // Preserve `Session::no_mcp` strictly for explicit NO_MCP_ARG / non-Home side chat so
        // bots with `native_mcp: off` + explicit sealed grants keep their grants across restarts.
        self.no_mcp = explicit_no_mcp;
        if isolate_native {
            match self.start.kind {
                AgentKind::Claude => {
                    if !self.permission.iter().any(|a| a == "--strict-mcp-config") {
                        self.permission.push("--strict-mcp-config".into());
                    }
                }
                AgentKind::Codex => {
                    self.prepare_isolated_codex_home()?;
                }
                AgentKind::Shell | AgentKind::Acp => {}
            }
            // In the permission, not the arguments (`take_no_mcp_arg`): a Codex seat the core staffs states its mode here.
            if asked_mode && self.start.kind == AgentKind::Codex {
                let stated = [
                    &self.permission[..],
                    &self.approved_args[..],
                    &self.start.args[..],
                ]
                .concat();
                let mode = crate::agent_permission::internal_codex_mode(&stated);
                if !mode.is_empty() {
                    self.ran_mode = Some("ask".into()); // the chip names the mode it starts in (ticket 991)
                }
                self.permission.extend(mode);
            }
            // A start that is not the owner's (a lead's resume) names Claude's mode too: the one the session last
            // showed when it is manual, Accept edits or plan, else manual. Never Claude's own default, never Skip.
            let named =
                |a: &String| a == "--permission-mode" || a.starts_with("--permission-mode=");
            if self.start.kind == AgentKind::Claude
                && !self.owner
                && ![
                    &self.permission[..],
                    &self.approved_args[..],
                    &self.start.args[..],
                ]
                .concat()
                .iter()
                .any(named)
            {
                let (mode, shown) = match self.ran_mode.as_deref() {
                    Some("accept edits") => ("acceptEdits", "accept edits"),
                    Some("plan") => ("plan", "plan"),
                    _ => ("manual", "manual"),
                };
                self.permission
                    .extend(["--permission-mode".into(), mode.into()]);
                self.ran_mode = Some(shown.into());
            }
        }
        self.apply_locked_fallback(limits)
    }
    pub(super) fn codex_source_home(&self, account_dir: Option<&Path>) -> Option<PathBuf> {
        if let Some(seat) = &self.runtime.paid {
            return seat.codex.clone();
        }
        codex_source_home_for(account_dir)
    }
    pub(super) fn prepare_isolated_codex_home(&mut self) -> Result<(), String> {
        // A rejected resume must not scrub the running seat's skills or authentication.
        if self.conversation_running {
            return Err("conversation is already running".into());
        }
        if self.effective_codex_home().is_some() {
            return Ok(());
        }
        let key = self.codex_seat_key.as_deref().unwrap_or(&self.id);
        let made = crate::sandbox::daily::seat_codex_home(&self.home, key)
            .is_some_and(|dir| fs::symlink_metadata(dir).is_err());
        let account_dir = self.config.as_ref().map(|(_, dir)| dir.as_path());
        let source = self.codex_source_home(account_dir);
        let made_home = crate::sandbox::daily::prepare_seat_codex_home_with_mcp(
            &self.home,
            key,
            source.as_deref(),
            self.no_mcp
                || self
                    .effective_grants
                    .as_ref()
                    .is_none_or(|g| g.native_mcp == crate::api::NativeMcp::Off),
        )?;
        crate::sandbox::daily::empty_seat_trash(&self.home, key);
        self.isolated_codex_home = Some(made_home);
        if self.seat_home_made.is_none() && made {
            self.seat_home_made = Some(key.to_string());
        }
        Ok(())
    }
    pub(crate) fn effective_codex_home(&self) -> Option<&Path> {
        self.daily_sandbox
            .as_ref()
            .and_then(|spec| spec.codex_home.as_deref())
            .or(self.isolated_codex_home.as_deref())
    }
    /// Fable R3-M1 / Carbon R3-M1: while Allow Full access is off, every non-owner/non-machine Claude or Codex start
    /// that states no permission (session caller, owner CLI with no machine, schedule, policy, lead seat) refuses
    /// resuming `bypass permissions` and states explicit Ask (or read-only Ask when `self.read_only`) so the agent's
    /// own config cannot decide.
    fn apply_locked_fallback(
        &mut self,
        limits: crate::agent_permission::ClaudeLimits,
    ) -> Result<(), String> {
        if self.home_lock || self.owner || self.machine.is_some() || self.allow_full_access() {
            return Ok(());
        }
        if self.start.args.iter().any(|a| a == SIDE_CHAT_ARG)
            || !matches!(self.start.kind, AgentKind::Claude | AgentKind::Codex)
        {
            return Ok(());
        }
        if self.start.kind == AgentKind::Claude
            && self.ran_mode.as_deref() == Some("bypass permissions")
        {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        self.bypass_disabled = true;
        let stated = [
            &self.permission[..],
            &self.approved_args[..],
            &self.start.args[..],
        ]
        .concat();
        match self.start.kind {
            AgentKind::Codex => {
                let mode = if self.read_only {
                    if crate::agent_permission::internal_codex_mode(&stated).is_empty() {
                        vec![]
                    } else {
                        vec![
                            "-a".into(),
                            "on-request".into(),
                            "-s".into(),
                            "read-only".into(),
                            "-c".into(),
                            "approvals_reviewer=user".into(),
                        ]
                    }
                } else {
                    crate::agent_permission::internal_codex_mode(&stated)
                };
                if !mode.is_empty() {
                    self.ran_mode = Some("ask".into());
                    self.permission.extend(mode);
                }
            }
            AgentKind::Claude => {
                let mode = crate::agent_permission::launch_args(
                    AgentKind::Claude,
                    crate::api::PermissionChoice::Ask,
                    &stated,
                    false,
                    crate::agent_permission::ClaudeLimits {
                        bypass_disabled: true,
                        ..limits
                    },
                );
                if !mode.is_empty() {
                    self.ran_mode = Some("manual".into());
                    self.permission.extend(mode);
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Ticket 1150 round 2: a Codex start asks its Codex whether it runs the outward hook (`CodexAsk::runs_hook`: a
    /// program run for up to seconds), here, off the registry lock, as the command `spawn` will start it as. A no, or
    /// no answer, refuses the start before anything is made for it.
    pub(super) fn ask_codex(&mut self) -> Result<(), String> {
        if self.start.kind != AgentKind::Codex {
            return Ok(());
        }
        let program = agent_program("codex", self.command.as_ref());
        let cmd = self.codex_seat_command(&program);
        let daily = (self.daily_sandbox.as_ref()).map(|spec| (spec, self.home.as_path()));
        let ask = codex_ask(
            &cmd,
            &program,
            &self.cwd,
            self.home_lock,
            self.runtime.vaulted,
            daily,
        )?;
        ask.runs_hook()?;
        self.codex_asked = Some(ask);
        Ok(())
    }
    /// The command a Codex start's Codex is asked as and started as (`spawn` builds the same one).
    pub(super) fn codex_seat_command(&self, program: &str) -> portable_pty::CommandBuilder {
        let by_owner = self.owner || self.owner_terminal;
        let mut cmd = seat_command(
            &self.settings,
            &self.home,
            program,
            AgentKind::Codex,
            self.home_lock,
            by_owner,
            self.config.as_ref(),
            &self.env,
            &self.cwd,
        );
        set_seat_codex_home(&mut cmd, self.daily_sandbox.as_ref());
        if let Some(dir) = self.effective_codex_home() {
            cmd.env("CODEX_HOME", dir);
        }
        cmd
    }
    /// Q9 en-b-J7-1: canonical path, ancestor stats and config reads; a hung mount must not hold the registry lock.
    pub(super) fn read_codex_sandbox(&mut self) {
        if self.start.kind == AgentKind::Codex {
            let args = [
                &self.permission[..],
                &self.approved_args[..],
                &self.start.args[..],
            ]
            .concat();
            let config = self.own_config();
            let config = config.as_deref();
            self.codex_read_only = Some(crate::codex_sandbox::read_only(&args, &self.cwd, config));
            self.codex_listed = Some(crate::codex_sandbox::listed(&args, &self.cwd, config));
            self.codex_hooks_clear = (super::codex_config::hook_safe_args(
                &self.start.args,
                self.runtime.paid.is_some(),
            ) && self.approved_args.is_empty())
            .then(|| {
                let seat = self.effective_codex_home();
                codex_hooks_exclusive(&self.cwd, &self.project, config, seat)
            });
        }
    }
    pub(super) fn prepare_worktree(&mut self) -> Result<(), String> {
        let repo = self.project.file_name().ok_or("invalid repository name")?;
        let root = self.settings.worktree_root_for(&self.project)?;
        let parent = worktree_parent(&root, repo, self.settings.default_base().as_deref())?;
        // Security (ticket 1061): the resolved folder, so a link swapped in after check_token_reach is still caught.
        if self.origin.is_some() {
            tokens::outside_home(&self.home, &parent)?;
        }
        self.cwd = start_worktree::folder(&parent, &self.id);
        let prep_deadline = std::time::Instant::now() + start_worktree::GIT_PREP_BUDGET;
        let (base, branch) = start_worktree::target(&self.project, &self.cwd, prep_deadline)
            .map_err(|e| format!("worktree start failed: {e}"))?;
        let branch_left = start_worktree::remaining_budget(prep_deadline)
            .map_err(|e| format!("worktree start failed: {e}"))?;
        let branch_absent =
            match local_branch_exists(&self.project, &branch, branch_left.min(GIT_WORKTREE)) {
                Ok(exists) => !exists,
                Err(_) => {
                    start_worktree::remaining_budget(prep_deadline)
                        .map_err(|e| format!("worktree start failed: {e}"))?;
                    false
                }
            };
        self.worktree_created = WorktreeCreated::Created {
            branch: branch_absent.then(|| branch.clone()),
        };
        // Ticket 403 item 4: the same checkout helper as a create.
        let cwd = self.cwd.to_string_lossy();
        let add = ["worktree", "add", "-b", &branch, "--", &cwd, &base];
        run_worktree_add(&self.project, &add, GIT_WORKTREE_ADD)
            .map_err(|e| format!("worktree start failed: {e}"))?;
        self.cwd = fs::canonicalize(&self.cwd).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn rollback_worktree(&self) {
        let cwd = self.cwd.to_string_lossy();
        let remove = ["worktree", "remove", "--force", "--force", "--", &cwd];
        let removed =
            crate::process::git_worktree_remove(&self.project, &self.cwd, &remove, GIT_WORKTREE);
        if let Err(e) = &removed {
            if self.cwd != self.project
                && let Ok(meta) = fs::symlink_metadata(&self.cwd)
            {
                let cleanup = if !meta.file_type().is_symlink() && meta.is_dir() {
                    fs::remove_dir_all(&self.cwd)
                } else {
                    fs::remove_file(&self.cwd)
                };
                if let Err(rm_err) = cleanup {
                    eprintln!("worktree rollback failed: {e}; folder cleanup failed: {rm_err}");
                }
            }
            // Run double-force remove a second time to clear any locked registration for `cwd`
            // without touching unrelated absent worktree registrations in the repository.
            let _ = crate::process::git_worktree_remove(
                &self.project,
                &self.cwd,
                &remove,
                GIT_WORKTREE,
            );
        }
        if let Some(branch) = self.worktree_created.branch()
            && matches!(
                local_branch_exists(&self.project, branch, GIT_WORKTREE),
                Ok(true)
            )
        {
            let delete = ["branch", "-D", "--", branch];
            let args = [&crate::auto_pull::NO_HOOKS[..], &delete].concat();
            if let Err(e) = crate::process::git_update(&self.project, &args, GIT_WORKTREE) {
                eprintln!("worktree branch rollback failed: {e}");
            }
        }
    }
}
fn run_worktree_add(
    project: &Path,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<(), String> {
    #[cfg(test)]
    if let Some(hook) = ON_WORKTREE_ADD.take()
        && let Some(result) = hook(project, args, timeout)
    {
        return result;
    }
    crate::process::git_worktree_add(project, args, timeout)
}
fn local_branch_exists(
    project: &Path,
    branch: &str,
    timeout: std::time::Duration,
) -> Result<bool, String> {
    let full = format!("refs/heads/{branch}");
    let out = crate::process::git_read(
        project,
        &["for-each-ref", "--format=%(refname)", "--", &full],
        timeout,
    )?;
    Ok(String::from_utf8_lossy(&out).lines().any(|l| l == full))
}
impl Drop for Launch {
    fn drop(&mut self) {
        if self.committed {
            // Ticket 573: a `--worktree` start's folder is a worktree created, as `worktree create`'s is.
            if self.worktree_created.is_created() {
                crate::events::worktree("created", &self.project, &self.cwd);
            }
            return;
        }
        if let Some(r) = &self.routing
            && !self.id.is_empty()
        {
            crate::ledger::Ledger::open(&self.home).release_route(
                &r.plan.task,
                &r.receipt,
                &self.id,
            );
        }
        if let Some(seat) = &self.runtime.paid {
            seat.rollback(&self.home, &self.id)
        }
        super::launch_plan::cleanup(&self.home, &self.id);
        let _ = fs::remove_file(self.home.join(format!("hooks-{}.json", self.id)));
        crate::sandbox::daily::remove_daily_profile(&self.home, &self.id);
        if let Some(key) = &self.seat_home_made {
            crate::sandbox::daily::remove_seat_codex_home(&self.home, key);
        }
        if self.worktree_created.is_created() {
            self.rollback_worktree();
        }
    }
}

/// MCP server names denied on a locked Home seat: Claude's own servers, non-mail/calendar
/// connectors (plus Mail/Calendar themselves when `!grants.home_connectors`), and every sealed
/// own server not explicitly allowed in `grants.mcp_servers`.
fn home_deny_servers_for_grants(home: &Path, grants: &crate::api::EffectiveGrants) -> Vec<String> {
    let user_home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let sealed: Vec<String> = crate::extensions::sealed_names(home)
        .into_iter()
        .filter(|name| !grants.mcp_servers.iter().any(|allowed| allowed == name))
        .collect();
    let user = crate::extensions::agent_servers(&user_home)
        .0
        .into_iter()
        .filter(|s| s.agent == "claude")
        .map(|s| s.name)
        .chain(sealed)
        .collect();
    let mut denied =
        crate::home_lock::deny_servers(user, crate::extensions::claude_connectors(&user_home));
    if !grants.home_connectors {
        denied.push(crate::home_lock::MAIL.to_string());
        denied.push(crate::home_lock::CALENDAR.to_string());
        denied.sort();
        denied.dedup();
    }
    denied
}

#[cfg(test)]
#[path = "launch_vault_tests.rs"]
mod vault_tests;
