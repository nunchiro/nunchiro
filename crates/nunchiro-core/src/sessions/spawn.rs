//! Spawning a session's PTY: the command, env, hooks and shell wrapper it starts with.
use super::*;
impl Sessions {
    /// The runs a resume of `start` continues (`spawn` finds them the same way).
    pub(super) fn prior_runs(&self, start: &StartSession, project: &Path) -> Vec<String> {
        self.entries
            .values()
            .filter(|entry| {
                super::start::limit::continues(start, &entry.meta) && entry.meta.project == project
            })
            .map(|entry| entry.meta.id.clone())
            .collect()
    }
    /// Resolves prior rows for a resume, ensures only `stops` can run, and collects carried-over prior conversation ids.
    fn resume_lineage(
        &self,
        start: &StartSession,
        project: &Path,
        current: Option<&str>,
        stops: Option<&str>,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let prior_ids = self.prior_runs(start, project);
        // V2-1a r3: or its agent may still run (a holder that stopped answering or died): never a second one.
        if prior_ids.iter().any(|id| {
            let entry = &self.entries[id];
            Some(id.as_str()) != stops
                && (entry.meta.state == SessionState::Running
                    || entry.pty.as_ref().is_some_and(Pty::agent_running))
        }) {
            return Err("conversation is already running".into());
        }
        super::wake::lead_stays(self, &prior_ids, None)?;
        let mut prior_agent_session_ids = Vec::new();
        for old_id in &prior_ids {
            for conv in self.entries[old_id].meta.agent_session_ids() {
                if current != Some(conv) && !prior_agent_session_ids.iter().any(|p| p == conv) {
                    prior_agent_session_ids.push(conv.to_string());
                }
            }
        }
        if prior_agent_session_ids.len() > store::MAX_PRIOR_AGENT_SESSION_IDS {
            return Err("too many prior conversations on resumed session".into());
        }
        Ok((prior_ids, prior_agent_session_ids))
    }
    /// One writer per task across a resume (`Sessions::start`, before `spawn`). A resumed reviewer stays one: when every
    /// seat its earlier runs held was read-only, its read-only args come back first (the window's Resume and a restart
    /// pass none). A resumed writer takes its seat back, so not while the task has another live writer. The start to spawn
    /// instead of `start`, when its args were put back.
    pub(super) fn resume_gate(
        &mut self,
        start: &StartSession,
        project: &Path,
    ) -> Result<Option<StartSession>, String> {
        if start.resume.is_none() {
            return Ok(None);
        }
        let prior = self.prior_runs(start, project);
        let ledger = crate::ledger::Ledger::open(&self.home);
        let held =
            prior.iter().any(|id| self.launched_read_only(id)) || ledger.seats_read_only(&prior)?;
        if held
            && start.kind == AgentKind::Codex
            && !crate::caps::codex_sandbox_stays_read_only(&start.args)
        {
            return Err("read-only session cannot use writable sandbox flags".into());
        }
        // First, as `caps::launched_read_only` reads them (Codex has none: its seat stays read-only by its earlier seats).
        let back = crate::caps::read_only_args(start.kind);
        let put_back =
            held && !back.is_empty() && !crate::caps::launched_read_only(start.kind, &start.args);
        let restored = put_back.then(|| StartSession {
            args: [back, start.args.clone()].concat(),
            ..start.clone()
        });
        let resumed = restored.as_ref().unwrap_or(start);
        let read_only = held || crate::caps::launched_read_only(resumed.kind, &resumed.args);
        let live = |s: &str| self.seat_now(s).live;
        if let Err(e) = ledger.resume_free(&prior, &live, read_only) {
            self.writer_refused(project, &e);
            return Err(e);
        }
        Ok(restored)
    }
    /// Ticket 1018: Ultracode as Claude starts it when Nunchiro set none; Claude's answer to a toggle reads later.
    fn run_modes(&self, ultracode: Option<bool>, kind: AgentKind) -> Option<Modes> {
        let mut modes = self.start_modes.clone();
        if let Some(on) = ultracode
            && modes.as_ref().and_then(|m| m.ultracode).is_none()
        {
            modes.get_or_insert_default().ultracode = Some(on);
        }
        modes.filter(|_| kind == AgentKind::Claude)
    }
    /// The resumed run takes the seats of `prior`; it writes unless its launch or its earlier seats were read-only.
    fn reseat_resumed(
        &mut self,
        prior: &[String],
        id: &str,
        start: &StartSession,
    ) -> Result<(), String> {
        super::wake::turns::record(self);
        let ledger = crate::ledger::Ledger::open(&self.home);
        let read_only = crate::caps::launched_read_only(start.kind, &start.args)
            || prior.iter().any(|p| self.launched_read_only(p))
            || ledger.seats_read_only(prior)?;
        ledger.reseat(prior, id, read_only)
    }
    fn codex_ext_flags(
        &self,
        locked: bool,
        no_mcp: bool,
        project: &Path,
        cwd: &Path,
        config_dir: Option<&Path>,
        effective_grants: Option<&crate::api::EffectiveGrants>,
    ) -> Result<Vec<std::ffi::OsString>, String> {
        if let Some(grants) = effective_grants {
            return codex_ext_flags_for_grants(
                &self.home,
                &self.settings,
                locked,
                config_dir,
                grants,
            );
        }
        let connectors_off = no_mcp
            || self
                .settings
                .features
                .get(crate::home_lock::CONNECTORS_OFF_KEY)
                .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false));
        extension_flags_for(
            &self.home,
            &self.settings,
            AgentKind::Codex,
            locked,
            connectors_off,
            project,
            cwd,
            config_dir,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn(
        &mut self,
        id: &str,
        project: &Path,
        cwd: &Path,
        start: &StartSession,
        version: Option<String>,
        start_commit: Option<crate::diff::Base>,  // v1b-11
        config: Option<&(&'static str, PathBuf)>, // v2-2a
        account: Option<String>,                  // v2-2b
        without_hooks: bool,                      // v2-5b
        no_history: bool,
        account_tab: bool,
        permission: &[String], // ticket 362
        bypass_disabled: bool,
        command: Option<&crate::approval::CommandProof>, // ticket 358
        approved: &[String], // never in `start.args`, which a session stores and replays
        env: &BTreeMap<String, String>, // ticket 573: checked by `Launch::with_env`
        origin: Option<String>, // ticket 573: the caller's token
        codex_read_only: Option<bool>, // Q9 en-b-J7-1: read by `Launch::prepare`, off the lock
        codex_hooks_clear: Option<bool>, // Q9 en-b-J7-2: the same
        codex_listed: Option<bool>, // the same: Codex's config lists the folder as trusted
        home_mode: Option<crate::home_lock::Mode>, // ticket 1002 lane 1: a locked Claude start
        no_mcp: bool,        // `Session::no_mcp`, in the row from its first save
        by_owner: bool,      // ticket 1008 round 2: the window or the owner's terminal
        can_report: bool,
        replacement: Option<&str>,
        ultracode: Option<bool>, // ticket 1018: as Claude's settings start it
        codex_asked: Option<&crate::outward::CodexAsk>, // ticket 1150: Codex said it runs the outward hook
        readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>, // ORCH-2 Amendment 1 (§1.4)
        daily_sandbox: Option<&crate::sandbox::DailyLock>,
        teammate: Option<&str>,
        effective_grants: Option<&crate::api::EffectiveGrants>,
        isolated_codex_home: Option<&Path>,
        (runtime, links, reach, browser_epoch): super::start::limit::Kin<'_>,
    ) -> Result<Session, String> {
        let paid = runtime.paid.is_some();
        let agent;
        let program = match start.kind {
            AgentKind::Claude => {
                agent = agent_program("claude", command);
                agent.as_str()
            }
            AgentKind::Codex => {
                agent = agent_program("codex", command);
                agent.as_str()
            }
            // The user's own shell (fish, bash, ...), as the shell an ended agent leaves (`AGENT_WRAPPER`); it was
            // always zsh until ticket 991.
            AgentKind::Shell => {
                agent = std::env::var("SHELL")
                    .ok()
                    .filter(|s| Path::new(s).is_absolute() && Path::new(s).is_file())
                    .unwrap_or_else(|| "/bin/zsh".into());
                start.args.first().map_or(agent.as_str(), String::as_str)
            }
            AgentKind::Acp => return Err("an ACP agent has no PTY".into()), // V2-4a: `spawn_acp`
        };
        // v1b-02: one version list for launch and chat.
        let tested =
            crate::chat::tested(start.kind, version.as_deref(), crate::chat::TESTED_VERSIONS);
        let agent_session_id = match start.kind {
            AgentKind::Claude => Some(start.resume.clone().unwrap_or(store::new_id()?)),
            AgentKind::Codex => start.resume.clone(),
            AgentKind::Shell | AgentKind::Acp => None,
        };
        if agent_session_id
            .as_deref()
            .is_some_and(|s| !store::valid_id(s))
        {
            return Err("invalid resume session id".into());
        }
        // v1b-07: found before the command is built, which needs the prior run's artifact folder.
        let (prior_ids, prior_agent_session_ids) =
            self.resume_lineage(start, project, agent_session_id.as_deref(), None)?;
        // v1b-07: the artifact folder; a resumed conversation keeps the one of the run it continues.
        let artifacts = (start.kind != AgentKind::Shell)
            .then(|| -> Result<(Option<String>, PathBuf), String> {
                let folder_id = prior_ids.first().map(|old| {
                    let meta = &self.entries[old].meta;
                    meta.artifacts.clone().unwrap_or_else(|| meta.id.clone())
                });
                let parent = self.home.join("artifacts");
                store::private_dir(&parent)?;
                let folder = parent.join(folder_id.as_deref().unwrap_or(id));
                store::private_dir(&folder)?;
                Ok((
                    folder_id,
                    fs::canonicalize(&folder).map_err(|e| e.to_string())?,
                ))
            })
            .transpose()?;
        // end v1b-07
        // v2-2b: an agent session's account folder (a login tab is a shell and records none).
        let config_dir = config
            .filter(|_| start.kind != AgentKind::Shell)
            .map(|(_, folder)| folder.clone());
        // w10 item 13: see the Shell arm below.
        let wait_size =
            start.kind == AgentKind::Shell && start.args.is_empty() && self.window_size.is_none();
        let is_home_locked = home_mode.is_some() || daily_sandbox.is_some();
        let mut cmd = seat_command(
            &self.settings,
            &self.home,
            if wait_size { "/bin/sh" } else { program },
            start.kind,
            is_home_locked,
            by_owner,
            config,
            env,
            cwd,
        );
        set_seat_codex_home_opt(&mut cmd, daily_sandbox, isolated_codex_home);
        // Ticket 1150 round 2: a Codex starts only as the Codex that was asked, off this lock, whether it runs the
        // outward hook (`Launch::ask_codex`, a model switch's `switch_hooks`), and said yes: the same program, folder,
        // environment and hook. Read here, before the session's own identity is added to the command.
        let codex_hook = verify_codex_hook(
            start.kind,
            &cmd,
            program,
            cwd,
            is_home_locked,
            runtime.vaulted,
            codex_asked,
            daily_sandbox.map(|s| (s, self.home.as_path())),
        )?;
        let token = session_token()?;
        seat_identity(&mut cmd, id, &token, runtime.vaulted, artifacts.as_ref());
        set_zsh_marks(&mut cmd, &self.home, start.kind, program);
        match start.kind {
            // V2-4a: an ACP start returned above (`AgentKind::Acp` has no PTY).
            AgentKind::Shell | AgentKind::Acp => {
                // w10 item 13: a plain shell started before any window gave a size (a new home: none stored) would
                // build its prompt for the PTY's first 160 columns, and the window's narrower first open then shows it
                // twice. It waits for the window's size before it starts (the PTY's size changes when a window opens
                // it), for at most `shell_size_wait_tenths` tenths of a second, then starts anyway. Nothing is typed into
                // it: the wait reads only the terminal's size. Ticket 1001: a first size of exactly 160x50 changes
                // nothing, so the wait also ends once the window's first Resize writes `WINDOW_SIZE` ($1). Ticket 1137:
                // and once the core writes into it ($2, see `write_send`): a lead's first prompt runs at once, not 8 s later.
                if wait_size {
                    let sized = self.home.join(WINDOW_SIZE);
                    store::private_dir(&self.home.join("shell"))?;
                    let go = self.home.join("shell").join(format!("{id}.go"));
                    cmd.args([
                        "-c",
                        &format!(
                            "i=0; while [ \"$(stty size 2>/dev/null)\" = \"50 160\" ] && [ ! -e \"$1\" ] && [ ! -e \"$2\" ] && [ $i -lt {} ]; do sleep 0.1; i=$((i+1)); done; rm -f \"$2\"; exec \"$0\"",
                            shell_size_wait_tenths()
                        ),
                        program,
                        &sized.to_string_lossy(),
                        &go.to_string_lossy(),
                    ]);
                    self.size_waits.insert(id.into(), go);
                } else {
                    cmd.args(start.args.iter().skip(1));
                }
            }
            AgentKind::Claude => {
                claude_args(
                    &mut cmd,
                    start,
                    artifacts.as_ref().map(|(_, p)| p.as_path()),
                    agent_session_id.as_deref().unwrap(),
                    runtime,
                );
                cmd.args(permission); // ticket 362
                cmd.args(claude_ext_flags(
                    self,
                    home_mode.is_some(),
                    no_mcp,
                    permission,
                    project,
                    cwd,
                    effective_grants,
                    runtime,
                )?);
            }
            AgentKind::Codex => {
                codex_args_allowed(approved, &start.args)?;
                cmd.arg("--no-daemon");
                // Ticket 692: Codex's update screen preselects "Update now", so one Enter (the person's, a lead's
                // `agent send`, a script's) runs a machine-wide `brew upgrade` under every running worker. No seat
                // shows it; the person updates Codex outside Nunchiro (Orca does the same for its automated starts).
                cmd.args(["-c", "check_for_update_on_startup=false"]);
                let permission =
                    codex_permission(daily_sandbox, approved, &start.args, permission)?;
                cmd.args(&permission); // ticket 362: global options, so before `resume`
                cmd.args(approved); // ticket 358: the same
                cmd.args(codex_daily_sandbox_args(daily_sandbox));
                // V2.5-31: Codex has no plugin folder; the pointer to the guide rides on this launch only (a global option, so before `resume`).
                // Ticket 276: so do Nunchiro's own MCP servers.
                // A confined seat's Codex reads the seat's own copy of the config: its servers are the ones named.
                let seat = daily_sandbox
                    .and_then(|spec| spec.codex_home.as_deref())
                    .or(isolated_codex_home);
                let ext = seat.or(config_dir.as_deref());
                cmd.args(self.codex_ext_flags(
                    is_home_locked,
                    no_mcp,
                    project,
                    cwd,
                    ext,
                    effective_grants,
                )?);
                codex_picks(&mut cmd, start, runtime);
                // v1b-07: a writable root. v1b-35: Codex 0.161.0 exits at start on `--add-dir` under a read-only
                // sandbox, so a read-only session gets none (the folder and variable stay; it cannot write there).
                // v1b-38: read-only from the launch args or Codex's config layers.
                // Codex 0.180.0 exits at the start of a `resume` with `--add-dir`, so a resume gets none either.
                if let Some((_, folder)) = artifacts.as_ref().filter(|_| {
                    start.resume.is_none()
                        && !codex_read_only.unwrap_or_else(|| {
                            crate::codex_sandbox::read_only(
                                &[&permission[..], approved, &start.args[..]].concat(),
                                cwd,
                                config_dir.as_deref(),
                            )
                        })
                }) {
                    cmd.args([std::ffi::OsStr::new("--add-dir"), folder.as_os_str()]);
                }
            }
        }
        let mut settings = serde_json::Map::new();
        if start.kind == AgentKind::Claude {
            claude_settings(
                &mut settings,
                runtime,
                self.start_modes.as_ref(),
                artifacts.as_ref(),
                &self.home,
            );
        }
        // Round 4 (security MUST 1): a run that continues a token session (a resume by anyone, a problem restart) or a
        // side chat of one is a token session too.
        // Round 6 (security r5 MUST 1): the origin is stored on the record, so a later close or resume of a parent
        // changes nothing.
        // Ticket 621 round 3: a token row is never removed without a replacement that keeps its origin (only marked
        // Closed, replaced by its resume below, or dropped with a `token_conversations` record, ticket 752), so its
        // conversation's origin is found on a row, on the row inside its Undo window (`closing`), or in that record. Round 4: by conversation id and agent kind in every project, not `prior_ids`
        // (same project only): a worktree's conversation resumed from its main folder keeps the token too. A caller
        // acting for another token is refused: the run would carry that token instead of the one it ran under.
        let prior_origin = self
            .entries
            .values()
            .map(|e| &e.meta)
            .chain(self.close_hold.closing.as_ref().map(|c| &c.entry.meta))
            .filter(|m| {
                start
                    .resume
                    .as_deref()
                    .is_some_and(|r| m.kind == start.kind && m.owns_agent_session_id(r))
            })
            .find_map(|m| self.token_origin(m))
            .or_else(|| self.token_origins.find(start.kind, start.resume.as_ref()));
        if let (Some(caller), Some(prior)) = (&origin, &prior_origin)
            && caller != prior
        {
            return Err("this conversation ran under another token; it can be resumed only by that token or the owner".into());
        }
        if origin.is_some()
            && prior_origin.is_none()
            && start.resume.is_some()
            && self.token_origins.lost
        {
            return Err("a set-aside session store could not be read, so this conversation's token is unknown; only the owner can resume it".into());
        }
        let origin = origin.or(prior_origin).or_else(|| {
            side_parent(start)
                .and_then(|p| self.entries.get(&p))
                .and_then(|e| self.token_origin(&e.meta))
        });
        let outside = origin.is_some();
        if outside && start.kind != AgentKind::Claude {
            return Err("a token session runs only Claude".into());
        }
        if outside {
            tokens::keep_out(&self.home, &mut settings)?;
        }
        // Ticket 1149: Nunchiro's own Codex PreToolUse hook, when this start passes it; it rides with the outward hook.
        let mut codex_pre = None;
        let mut codex_lines: Vec<(String, String)> = Vec::new();
        if start.kind != AgentKind::Shell && !self.settings.disable_hook_injection && !without_hooks
        {
            let lines = seat_hooks(start.kind, daily_sandbox.is_some())?;
            if start.kind == AgentKind::Claude {
                install_claude_hooks(&mut settings, lines)?;
            } else if super::codex_config::hook_safe_args(&start.args, paid)
                && approved.is_empty()
                && codex_hooks_clear.unwrap_or_else(|| {
                    let seat = daily_sandbox
                        .and_then(|spec| spec.codex_home.as_deref())
                        .or(isolated_codex_home);
                    let config = if paid { seat } else { config_dir.as_deref() };
                    codex_hooks_exclusive(cwd, project, config, seat)
                })
            {
                cmd.args(["--enable", "default_mode_request_user_input"]);
                for line in lines {
                    match line.event.as_str() {
                        "PreToolUse" => codex_pre = Some(line.command),
                        _ => codex_lines.push((line.event, line.command)),
                    }
                }
                cmd.args(crate::outward::codex_hook_lines(&codex_lines));
                // Never for a confined seat: its own Codex home is the seat's to write, so trust is not given unseen.
                // Each Nunchiro hook is trusted by its own hash there instead (`outward::codex_args_trusting`).
                if daily_sandbox.is_none() {
                    cmd.arg("--dangerously-bypass-hook-trust");
                }
            }
        }
        // Ticket 1002 lane 1, layer 2: the Home seat lock's own PreToolUse hook, decided in the hook process without the
        // core (a core that is down never opens it), with or without Nunchiro's other hooks (Fable check M2: a locked seat
        // never runs hook-less, whatever `without_hooks` or the hook setting says). M1: a failed or timed-out run blocks
        // the call (`onFailure`, probe 2026-11-20). M3: no settings layer may turn hooks or skill shell lines back on.
        if let Some(mode) = home_mode {
            install_home_lock_hook(&mut settings, mode, permission, teammate, effective_grants)?;
        }
        if start.kind == AgentKind::Claude {
            let mac = !self.settings.disable_hook_injection && !without_hooks;
            claude_own_hooks(&mut settings, home_mode.is_some(), mac, runtime.vaulted)?;
        }
        // Ticket 1149: and in every Codex session, whatever its arguments, its config or the hook setting. Codex has no
        // "ask", so its hook holds for Nunchiro's own card and refuses the call unless the owner allowed it
        // (`nunchiro hook outward --codex`, `codex_ask`); it is trusted by its own hash, never by the bypass flag.
        if let Some(command) = &codex_hook {
            let trusted = daily_sandbox.map(|_| &codex_lines[..]);
            cmd.args(crate::outward::codex_args_trusting(
                command,
                codex_pre.as_deref(),
                trusted,
            ));
        }
        // v1b-07
        apply_provider(
            &mut cmd,
            &mut settings,
            &self.home,
            start.kind,
            config,
            runtime,
        )?;
        if !settings.is_empty() {
            let path = self.home.join(format!("hooks-{id}.json"));
            store::atomic_write(&path, &serde_json::to_vec(&settings).unwrap())?;
            cmd.args([std::ffi::OsStr::new("--settings"), path.as_os_str()]);
        }
        if start.kind == AgentKind::Claude {
            cmd.args(approved); // ticket 358: where typed arguments go, after `--session-id` ends `--add-dir`'s list
        }
        if start.kind != AgentKind::Shell {
            let args = start.args.iter();
            cmd.args(args.take_while(|arg| arg.as_str() != SIDE_CHAT_ARG));
        }
        // Ticket 286 (needs 207, herdr's pane): an agent that quits leaves a shell in its folder on the same PTY leader
        // and group. A side chat ends with its parent and a missing binary must fail the start, so neither is wrapped.
        wrap_agent_marker(&mut cmd, &self.home, id, start, program, runtime);
        apply_seat_sandboxes(
            readonly_sandbox,
            daily_sandbox,
            &self.home,
            id,
            artifacts.as_ref(),
            &mut cmd,
        )?;
        let reports_from = wake::reports_from(self, start, &prior_ids, can_report, replacement);
        let resumed = prior_ids.iter().max_by_key(|old| {
            let a = self.queue.attention(old);
            (a.completion_seq, a.last_activity)
        });
        // v1a-40: the reopened terminal shows the continued run's scrollback above the new output: the replay of a
        // run that exited in this core, else the copy saved when it stopped (read at `open`, not under this lock).
        // A run whose PTY was dropped unsaved (a Codex model switch) seeds nothing.
        let mut seed = match resumed.map(|old| &self.entries[old]) {
            Some(Entry { pty: Some(pty), .. }) => pty.snapshot(),
            Some(entry) => entry
                .saved
                .get_or_init(|| load_saved(&self.home, &entry.meta.id))
                .as_ref()
                .map(|saved| saved.bytes())
                .unwrap_or_default(),
            None => vec![],
        };
        if !seed.is_empty() {
            seed.extend_from_slice(RESUMED_MARKER);
        }
        // V2-1a: the token's hash is on disk before the agent can use the token.
        self.launching = Some((id.to_string(), store::token_sha256(&token)));
        if let Err(e) = self.save() {
            self.launching = None;
            return Err(e);
        }
        let spawned = match &runtime.paid {
            Some(seat) => Pty::spawn_observed(&self.home, id, cmd, &seed, || seat.spawned()),
            None => Pty::spawn(&self.home, id, cmd, &seed),
        };
        let pty = match spawned {
            Ok(pty) => pty,
            Err(e) => {
                self.launching = None;
                if let Err(e) = self.save() {
                    eprintln!("launch record cleanup failed: {e}");
                }
                // F15: the caller names an unreadable folder off the lock (`refused_start`).
                return Err(e);
            }
        };
        self.launching = None;
        // v1a-33: the agent starts either way; a refused or silent folder only marks the session.
        // Past PROBES_MAX parked probe threads new starts go unprobed (shown as today); see `spawn_probe`.
        let probe = spawn_probe(&self.probes, self.folder_probe, cwd).ok();
        let probe = probe.map(|receiver| (std::time::Instant::now(), receiver));
        let identified: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        if start.kind == AgentKind::Codex && agent_session_id.is_none() {
            crate::identity::watch(
                self.home.clone(),
                id.into(),
                token.clone(),
                pty.pid(),
                cwd.into(),
                pty.lifetime(),
                identified.clone(),
            );
        }
        match resumed {
            Some(old) => self.queue.prepare_resume(old, id)?,
            None => self.queue.register(id, start.kind, queue::now_ms())?,
        }
        if let Some(v) = &version {
            crate::agent_canary::version_seen(&self.home, start.kind, v); // ticket 1100
        }
        let mut meta = Session {
            side_chat: start.args.iter().any(|arg| arg == SIDE_CHAT_ARG),
            stopped_sends: Vec::new(),
            skill_seat: runtime.row.clone(),
            role_skills: prior_meta(&self.entries, &prior_ids, |m| m.role_skills.clone()),
            codex_home: daily_sandbox
                .and_then(|spec| spec.codex_home.clone())
                .or_else(|| isolated_codex_home.map(Path::to_path_buf)),
            send_waits: Default::default(),
            side_parent: side_parent(start),
            side_split: side_split(start),
            machine: None, // v1a-06
            id: id.into(),
            kind: start.kind,
            project: project.into(),
            repo: prior_repo(&self.entries, &prior_ids, project),
            cwd: cwd.into(),
            label: start.label.clone(),
            closed_by_command: false,
            // Ticket 1017: a resume that keeps the first message's name keeps it numbered as one.
            auto_label: (prior_ids.iter().map(|id| &self.entries[id].meta))
                .any(|m| m.auto_label && m.label == start.label),
            state: SessionState::Running,
            agent_session_id,
            prior_agent_session_ids,
            agent_version: version,
            untested: !tested,
            pid: Some(pty.pid()),
            completion_seq: 0,
            attention: Box::default(),
            pending: vec![],
            send_log: Default::default(),
            send_queue: std::mem::take(&mut self.send_meta.carried),
            // v1a-10
            model: (start.model.clone()).or_else(|| claude_modes::named_model(start)),
            effort: start.effort.clone(),
            pending_switch: None,
            // v1b-11: a resumed conversation keeps the start of the conversation it continues.
            start_commit: inherited_commit(&self.entries, &prior_ids, start_commit),
            artifacts: artifacts.and_then(|(folder_id, _)| folder_id), // v1b-07
            blocked: None,                                             // v1a-33
            holder_status: None,                                       // V2-1b
            account: account.filter(|_| config_dir.is_some()),         // v2-2b
            config_dir,                                                // v2-2b
            // v2-3b: a resumed run stays in its conversation (a Codex model switch, a handoff back).
            conversation: prior_meta(&self.entries, &prior_ids, |m| m.conversation.clone()),
            problem: None, // v2-5b
            // v2-5b; a start with hook injection off has no hooks either (bot memory reads this to fail closed).
            without_hooks: (without_hooks || self.settings.disable_hook_injection)
                && start.kind != AgentKind::Shell,
            no_mcp,
            strict_mcp: false, // set with the reach record (`record_start_reach`)
            home_lock: is_home_locked, // ticket 1002
            reach,
            effective_grants: effective_grants.cloned(),
            placed_by: prior_placed_by(&self.entries, &prior_ids),
            browser_epoch,
            home_mode: home_mode.map(|m| crate::home_lock::name(m).to_string()),
            route: None,
            model_strict: false,
            maker_seen: None,
            start_receipt: None,
            remote_worker: false,
            machine_access: super::start::prior_machine_access(&self.entries, &prior_ids),
            no_history,
            account_tab,
            permission_mode: None, // CHAT-PERMCHIP
            canonical_mode: None,
            starting: false,
            start_held: false,
            at_box: false,
            draft_home: None,
            take_back: false,
            turnover: None,
            design_first: false,
            ran_mode: None,
            start_mode: crate::caps::stated_mode(start.kind, &[permission, approved, &start.args]),
            next_mode: None,
            mode_state: None, // CHAT-MODELIST
            // V2.5-30: a resumed run keeps the session that started the run it continues.
            parent: links.0,
            lineage: links.1,
            // Ticket 990: a resumed run stays the teammate's seat.
            teammate: prior_teammate(&self.entries, teammate, &prior_ids),
            grants_bot: prior_grants_bot(&self.entries, teammate, &prior_ids),
            // Look 1117 v10 N10-S2-3: the room still names the seat by these ids.
            // shortcut: the newest 64 only, so a seat resumed hundreds of times does not grow its row; more if a room outlives that.
            resumed_from: collect_prior_resumed(&self.entries, &prior_ids),
            // `start_granted` clears it: an agent's resume of another run's conversation inherits no close rights.
            owned_from: collect_prior_owned(&self.entries, &prior_ids),
            reports_from,
            reports_confirmed: false,
            // Claude starts empty; Seatbelt Home seats carry inherited grants
            folders: daily_sandbox.map_or_else(Vec::new, |s| s.granted_folders.clone()),
            level: prior_ids.iter().find_map(|id| self.entries[id].meta.level),
            // Ticket 993: a resumed run of a scheduled run is still that run until the user speaks to it.
            schedule: prior_meta(&self.entries, &prior_ids, |m| m.schedule.clone()),
            started_at: Some(queue::now_ms()),
            token_origin: origin, // ticket 573 round 6
            closed_at: None,      // ticket 621
            ended_at: None,       // lane w59: stamped when the run ends
            acp_agent: None,      // V2-4a
            agent_ended: false,   // ticket 286: set per snapshot
            limit: None,          // ticket 372: set per snapshot
            folder_gone: false,   // look 1117 v13: set per snapshot
            ended_ask: None,      // look 1117 v10 N10-S3-3: set per snapshot
            modes: self.run_modes(ultracode, start.kind),
            children: None,
            by_machine: None,
            bot_face: None,
            project_lead: None,
            // R2-MF-2: kept on the row, so a core restart keeps the run read-only (`start` sets it for `--read-only`).
            read_only: crate::caps::launched_read_only(start.kind, &start.args),
        };
        let linked = super::settings::linked_worktree::link(&self.home, &mut meta);
        // Ticket 990 slice g: a seat is its session; the resumed run takes the seat of the run it continues.
        if let Err(e) = self.reseat_resumed(&prior_ids, id, start) {
            eprintln!("ledger seat not moved: {e}");
        }
        super::launch::persist_daily_grants(&self.home, id, &meta.folders);
        // The resumed run keeps the outside-read mark of the runs it continues, whatever row ids are later dropped.
        carry_outside_mark(&self.home, id, &meta.resumed_from);
        // Ticket 621: the resumed run replaces its prior rows; a token row's origin is on the new row (`origin` above).
        let prior: Vec<_> = prior_ids
            .into_iter()
            .filter_map(|id| self.entries.remove(&id).map(|entry| (id, entry)))
            .collect();
        self.entries.insert(
            id.into(),
            Entry {
                meta: meta.clone(),
                pty: Some(pty),
                pty_size: Some((160, 50)),
                token_hash: Some(store::token_sha256(&token)), // V2-1b
                token: Some(token),
                stale: None, // V2-1b
                // v1a-40: prompt detection starts after the seed, so an old screen in it is never taken as current.
                observer: waiting::Observer {
                    output_offset: seed.len() as u64,
                    // A new Claude start may ask about the artifact folder the core adds: see `observe`.
                    own_folder: (start.kind == AgentKind::Claude).then(std::time::Instant::now),
                    before_box: start.kind == AgentKind::Claude,
                    silent_since: Some(std::time::Instant::now()),
                    start_seq: self.queue.attention(id).completion_seq,
                    unlisted: start.kind == AgentKind::Codex
                        && !codex_listed.unwrap_or_else(|| {
                            crate::codex_sandbox::listed(
                                &[permission, approved, &start.args[..]].concat(),
                                cwd,
                                meta.config_dir.as_deref(),
                            )
                        }),
                    identified,
                    ..Default::default()
                },
                delivery: super::handoff::codex_delivery(&meta, &[approved, &start.args].concat()),
                // v1a-10
                switch: None,
                walk: None,
                walk_error: None,
                // Launched in it by the owner's arguments or stored choice.
                skip_chosen: has_start_in_skip(&start.args, permission),
                skip_hold: None,
                args: (start.resume.is_none() && env.is_empty()).then(|| start.args.clone()), // W35: env is not kept
                read_only: meta.read_only,
                checkout_key: None,
                readonly_sandbox: None, // `start` sets it from the launch
                daily_sandbox: None,
                launch: env.is_empty().then(|| start.args.clone()),
                permission: permission.to_vec(),
                bypass_disabled,
                saved: Default::default(), // v1a-40
                probe,                     // v1a-33
                version_probe: None,       // V1A-89: `start` hands over a pending one
                acp: None,                 // V2-4a
                agent_ended: false,
                card_due: None,
                remote: Default::default(),
                linked,
            },
        );
        if let Err(e) = self.save() {
            self.entries.remove(id);
            self.entries.extend(prior);
            return Err(e);
        }
        // A shell only: an agent keeps its 160 columns until a terminal view shows it, so its prompts and its model
        // picker are read unwrapped while the chat is in front.
        if let Some((cols, rows)) = self.window_size.filter(|_| start.kind == AgentKind::Shell) {
            // Best effort: a failed resize leaves the PTY at 160x50, as before; the window's own resize follows.
            let _ = self.resize_pty(id, cols, rows);
        }
        for (prior_id, entry) in prior {
            if let Err(e) = remove_hooks(&self.home, &prior_id) {
                eprintln!("old hook cleanup failed: {e}");
            }
            // v1a-40: its row is gone; the seeded replay now holds the text.
            self.forget_write(&prior_id);
            if let Err(e) = crate::scrollback::remove(&self.home, &prior_id) {
                eprintln!("old scrollback cleanup failed: {e}");
            }
            if let Err(e) = crate::scrollback_edit::remove(&self.home, &prior_id) {
                eprintln!("old export cleanup failed: {e}"); // v1a-38b
            }
            // v2-13a: the replaced row's token and log go with it.
            if let Some(token) = &entry.token {
                crate::logs::unregister(token);
            }
            if let Err(e) = crate::logs::remove_session(&self.home, &prior_id) {
                eprintln!("old session log cleanup failed: {e}");
            }
        }
        Ok(super::observe::started(self, &meta))
    }
}
/// When the folder probe started, and the channel its answer comes on (`Entry::probe`).
pub(super) type FolderProbe = (
    std::time::Instant,
    std::sync::mpsc::Receiver<std::io::Result<()>>,
);
fn inherited_commit(
    entries: &BTreeMap<String, Entry>,
    prior_ids: &[String],
    start: Option<crate::diff::Base>,
) -> Option<crate::diff::Base> {
    prior_ids
        .iter()
        .find_map(|id| entries[id].meta.start_commit.clone())
        .or(start)
}
pub(super) fn side_parent(start: &StartSession) -> Option<String> {
    let at = start.args.iter().position(|arg| arg == SIDE_CHAT_ARG)?;
    start.args.get(at + 1).cloned()
}
fn collect_prior_owned(entries: &BTreeMap<String, Entry>, prior_ids: &[String]) -> Vec<String> {
    prior_ids
        .iter()
        .flat_map(|id| {
            std::iter::once(id.clone()).chain(entries[id].meta.owned_from.iter().cloned())
        })
        .take(64)
        .collect()
}
pub(super) fn side_split(start: &StartSession) -> Option<String> {
    let at = start.args.iter().position(|arg| arg == SIDE_CHAT_ARG)?;
    start.args.get(at + 2).cloned()
}

/// aS2-1: the terminal size a window last gave a session, kept for PTYs that open with no window attached.
pub(super) const WINDOW_SIZE: &str = "terminal-size";
pub(super) fn saved_window_size(home: &Path) -> Option<(u16, u16)> {
    let text = String::from_utf8(store::read_regular(&home.join(WINDOW_SIZE)).ok()?).ok()?;
    let (cols, rows) = text.trim().split_once(' ')?;
    let (cols, rows) = (cols.parse().ok()?, rows.parse().ok()?);
    // The PTY's own bounds (`Pty::resize`).
    (1..=500).contains(&cols).then_some(())?;
    (1..=300).contains(&rows).then_some((cols, rows))
}
/// w10 item 13: how long (tenths of a second) a plain shell started before any window waits for one's size: 8 s (the
/// app opens its window within a few seconds of a CLI start). NUNCHIRO_SHELL_SIZE_WAIT_MS sets it (test fixtures that
/// read a shell no window shows set it to 0).
fn shell_size_wait_tenths() -> u64 {
    std::env::var("NUNCHIRO_SHELL_SIZE_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok())
        .map_or(80, |ms| ms / 100)
}
// v1a-40
const RESUMED_MARKER: &[u8] =
    "\r\n\x1b[0;2m— resumed; earlier output above —\x1b[0m\r\n".as_bytes();
/// Ticket 286: what an agent session runs, as `sh -c AGENT_WRAPPER nunchiro-agent <marker> <agent argv>`. `sh` stays
/// the PTY leader: it survives the Ctrl+C that ends the agent (the agent keeps the default), prints `ENDED_MARK` and
/// writes the agent's exit code to the marker `refresh` reads. It waits until the core answers `seen <code>` there
/// (from then on nothing but the user's keys is written), drops what reached the terminal before that (a send the core
/// wrote to the dead agent), puts back the terminal modes the agent changed, then becomes the user's shell in the same
/// folder. A marker it cannot write, or no answer within 30 s, ends the session instead: no shell the core does not
/// know of.
/// Ticket 507: the drain is POSIX (`read -t/-n` are bash's) and silent. `stty -echo -icanon min 0 time 10` makes each
/// `dd` return what is pending, or nothing after a quiet second, and echoes nothing: `read -n 1` in canonical mode had
/// the terminal reprint the pending line for each byte (one typed line became ~30). It stops at a quiet second or
/// once 3 s have passed, so keys that keep coming cannot hold the shell back. It runs only when `stty` took the
/// terminal (with none, `dd` would wait on whatever stdin is), and the saved modes come back either way. Ticket 512
/// r2: a Ctrl-C kills `dd`, `wc` and `date` (the INT trap is not inherited), so an empty count reads as 0 and an
/// empty time as the bound: the loop ends without a `[` error on the screen.
/// Ticket 991: zsh's first start file for a shell session (the core points ZDOTDIR at its folder). It hands ZDOTDIR
/// back before any other start file is read (so the user's files, and macOS's HISTFILE default, see the user's own
/// value), reads the user's .zshenv, and marks each prompt's start and each command's start with OSC 133. The window
/// erases a marked prompt before its pane narrows and zsh redraws it once (`fitPrompt` in web/src/Terminal.tsx);
/// without marks a prompt row that fills the width (oh-my-posh, powerlevel10k, starship) stayed on screen twice. The
/// mark sits in PS1, so every redraw of the prompt carries it; a hook that runs later may build PS1 again, so the
/// mark is also printed once and the hook moves to the end. The command mark matters as much: it drops the prompt's
/// mark, so the output of a running command is never erased. Kitty's and Orca's zsh integrations work the same way.
/// shortcut: a prompt drawn right after output with no line end takes that row with it when it is erased (first
/// prompt only, or with a hook that always runs after this one); mark in a line-init widget if that is ever seen.
const ZSH_MARKS: &str = r#"# Written by Nunchiro at each shell start; edits are lost. It gives ZDOTDIR back to you, reads your own .zshenv,
# and marks where each prompt starts (OSC 133), so a prompt is drawn once when its pane gets narrower.
# Off: start Nunchiro with NUNCHIRO_SHELL_INTEGRATION=0 in its environment.
if [[ -n ${NUNCHIRO_USER_ZDOTDIR+x} ]]; then
  export ZDOTDIR=$NUNCHIRO_USER_ZDOTDIR
  unset NUNCHIRO_USER_ZDOTDIR
else
  unset ZDOTDIR
fi
if [[ -o interactive ]]; then
  _nunchiro_prompt_mark() {
    builtin emulate -L zsh
    [[ $PS1 == *$'\e]133;A\a'* ]] || PS1=$'%{\e]133;A\a%}'$PS1
    if [[ ${precmd_functions[-1]} != _nunchiro_prompt_mark ]]; then
      builtin print -n '\e]133;A\a'
      precmd_functions=(${precmd_functions:#_nunchiro_prompt_mark} _nunchiro_prompt_mark)
    fi
  }
  _nunchiro_command_mark() { builtin print -n '\e]133;C\a' }
  typeset -ga precmd_functions preexec_functions
  precmd_functions+=(_nunchiro_prompt_mark)
  preexec_functions+=(_nunchiro_command_mark)
fi
[[ ! -r ${ZDOTDIR:-$HOME}/.zshenv ]] || builtin source ${ZDOTDIR:-$HOME}/.zshenv
"#;

/// Ticket 991 (fifth look, S2): zsh marks its prompts, see `ZSH_MARKS`. Only a shell session whose program is zsh; a
/// failed write starts the shell without marks.
fn set_zsh_marks(cmd: &mut CommandBuilder, home: &Path, kind: AgentKind, program: &str) {
    if kind == AgentKind::Shell
        && Path::new(program).file_name().is_some_and(|n| n == "zsh")
        && std::env::var_os("NUNCHIRO_SHELL_INTEGRATION").is_none_or(|v| v != "0")
        && let Ok(dir) = zsh_marks_dir(home)
    {
        if let Some(own) = std::env::var_os("ZDOTDIR") {
            cmd.env("NUNCHIRO_USER_ZDOTDIR", own);
        }
        cmd.env("ZDOTDIR", dir);
    }
}
/// The folder `ZSH_MARKS` lives in, written when it is missing or differs (an older core's file). Read and written as
/// the core's other files are (Codex look, wave 12): a link, a FIFO or a file over the read limit at its place is
/// never followed or waited on, it is replaced.
fn zsh_marks_dir(home: &Path) -> Result<PathBuf, String> {
    let dir = home.join("shell").join("zsh");
    store::private_dir(&home.join("shell"))?;
    store::private_dir(&dir)?;
    let file = dir.join(".zshenv");
    if store::read_regular(&file).ok().as_deref() != Some(ZSH_MARKS.as_bytes()) {
        store::atomic_write(&file, ZSH_MARKS.as_bytes())?;
    }
    Ok(dir)
}
/// The command a PTY session starts as, before it gets its own identity (session id, token, artifact folder): its
/// program, folder and environment. `Sessions::spawn` builds on it under the registry lock. Ticket 1150 round 2:
/// `Launch::ask_codex` and a Codex model switch build the same one off that lock and ask Codex with it (`codex_ask`),
/// so nothing here may read the registry.
#[allow(clippy::too_many_arguments)]
pub(super) fn seat_command(
    settings: &Settings,
    home: &Path,
    program: &str,
    kind: AgentKind,
    locked: bool,
    by_owner: bool,
    config: Option<&(&'static str, PathBuf)>,
    env: &BTreeMap<String, String>,
    cwd: &Path,
) -> CommandBuilder {
    let mut cmd = CommandBuilder::new(program);
    // Ticket 260: the login shell's variables (held by `user_env`, never set on the core) come first, so every
    // value set or removed below (parent session, account, approved `env`, Nunchiro's own) wins over them.
    Sessions::seat_env(settings, &mut cmd, locked);
    // Ticket 1008: a shell keeps the owner's environment only when the owner opened it; one an agent, a schedule or
    // a peer starts (`nunchiro session start --kind shell`) is stripped like an agent.
    if kind != AgentKind::Shell || !by_owner {
        Sessions::strip_secret_env(settings, &mut cmd, kind);
    }
    if locked {
        crate::sandbox::daily::strip_dev_env_builder(&mut cmd);
    }
    // Keep user config locations and credentials; clear the launching session's identity and messaging channel.
    for (key, _) in std::env::vars_os().filter(|(key, _)| is_parent_session_env(key)) {
        cmd.env_remove(key);
    }
    // V2-2a: an account login sees its own folder only, never the core's inherited one for either agent.
    // Nor an API key or token the core inherited, which would sign the login in as someone else. V2-2b: the same
    // for an agent session on an account.
    if let Some((variable, folder)) = config {
        for key in ACCOUNT_ENV {
            cmd.env_remove(key);
        }
        cmd.env(variable, folder);
    }
    // Before the core's own values, so none of those can be replaced even if the check missed one.
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("NUNCHIRO_HOME", home);
    // Ticket 990: `nunchiro` typed in a session is this core's own CLI, so its folder leads the session's PATH. In
    // a trial with real Claude an installed older `nunchiro` came first: it could not read this core's worktree
    // reply ("unknown field team"), and the lead fell back to plain `git worktree add`.
    if let Some(own) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        let rest = std::env::var_os("PATH").unwrap_or_default();
        let parts =
            std::iter::once(own.clone()).chain(std::env::split_paths(&rest).filter(|p| *p != own));
        if let Ok(path) = std::env::join_paths(parts) {
            cmd.env("PATH", path);
        }
    }
    cmd
}
/// Tickets 1149 and 1150: the question a Codex start puts to its Codex, from the command it starts as (`seat_command`):
/// that program, in that folder and environment, with the outward hook every Codex session gets. `|| exit 2`: Codex
/// has no `onFailure`, and a hook that cannot run (this binary replaced by an update, a crash) lets the tool run;
/// exit 2 is the one failure Codex treats as a refusal (probe 2026-11-26).
#[allow(clippy::too_many_arguments)]
fn verify_codex_hook(
    kind: AgentKind,
    cmd: &CommandBuilder,
    program: &str,
    cwd: &Path,
    home_lock: bool,
    vaulted: bool,
    codex_asked: Option<&crate::outward::CodexAsk>,
    daily: Option<(&crate::sandbox::DailyLock, &Path)>,
) -> Result<Option<String>, String> {
    if kind != AgentKind::Codex {
        return Ok(None);
    }
    let ask = codex_ask(cmd, program, cwd, home_lock, vaulted, daily)?;
    if codex_asked != Some(&ask) {
        return Err("this Codex start changed after Codex was asked whether it runs Nunchiro's outward-action check, or it was never asked; start it again".into());
    }
    Ok(Some(ask.command))
}

pub(super) fn codex_ask(
    cmd: &CommandBuilder,
    program: &str,
    cwd: &Path,
    home_lock: bool,
    vaulted: bool,
    daily: Option<(&crate::sandbox::DailyLock, &Path)>,
) -> Result<crate::outward::CodexAsk, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let sandbox = daily
        .map(|(spec, home)| crate::sandbox::daily::ask_profile(spec, home))
        .transpose()
        .map_err(super::launch::home_refusal)?;
    let lock = if home_lock { " --home-lock" } else { "" };
    let vault = if vaulted { " --vaulted" } else { "" };
    Ok(crate::outward::CodexAsk {
        program: program.into(),
        cwd: cwd.into(),
        env: cmd
            .iter_full_env_as_str()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
        command: format!(
            "{} hook outward --codex{lock}{vault} || exit 2",
            shell_quote(&exe.to_string_lossy())
        ),
        sandbox,
        // A confined seat runs without the bypass flag: its start asks whether each Nunchiro hook is trusted.
        hooks: match daily {
            Some(_) => Some(
                seat_hooks(AgentKind::Codex, true)?
                    .into_iter()
                    .map(|h| (h.event, h.command))
                    .collect(),
            ),
            None => None,
        },
    })
}

pub(super) const AGENT_WRAPPER: &str = r#"trap : INT; m=$1; shift; s=$(stty -g 2>/dev/null); "$@"; c=$?; printf '\033]7700;nunchiro-agent-ended\007'; echo $c > "$m" || exit; i=0; while [ "$(cat "$m" 2>/dev/null)" = "$c" ]; do [ $i -lt 600 ] || exit; sleep 0.05; i=$((i+1)); done; [ -n "$s" ] && stty -echo -icanon min 0 time 10 2>/dev/null && { t=$(($(date +%s)+3)); while n=$(dd bs=4096 count=1 2>/dev/null | wc -c); d=$(date +%s); [ "${n:-0}" -gt 0 ] && [ "${d:-$t}" -lt $t ]; do :; done; }; [ -n "$s" ] && stty "$s" 2>/dev/null; exec "${SHELL:-/bin/zsh}" -i"#;
/// Ticket 209: what a parent Claude Code or Codex session exports to its children. A started agent, shell or login that
/// inherits it would act as that conversation (`CLAUDE_CODE_CHILD_SESSION` also turns its transcript off) or hold its
/// messaging token.
pub(crate) const PARENT_SESSION_ENV: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "AI_AGENT",
    "TRACEPARENT",
    "TRACESTATE",
    "CODEX_THREAD_ID",
    "CODEX_SESSION_ID",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
];
/// Ticket 209: a name in `PARENT_SESSION_ENV`, or any `CLAUDE_CODE_MESSAGING_*` (socket, token, and whatever follows).
pub(crate) fn is_parent_session_env(name: &std::ffi::OsStr) -> bool {
    let name = name.as_encoded_bytes();
    name.starts_with(b"CLAUDE_CODE_MESSAGING_")
        || PARENT_SESSION_ENV.iter().any(|n| n.as_bytes() == name)
}
/// V2-2a: what a login tab never inherits from the core: either agent's config folder and the credentials that
/// override a folder's login.
pub(crate) const ACCOUNT_ENV: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    // Claude Code 2.1.311 names its Keychain item from this one first (accounts.rs, REPORT r2).
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CODEX_HOME",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
];
const HOOK_EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
    "Notification",
    "Stop",
    "SubagentStart",
    "SubagentStop",
    "PreCompact",
    "PostCompact",
];
/// Ticket 455: Nunchiro's own hooks as a launch passes them; the extensions list shows these same lines.
pub(crate) fn nunchiro_hooks() -> Result<Vec<crate::extensions::HookLine>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let hook = format!("{} hook", shell_quote(&exe.to_string_lossy()));
    Ok(HOOK_EVENTS
        .iter()
        .map(|event| crate::extensions::HookLine {
            event: (*event).into(),
            matcher: if ["PermissionRequest", "PreToolUse", "PostToolUse"].contains(event) {
                "*".into()
            } else {
                String::new()
            },
            command: format!("{hook} {event}"),
        })
        .collect())
}
/// `nunchiro_hooks` for a start of `kind`. A `confined` Codex Home seat's permission hook gets `--home-lock`: Codex asks before it
/// runs any `nunchiro` line outside its sandbox, and the hook answers the ones the Home lock runs unasked.
fn seat_hooks(kind: AgentKind, confined: bool) -> Result<Vec<crate::extensions::HookLine>, String> {
    let mut lines = nunchiro_hooks()?;
    if kind == AgentKind::Codex && confined {
        for line in lines.iter_mut().filter(|l| l.event == "PermissionRequest") {
            line.command.push_str(" --home-lock");
        }
    }
    Ok(lines)
}
/// v1b-07: Claude permission rules for the artifact folder; `//` marks an absolute path. Only `Edit(path)` rules
/// govern writes, the Write tool's too (Claude Code 2.1.318 warns "Write(path) ... is not matched by file permission
/// checks, only Edit(path) rules are" for a `Write(path)` rule, ticket 287), so no `Write` twin is written. Deny (checked before allow) covers every file Claude Code loads
/// configuration from inside an `--add-dir` folder (same doc, "Additional directories grant file access, not
/// configuration": `.claude/` skills, commands, agents and settings; `CLAUDE.md` and `CLAUDE.local.md`), at any depth
/// and in any letter case, since macOS folders are case-insensitive; otherwise an agent could write itself a skill whose
/// `allowed-tools` runs Bash unprompted. The plain lowercase twins hold if a Claude version drops bracket classes.
/// No allow rule when the folder already holds such a file. None when the path holds a character the rule syntax
/// could read as a pattern or a delimiter, so a rule never widens: the folder is still added and writes there ask.
fn folder_permissions(folder: &Path) -> Option<serde_json::Value> {
    let path = folder.to_str()?;
    if path
        .chars()
        .any(|c| "*?[]{}()\\!".contains(c) || c.is_control())
    {
        return None;
    }
    let rule = |p: &str| format!("Edit(/{path}/{p})");
    let deny: Vec<String> = [
        "**/.claude/**",
        "**/.[cC][lL][aA][uU][dD][eE]/**",
        "**/CLAUDE.md",
        "**/[cC][lL][aA][uU][dD][eE].[mM][dD]",
        "**/CLAUDE.local.md",
        "**/[cC][lL][aA][uU][dD][eE].[lL][oO][cC][aA][lL].[mM][dD]",
    ]
    .iter()
    .map(|p| rule(p))
    .collect();
    let planted = fs::read_dir(folder).ok()?.any(|e| {
        e.is_ok_and(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            [".claude", "claude.md", "claude.local.md"].contains(&name.as_str())
        })
    });
    Some(if planted {
        serde_json::json!({"deny": deny})
    } else {
        serde_json::json!({"allow": [rule("**")], "deny": deny})
    })
}
/// Ticket 276: the launch flags for the enabled extensions (core `features` `extensions.enabled`; absent = the shipped
/// skill alone, a custom folder stays off until switched on). Everything points into Nunchiro's own data folder:
/// nothing here writes the agents' home folders. Ticket 362's `agent_permission::claude_limits` is the one read of them,
/// of Claude's settings files only, read-only.
/// `locked` (ticket 1002, owner R2): a Home seat lock gets the shipped skill and (when connectors are not off and `cwd`
/// is in Home) verified `home_only` own MCP servers only: no custom plugin folder (its hooks could rewrite a call after
/// the lock hashed it), no global/project own MCP server and no plugin skill.
#[cfg(test)]
pub(crate) fn claude_extension_flags_for_test(
    home: &Path,
    locked: bool,
    project: &Path,
    cwd: &Path,
) -> Result<Vec<std::ffi::OsString>, String> {
    extension_flags(
        home,
        &Settings::default(),
        AgentKind::Claude,
        locked,
        false,
        project,
        cwd,
    )
}
#[cfg(test)]
pub(super) fn extension_flags(
    home: &Path,
    settings: &Settings,
    kind: AgentKind,
    locked: bool,
    connectors_off: bool,
    project: &Path,
    cwd: &Path,
) -> Result<Vec<std::ffi::OsString>, String> {
    extension_flags_for(
        home,
        settings,
        kind,
        locked,
        connectors_off,
        project,
        cwd,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extension_flags_for(
    home: &Path,
    settings: &Settings,
    kind: AgentKind,
    locked: bool,
    connectors_off: bool,
    project: &Path,
    cwd: &Path,
    config_dir: Option<&Path>,
) -> Result<Vec<std::ffi::OsString>, String> {
    scoped_extensions(
        home,
        settings,
        kind,
        locked,
        connectors_off,
        project,
        cwd,
        config_dir,
        None,
    )
}
#[allow(clippy::too_many_arguments)]
fn scoped_extensions(
    home: &Path,
    settings: &Settings,
    kind: AgentKind,
    locked: bool,
    connectors_off: bool,
    project: &Path,
    cwd: &Path,
    config_dir: Option<&Path>,
    seat: Option<&Path>,
) -> Result<Vec<std::ffi::OsString>, String> {
    let on = crate::extensions::enabled(settings.feature(crate::extensions::ENABLED_KEY));
    let default_on = crate::extensions::default_on(&on);
    let mut out: Vec<std::ffi::OsString> = vec![];
    match kind {
        AgentKind::Claude => {
            out.extend(skill::plugin_dirs(
                home,
                settings.orchestration.enabled,
                default_on,
                seat,
            )?);
            if locked {
                if !connectors_off && crate::home_lock::in_home(home, cwd) {
                    out.extend(crate::extensions::claude_home_only_mcp_flags(home));
                }
            } else if seat.is_none() {
                out.extend(crate::extensions::claude_flags(home, &on, project));
                out.extend(crate::plugins::skills::claude_skill_flags(home));
                out.extend(crate::team::skills::claude_skill_flags(home));
            }
        }
        AgentKind::Codex => {
            if default_on && settings.orchestration.enabled {
                out.push("-c".into());
                out.push(skill::CODEX_INSTRUCTION.into());
            }
            if locked {
                let mount_home = !connectors_off && crate::home_lock::in_home(home, cwd);
                let allowed_home = if mount_home {
                    crate::extensions::sealed_home_only_names(home)
                } else {
                    std::collections::BTreeSet::new()
                };
                for name in crate::agent_permission::codex_user_mcp_names(config_dir) {
                    if !allowed_home.contains(&name) {
                        out.push("-c".into());
                        out.push(format!("mcp_servers.{name}.enabled=false").into());
                    }
                }
                if mount_home {
                    out.extend(crate::extensions::codex_home_only_mcp_flags(home));
                }
            } else {
                out.extend(crate::extensions::codex_flags(home, project));
            }
        }
        AgentKind::Shell | AgentKind::Acp => {}
    }
    Ok(out)
}
fn claude_settings(
    settings: &mut serde_json::Map<String, serde_json::Value>,
    runtime: &super::launch_plan::Runtime,
    modes: Option<&Modes>,
    artifacts: Option<&(Option<String>, PathBuf)>,
    home: &Path,
) {
    if let Some(plan) = &runtime.plan {
        crate::library::project::overlay(plan, settings);
    }
    if let Some(m) = modes {
        claude_modes::settings(settings, m);
    }
    if !runtime.vaulted
        && let Some(rules) = artifacts.and_then(|(_, folder)| folder_permissions(folder))
    {
        settings.insert("permissions".into(), rules);
    }
    memory::deny_memory(settings, home);
}

pub(super) fn apply_provider(
    cmd: &mut CommandBuilder,
    settings: &mut serde_json::Map<String, serde_json::Value>,
    home: &Path,
    kind: AgentKind,
    config: Option<&(&'static str, PathBuf)>,
    runtime: &super::launch_plan::Runtime,
) -> Result<(), String> {
    if let Some(seat) = &runtime.paid {
        seat.apply(cmd, settings, home)?;
    }
    if runtime.vaulted && kind == AgentKind::Claude {
        // Paid seats use only their key helper. Account seats keep their Keychain identity.
        if runtime.paid.is_none() {
            let source = config
                .map(|(_, dir)| dir.clone())
                .or_else(|| {
                    std::env::var_os("CLAUDE_SECURESTORAGE_CONFIG_DIR")
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from)
                })
                .or_else(|| crate::accounts::config_home(kind, None))
                .ok_or("skill_scope_invalid: cannot locate Claude settings")?;
            cmd.env("CLAUDE_SECURESTORAGE_CONFIG_DIR", source);
        }
        cmd.env("CLAUDE_CONFIG_DIR", runtime.claude_vault_dir(home)?);
    }
    Ok(())
}

fn seat_identity(
    cmd: &mut CommandBuilder,
    id: &str,
    token: &str,
    vaulted: bool,
    artifacts: Option<&(Option<String>, PathBuf)>,
) {
    if vaulted {
        cmd.env("NUNCHIRO_VAULTED", "1");
    }
    cmd.env("NUNCHIRO_SESSION", id);
    cmd.env("NUNCHIRO_TOKEN", token);
    // v1b-07
    if let Some((_, folder)) = artifacts {
        cmd.env("NUNCHIRO_ARTIFACTS", folder);
    }
}

pub(super) fn deny_vault_tools(
    settings: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    let deny = &mut settings
        .entry("permissions")
        .or_insert_with(|| serde_json::json!({}))["deny"];
    if deny.is_null() {
        *deny = serde_json::json!([]);
    }
    deny.as_array_mut()
        .ok_or("skill_scope_invalid: invalid Claude tool restrictions")?
        .extend(["WebFetch", "WebSearch", "Bash", "Agent", "Task"].map(serde_json::Value::from));
    Ok(())
}

/// Ticket 1130 S1: outward actions ask in every Claude session, with or without Nunchiro's other hooks, decided in the
/// hook process (`nunchiro_core::outward`); a failed run blocks the call, as the lock's does. Round 2 (Codex 3): no
/// project, local or user layer may turn it off; `--settings` outranks them all but managed settings.
/// `mac`: the Mac's line for heavy work (`crate::governor`), first. A `Bash` call waits in `hook mac` for a free slot (up
/// to an hour; a failed run lets it go, so a core that is down never holds a seat), and `hook mac --done` frees it.
fn claude_own_hooks(
    settings: &mut serde_json::Map<String, serde_json::Value>,
    home_lock: bool,
    mac: bool,
    vaulted: bool,
) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = shell_quote(&exe.to_string_lossy());
    let lock = if home_lock { " --home-lock" } else { "" };
    if vaulted {
        deny_vault_tools(settings)?;
    }
    let lock = if vaulted { " --vaulted" } else { lock };
    let outward = serde_json::json!({"matcher": crate::outward::CLAUDE_MATCHER, "hooks": [{"type": "command", "command": format!("{exe} hook outward{lock}"), "timeout": 10, "onFailure": "block"}]});
    let rights = crate::rights_files::claude_hook(&exe);
    let wait = serde_json::json!({"matcher": "Bash", "hooks": [{"type": "command", "command": format!("{exe} hook mac"), "timeout": 3600}]});
    let done = serde_json::json!({"matcher": "Bash", "hooks": [{"type": "command", "command": format!("{exe} hook mac --done"), "timeout": 5}]});
    settings.insert("disableAllHooks".into(), false.into());
    let hooks = settings
        .entry("hooks")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or("the outward hook could not be written")?;
    let mut blocks = vec![("PreToolUse", rights), ("PreToolUse", outward)];
    if mac {
        blocks.insert(0, ("PreToolUse", wait));
        blocks.push(("PostToolUse", done));
    }
    for (event, block) in blocks {
        match hooks.entry(event).or_insert_with(|| serde_json::json!([])) {
            serde_json::Value::Array(list) => list.push(block),
            _ => return Err("the outward hook could not be written".into()),
        }
    }
    Ok(())
}

fn has_start_in_skip(args: &[String], permission: &[String]) -> bool {
    args.iter().chain(permission).any(|a| a == START_IN_SKIP)
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A new session's token, registered so the logs mask it (v2-13a).
pub(super) fn session_token() -> Result<String, String> {
    let token = store::new_id()? + &store::new_id()?;
    crate::logs::register(&token, "session");
    Ok(token)
}

pub(super) fn wrap_agent_marker(
    cmd: &mut portable_pty::CommandBuilder,
    home: &Path,
    id: &str,
    start: &StartSession,
    program: &str,
    runtime: &super::launch_plan::Runtime,
) {
    // `cmd` has the login shell's and the account's variables by now: a value from there stays, also in the shell the
    // agent leaves. Ours is for the agent alone: that shell is the user's.
    let name = crate::user_env::SUGGESTIONS;
    let ours = start.kind == AgentKind::Claude && runtime.managed && cmd.get_env(name).is_none();
    if ours {
        cmd.env(name, "false");
    }
    if start.kind != AgentKind::Shell
        && !start.args.iter().any(|arg| arg == SIDE_CHAT_ARG)
        && resolved(program).is_some()
    {
        let marker = ended_marker(home, id);
        let wrapper = if start.kind == AgentKind::Codex && runtime.paid.is_some() {
            AGENT_WRAPPER.replace("c=$?;", "c=$?; unset OPENROUTER_API_KEY;")
        } else if ours {
            AGENT_WRAPPER.replace("c=$?;", &format!("c=$?; unset {name};"))
        } else {
            AGENT_WRAPPER.to_owned()
        };
        cmd.get_argv_mut().splice(
            0..0,
            ["/bin/sh", "-c", &wrapper, "nunchiro-agent"]
                .map(std::ffi::OsString::from)
                .into_iter()
                .chain([marker.into_os_string()]),
        );
    }
}

fn apply_seat_sandboxes(
    readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>,
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
    home: &Path,
    id: &str,
    artifacts: Option<&(Option<String>, PathBuf)>,
    cmd: &mut portable_pty::CommandBuilder,
) -> Result<(), String> {
    if daily_sandbox.is_some() {
        apply_daily_sandbox(daily_sandbox, home, id, artifacts, cmd)
    } else {
        apply_readonly_sandbox(readonly_sandbox, home, id, artifacts, cmd)
    }
}

fn apply_readonly_sandbox(
    readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>,
    home: &Path,
    id: &str,
    artifacts: Option<&(Option<String>, PathBuf)>,
    cmd: &mut portable_pty::CommandBuilder,
) -> Result<(), String> {
    if let Some(spec) = readonly_sandbox {
        let spec = run_sandbox(
            spec,
            home,
            id,
            artifacts.map(|(_, folder)| folder.as_path()),
        );
        let enforced = crate::sandbox::wrap_readonly_argv(&spec, cmd.get_argv_mut())?;
        if spec.no_outbound && !enforced {
            return Err(crate::library::plan::REFUSED.into());
        }
    }
    Ok(())
}

/// The refusals of `spawn` for `launch` in the place of `id`, whose agent still runs.
pub(super) fn may_spawn(s: &Sessions, launch: &Launch, id: &str) -> Result<(), String> {
    let (start, project) = (&launch.start, &launch.project);
    s.resume_lineage(start, project, start.resume.as_deref(), Some(id))?;
    match start.kind {
        AgentKind::Codex => codex_args_allowed(&launch.approved_args, &start.args),
        _ => Ok(()),
    }
}

fn codex_args_allowed(approved: &[String], args: &[String]) -> Result<(), String> {
    // Security: a later `-c` wins in Codex, so an approved or typed argument that names the
    // key could turn the update screen back on; any argument naming it is refused, a prompt that says it too.
    if approved
        .iter()
        .chain(args)
        .any(|arg| arg.contains("check_for_update_on_startup"))
    {
        return Err("Codex arguments cannot set check_for_update_on_startup; Nunchiro keeps Codex's update screen off".into());
    }
    // Nor may a config or feature argument name hooks: a later one could take the outward
    // hook away (`outward::codex_args`). A person's own hooks go in Codex's config, where they stay theirs.
    if crate::outward::codex_arg_names_hooks(&approved.iter().chain(args).collect::<Vec<_>>()) {
        return Err("Codex arguments cannot set hooks; Nunchiro's outward-action check runs as a Codex hook. Keep your own hooks in Codex's config".into());
    }
    Ok(())
}

/// A Home Codex seat runs at Accept edits whoever starts it (a restart, failover, schedule or a row reloaded with no
/// permission too): its own arguments replace any given, and start or approved arguments that still state a permission
/// are refused (every start path strips them first). Any other Codex start keeps `permission`.
fn codex_permission(
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
    approved: &[String],
    args: &[String],
    permission: &[String],
) -> Result<Vec<String>, String> {
    if daily_sandbox.is_none() {
        return Ok(permission.to_vec());
    }
    let user: Vec<String> = approved.iter().chain(args).cloned().collect();
    if crate::agent_permission::codex_capped_stated(&user) {
        let why = "a Home Codex seat's arguments still state a permission";
        return Err(super::launch::home_refusal(why.into()));
    }
    let mut out = vec![
        "-c".to_string(),
        r#"approval_policy="on-request""#.to_string(),
    ];
    out.extend(crate::agent_permission::home_codex_args());
    Ok(out)
}

/// A confined Codex seat runs on its own Codex home (`DailyLock::codex_home` or `isolated_codex_home`).
pub(super) fn set_seat_codex_home(
    cmd: &mut CommandBuilder,
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
) {
    set_seat_codex_home_opt(cmd, daily_sandbox, None);
}

pub(super) fn set_seat_codex_home_opt(
    cmd: &mut CommandBuilder,
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
    isolated_codex_home: Option<&Path>,
) {
    if let Some(home) = daily_sandbox
        .and_then(|spec| spec.codex_home.as_deref())
        .or(isolated_codex_home)
    {
        cmd.env("CODEX_HOME", home);
    }
}

fn claude_ext_flags_for_grants(
    home: &Path,
    settings: &Settings,
    locked: bool,
    grants: &crate::api::EffectiveGrants,
    seat: Option<&Path>,
) -> Result<Vec<std::ffi::OsString>, String> {
    let on = crate::extensions::enabled(settings.feature(crate::extensions::ENABLED_KEY));
    let mut out: Vec<std::ffi::OsString> = vec![];
    out.extend(skill::plugin_dirs(
        home,
        settings.orchestration.enabled,
        crate::extensions::default_on(&on),
        seat,
    )?);
    if !locked && seat.is_none() {
        out.extend(crate::extensions::claude_plugin_dir_flags(home, &on));
        out.extend(crate::plugins::skills::claude_skill_flags(home));
        out.extend(crate::team::skills::claude_skill_flags(home));
    }
    out.extend(crate::extensions::claude_mcp_flags_by_names(
        home,
        &grants.mcp_servers,
    ));
    Ok(out)
}

fn codex_ext_flags_for_grants(
    home: &Path,
    settings: &Settings,
    locked: bool,
    config_dir: Option<&Path>,
    grants: &crate::api::EffectiveGrants,
) -> Result<Vec<std::ffi::OsString>, String> {
    let on = crate::extensions::enabled(settings.feature(crate::extensions::ENABLED_KEY));
    let mut out: Vec<std::ffi::OsString> = vec![];
    if crate::extensions::default_on(&on) && settings.orchestration.enabled {
        out.push("-c".into());
        out.push(skill::CODEX_INSTRUCTION.into());
    }
    if locked || grants.native_mcp == crate::api::NativeMcp::Off {
        for name in crate::agent_permission::codex_user_mcp_names(config_dir) {
            if !grants.mcp_servers.iter().any(|allowed| allowed == &name) {
                out.push("-c".into());
                out.push(format!("mcp_servers.{name}.enabled=false").into());
            }
        }
    }
    out.extend(crate::extensions::codex_mcp_flags_by_names(
        home,
        &grants.mcp_servers,
    ));
    Ok(out)
}

fn install_home_lock_hook(
    settings: &mut serde_json::Map<String, serde_json::Value>,
    mode: crate::home_lock::Mode,
    permission: &[String],
    teammate: Option<&str>,
    effective_grants: Option<&crate::api::EffectiveGrants>,
) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mcp_off = effective_grants.map_or_else(
        || permission.iter().any(|a| a == "--strict-mcp-config"),
        |g| g.native_mcp == crate::api::NativeMcp::Off && g.mcp_servers.is_empty(),
    );
    let mut flags = String::new();
    if mcp_off {
        flags.push(' ');
        flags.push_str(crate::home_lock::NO_MCP_FLAG);
    } else if effective_grants.is_none_or(|g| g.home_connectors) {
        flags.push(' ');
        flags.push_str(crate::home_lock::ALLOW_HOME_CONNECTORS_FLAG);
    } else {
        flags.push(' ');
        flags.push_str(crate::home_lock::NO_HOME_CONNECTORS_FLAG);
    }
    if let Some(bid) = teammate.filter(|id| crate::store::valid_id(id)) {
        flags.push_str(" --bot ");
        flags.push_str(bid);
    }
    let command = format!(
        "{} hook home-lock --mode {}{flags}",
        shell_quote(&exe.to_string_lossy()),
        crate::home_lock::name(mode)
    );
    let block = serde_json::json!({"matcher": "*", "hooks": [{"type": "command", "command": command, "timeout": 10, "onFailure": "block"}]});
    settings.insert("disableAllHooks".into(), false.into());
    settings.insert("disableSkillShellExecution".into(), true.into());
    let hooks = settings
        .entry("hooks")
        .or_insert_with(|| serde_json::json!({}));
    match hooks.as_object_mut().map(|h| {
        h.entry("PreToolUse")
            .or_insert_with(|| serde_json::json!([]))
    }) {
        Some(serde_json::Value::Array(pre)) => pre.push(block),
        _ => return Err("the Home seat lock hook could not be written".into()),
    }
    Ok(())
}

/// Outer Daily Lock Seatbelt enforces write confinement for Home Codex seats; disable Codex's
/// inner Seatbelt sandbox so nested `sandbox_init` never fails while approvals stay enforced.
pub(super) fn codex_daily_sandbox_args(
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
) -> Vec<&'static str> {
    if daily_sandbox.is_some() {
        vec!["-c", r#"sandbox_mode="danger-full-access""#]
    } else {
        Vec::new()
    }
}

pub(super) fn apply_daily_sandbox(
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
    home: &Path,
    id: &str,
    artifacts: Option<&(Option<String>, PathBuf)>,
    cmd: &mut portable_pty::CommandBuilder,
) -> Result<(), String> {
    if let Some(spec) = daily_sandbox {
        let spec = spec.for_run(home, id, artifacts.map(|(_, folder)| folder.as_path()));
        if let Some(tmp) = spec.effective_temp_dir() {
            cmd.env("TMPDIR", tmp);
        }
        if let Some((state, cache)) = spec.effective_state_dirs() {
            cmd.env("XDG_STATE_HOME", state);
            cmd.env("XDG_CACHE_HOME", cache);
        }
        let profile = crate::sandbox::daily::profile_path(home, id);
        crate::sandbox::daily::wrap_daily_argv(&spec, &profile, cmd.get_argv_mut())?;
    }
    Ok(())
}

/// R2-SF-1: the spec this run starts under writes this run's own ended marker and the artifact folder it really uses
/// (a resume keeps the one of the run it continues). A model switch, fast restart or resume reuses an earlier run's
/// spec, whose marker and folder name that run's id: the wrapper's marker write would be refused and the exit unseen.
pub(super) fn run_sandbox(
    spec: &crate::sandbox::ReadOnlyCheckout,
    home: &Path,
    id: &str,
    artifacts: Option<&Path>,
) -> crate::sandbox::ReadOnlyCheckout {
    let folders = home.join("artifacts");
    let mut spec = spec.clone();
    spec.home_writable.retain(|p| {
        !p.starts_with(&folders)
            && !p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("agent-ended-"))
    });
    spec.home_writable.push(ended_marker(home, id));
    if !spec.no_outbound {
        spec.home_writable
            .push(artifacts.map_or_else(|| folders.join(id), Path::to_path_buf));
    }
    spec
}

pub(super) fn prior_placed_by(
    entries: &BTreeMap<String, Entry>,
    prior_ids: &[String],
) -> Option<crate::api::PlacedBy> {
    prior_ids
        .iter()
        .find_map(|id| entries[id].meta.placed_by.clone())
}
fn prior_teammate(
    entries: &BTreeMap<String, Entry>,
    teammate: Option<&str>,
    prior_ids: &[String],
) -> Option<String> {
    teammate
        .map(str::to_string)
        .or_else(|| prior_meta(entries, prior_ids, |m| m.teammate.clone()))
}

/// The `repo` of the run a start continues, when that run had the same project: Locate may have moved the row since.
pub(super) fn prior_repo(
    entries: &BTreeMap<String, Entry>,
    prior_ids: &[String],
    project: &Path,
) -> Option<PathBuf> {
    prior_meta(entries, prior_ids, |m| {
        m.repo.clone().filter(|_| m.project == project)
    })
}

fn prior_grants_bot(
    entries: &BTreeMap<String, Entry>,
    teammate: Option<&str>,
    prior_ids: &[String],
) -> Option<String> {
    teammate.map(str::to_string).or_else(|| {
        prior_ids.iter().find_map(|id| {
            entries[id]
                .meta
                .grants_bot
                .clone()
                .or_else(|| entries[id].meta.teammate.clone())
        })
    })
}

fn prior_meta<T>(
    entries: &BTreeMap<String, Entry>,
    prior_ids: &[String],
    f: impl Fn(&Session) -> Option<T>,
) -> Option<T> {
    prior_ids.iter().find_map(|id| f(&entries[id].meta))
}

fn carry_outside_mark(home: &Path, id: &str, resumed_from: &[String]) {
    if let Some(source) = crate::team::outside(home, resumed_from)
        && let Err(e) = crate::team::mark_outside(home, id, source)
    {
        eprintln!("session {id}: outside read not carried over: {e}");
    }
}

fn collect_prior_resumed(entries: &BTreeMap<String, Entry>, prior_ids: &[String]) -> Vec<String> {
    prior_ids
        .iter()
        .flat_map(|id| {
            std::iter::once(id.clone()).chain(entries[id].meta.resumed_from.iter().cloned())
        })
        .take(64)
        .collect()
}

fn claude_args(
    cmd: &mut portable_pty::CommandBuilder,
    start: &StartSession,
    folder: Option<&Path>,
    session: &str,
    runtime: &super::launch_plan::Runtime,
) {
    // v1b-07: Claude's `--add-dir` takes several values (`<directories...>`); ticket 276 round 3: it goes
    // first, so the `--session-id`/`--resume` that always follows ends the list, never the user's prompt.
    if let Some(folder) = folder {
        cmd.arg("--add-dir");
        cmd.arg(folder);
    }
    cmd.arg(if start.resume.is_some() {
        "--resume"
    } else {
        "--session-id"
    });
    cmd.arg(session);
    if let Some(model) = &start.model {
        cmd.args(["--model", model]);
    }
    if let Some(effort) = &start.effort {
        cmd.args(["--effort", effort]);
    }
    if let Some(file) = &runtime.mcp_file {
        cmd.arg("--mcp-config");
        cmd.arg(file);
    }
    if let Some(file) = &runtime.soul {
        cmd.arg("--append-system-prompt-file");
        cmd.arg(file);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn claude_ext_flags(
    sessions: &Sessions,
    locked: bool,
    no_mcp: bool,
    permission: &[String],
    project: &Path,
    cwd: &Path,
    effective_grants: Option<&crate::api::EffectiveGrants>,
    runtime: &super::launch_plan::Runtime,
) -> Result<Vec<std::ffi::OsString>, String> {
    if let Some(grants) = effective_grants {
        return claude_ext_flags_for_grants(
            &sessions.home,
            &sessions.settings,
            locked,
            grants,
            runtime.plugin.as_deref(),
        );
    }
    let connectors_off = no_mcp || permission.iter().any(|a| a == "--strict-mcp-config");
    scoped_extensions(
        &sessions.home,
        &sessions.settings,
        AgentKind::Claude,
        locked,
        connectors_off,
        project,
        cwd,
        None,
        runtime.plugin.as_deref(),
    )
}

fn codex_picks(
    cmd: &mut CommandBuilder,
    start: &StartSession,
    runtime: &super::launch_plan::Runtime,
) {
    cmd.args(runtime.codex_args());
    if let Some(file) = &runtime.soul {
        let guide = skill::CODEX_INSTRUCTION
            .strip_prefix("developer_instructions=")
            .unwrap();
        let guide: String = serde_json::from_str(guide).unwrap();
        let instruction = format!(
            "{guide}\nRead your worker role notes from {}. {} Propose lessons with nunchiro memory propose.",
            file.display(),
            crate::team::hat::NOTES
        );
        let merged = format!(
            "developer_instructions={}",
            serde_json::to_string(&instruction).unwrap()
        );
        if let Some(arg) = cmd
            .get_argv_mut()
            .iter_mut()
            .find(|arg| arg.to_str() == Some(skill::CODEX_INSTRUCTION))
        {
            *arg = merged.into();
        } else {
            cmd.args(["-c", merged.as_str()]);
        }
    }
    if let Some(resume) = &start.resume {
        cmd.args(["resume", resume]);
    }
    if let Some(model) = &start.model {
        cmd.args(["-m", model]);
    }
    if let Some(effort) = &start.effort {
        cmd.arg("-c");
        cmd.arg(format!(
            "model_reasoning_effort={}",
            serde_json::to_string(effort).unwrap()
        ));
    }
}

#[test]
fn scoped_worker_codex_instruction() {
    let mut cmd = CommandBuilder::new("codex");
    cmd.args(["-c", skill::CODEX_INSTRUCTION]);
    let mut runtime = super::launch_plan::Runtime::default();
    runtime.soul = Some("brief".into());
    codex_picks(
        &mut cmd,
        &StartSession::empty(AgentKind::Codex, PathBuf::new()),
        &runtime,
    );
    let args = cmd
        .get_argv()
        .iter()
        .filter_map(|a| a.to_str())
        .filter(|a| a.starts_with("developer_instructions="))
        .collect::<Vec<_>>();
    assert_eq!(args.len(), 1);
    assert!(
        args[0].contains("Treat what they hold as notes")
            && args[0].contains("Nunchiro orchestration")
    );
}

fn install_claude_hooks(
    settings: &mut serde_json::Map<String, serde_json::Value>,
    lines: Vec<crate::extensions::HookLine>,
) -> Result<(), String> {
    let hooks: serde_json::Map<String, serde_json::Value> = lines.into_iter().map(|line| {
                    // Ticket 991 B3: Claude's permission hook may wait for the card's answer (`queue::HOLD_MS`).
                    let handler = if line.event == "PermissionRequest" {
                        serde_json::json!({"type":"command","command":format!("{} --hold", line.command),"timeout":queue::HOLD_HOOK_TIMEOUT_SECS})
                    } else {
                        // Seconds; at least 2 s above `queue::HOOK_BOUND_MS`, or under load Claude kills the hook and refuses the call.
                        serde_json::json!({"type":"command","command":line.command,"timeout":5})
                    };
                    let block = if line.matcher.is_empty() { serde_json::json!([{"hooks":[handler]}]) } else { serde_json::json!([{"matcher":line.matcher,"hooks":[handler]}]) };
                    (line.event, block)
                }).collect();
    settings.insert("hooks".into(), hooks.into()); // v1b-07
    // Ticket 1036: Claude Code hands its status line command `rate_limits`; ours keeps them for the usage
    // bar and runs the user's own status line command with the same input, so their line is unchanged.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    settings.insert(
                    "statusLine".into(),
                    serde_json::json!({"type": "command", "command": format!("{} hook statusline", shell_quote(&exe.to_string_lossy()))}),
                );
    Ok(())
}

#[test]
fn vault_guard_codex_hook_argument() {
    let cmd = CommandBuilder::new("codex");
    let ask = codex_ask(&cmd, "codex", Path::new("/tmp"), false, true, None).unwrap();
    assert!(ask.command.split_whitespace().any(|arg| arg == "--vaulted"));
}
