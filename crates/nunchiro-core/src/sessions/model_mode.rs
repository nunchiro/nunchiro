//! Model, effort and permission-mode changes: the checks, Claude's picker steps and the Shift+Tab walk.
use super::*;
const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("fable", "Fable"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];
const CLAUDE_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
pub(super) const PICKER_OPEN: &[u8] = b"\x1bp"; // Claude's `meta+p` (chat:modelPicker); never `/model`
pub(super) struct Switch {
    pub(super) send: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) confirming: bool,
    pub(super) keys: usize,
    /// When the last key went out, and the output offset at that moment.
    pub(super) sent: std::time::Instant,
    pub(super) seen: u64,
    /// The output offset last observed, and since when it has not moved.
    pub(super) last: u64,
    pub(super) quiet: std::time::Instant,
    /// The screen the last key was sent on; an unchanged screen has not answered it yet.
    pub(super) before: String,
}

/// CHAT-MODELIST: Claude's footer names, least to most access (the list's order; not the cycle's). Claude 2.1.318 cycles
/// auto, manual, accept edits, plan, [bypass permissions], auto, ...: `bypass permissions` is in the cycle only for a
/// session launched with `--allow-dangerously-skip-permissions` (checked against the real CLI), and `auto` only where the
/// account has it. A pick is found by pressing and reading the footer, one key at a time.
pub(super) const MODES: [&str; 5] = [
    "manual",
    "accept edits",
    "plan",
    "auto",
    "bypass permissions",
];
pub(super) const BYPASS: &str = "bypass permissions";
pub(super) const MODE_BUSY: &str = "mode change in progress";
/// A full cycle is at most `MODES.len()` presses; one more would only repeat the start.
const WALK_KEYS: u8 = MODES.len() as u8;
/// Claude redraws its footer within a frame of the key; this long without a change means the key did nothing.
const WALK_WAIT: std::time::Duration = std::time::Duration::from_secs(3);
/// A walk whose output viewer stays behind the PTY this long ends (and releases the hold): the footer cannot be trusted.
pub(super) const WALK_BEHIND: std::time::Duration = std::time::Duration::from_secs(10);
/// CHAT-MODELIST r4: see `Entry::skip_hold`. `unreadable_since`: when the footer last stopped being readable (a transient
/// notice over the mode row); the hold gives up on an unreadable footer after `WALK_BEHIND`, never on a readable one.
pub(super) struct SkipHold {
    pub(super) unreadable_since: Option<std::time::Instant>,
}
/// CHAT-MODELIST: a pick in flight. Each press is an ordinary logged `shift+tab` send; the next one goes only after
/// the footer showed the last one's effect.
pub(super) struct Walk {
    pub(super) target: String,
    /// The footer when the walk began: seeing it again before the target means the cycle has no target.
    pub(super) start: String,
    /// The footer at the last press.
    pub(super) before: String,
    /// The owner picked Bypass permissions itself; that counts only if the walk gets there.
    pub(super) chosen: bool,
    /// Set on the walk that brings a failed walk's session back to its start mode: the first walk's target and why it failed.
    pub(super) failure: Option<(String, String)>,
    pub(super) sent: std::time::Instant,
    pub(super) keys: u8,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Wait,
    Keys(&'static [u8]),
    Done,
    Fail(&'static str),
}

pub(crate) fn check_model(
    kind: AgentKind,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    let efforts: &[&str] = match kind {
        AgentKind::Shell => return Err("a shell session has no model picker".into()),
        // V2-4a: an ACP agent's model and effort are its own Session Config Options.
        AgentKind::Acp => return Err("an ACP agent has no model picker here".into()),
        AgentKind::Claude => {
            if model.is_some_and(|m| !CLAUDE_MODELS.iter().any(|(alias, _)| *alias == m)) {
                return Err("unknown model".into());
            }
            CLAUDE_EFFORTS
        }
        AgentKind::Codex => match model {
            None => crate::agent_models::CODEX_DEFAULT_EFFORTS,
            Some(m) => {
                // A model Codex dropped from its list since a schedule, role or team row saved it still passes when
                // the fixed list has it (the cache can change at any Codex fetch, not only at a Nunchiro update).
                let listed = crate::agent_models::codex();
                let fixed = crate::agent_models::fallback();
                let efforts = &listed
                    .iter()
                    .chain(&fixed)
                    .find(|row| row.value == m)
                    .ok_or("unknown model")?
                    .efforts;
                return match effort {
                    Some(e) if !efforts.iter().any(|x| x == e) => {
                        Err("unknown effort for this model".into())
                    }
                    _ => Ok(()),
                };
            }
        },
    };
    if effort.is_some_and(|e| !efforts.contains(&e)) {
        return Err("unknown effort for this model".into());
    }
    Ok(())
}

/// Ticket 994: a model as its agent names it in short: Claude's alias by its name ("Opus"), any other by its own id.
pub(crate) fn model_name(kind: AgentKind, model: &str) -> String {
    CLAUDE_MODELS
        .iter()
        .find(|(alias, _)| kind == AgentKind::Claude && *alias == model)
        .map_or(model, |(_, name)| name)
        .to_string()
}

/// Ticket 358: the web's `MODEL_NAME` (newDefaults.ts): one argv word that cannot read as a flag.
pub(crate) fn model_word(m: &str) -> bool {
    m.len() <= 128
        && m.starts_with(|c: char| c.is_ascii_alphanumeric())
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/[]-".contains(c))
}
impl Sessions {
    /// Ticket 358: `check_model`, also passing an id the owner stored in Settings > Accounts for this agent. A stored
    /// id has no effort list of its own, so it takes the no-model one.
    pub(super) fn check_stored_model(
        &self,
        kind: AgentKind,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<(), String> {
        let agent = match kind {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            _ => return check_model(kind, model, effort),
        };
        let stored = self
            .settings
            .feature::<serde_json::Value>("agents.custom_models");
        let listed = stored
            .as_ref()
            .and_then(|v| v.get(agent)?.as_array())
            .is_some_and(|list| {
                list.iter()
                    .any(|m| m.get("id").and_then(|i| i.as_str()) == model)
            });
        check_model(kind, model, effort).or_else(|e| {
            if listed && model.is_some_and(model_word) {
                check_model(kind, None, effort)
            } else {
                Err(e)
            }
        })
    }
}

pub(super) fn switch_log(
    id: &str,
    kind: Option<AgentKind>,
    model: &Option<String>,
    effort: &Option<String>,
    result: &str,
) {
    eprintln!(
        "switch session={id} agent={} model={} effort={} result={result}",
        kind.map_or("?".into(), |k| format!("{k:?}").to_lowercase()),
        model.as_deref().unwrap_or("default"),
        effort.as_deref().unwrap_or("default"),
    );
}

/// One step of driving Claude's model picker, read from the current screen only.
pub(crate) fn picker_step(
    screen: &str,
    model: Option<&str>,
    effort: Option<&str>,
    confirming: bool,
) -> Step {
    let lines: Vec<&str> = screen.lines().collect();
    let top = lines.iter().rposition(|l| l.trim() == "Select model");
    let target = model
        .map_or("default", |m| {
            CLAUDE_MODELS
                .iter()
                .find(|(a, _)| *a == m)
                .map_or(m, |(_, label)| label)
        })
        .to_lowercase();
    if confirming {
        // Claude says e.g. "Set model to Sonnet 5.5 for this session only with low effort".
        // Ticket 991 B2 (seen with Claude 2.1.325 at 62 columns): a narrow terminal wraps that line, or cuts it to
        // "Model set to sonnet (claude-sonnet-5-5) for this session…". The screen is read as one run of words; the
        // sentence is what stands between its start and "for this session". Without a start in view, only the whole
        // ending counts (a permission option also says "for this session").
        let flat = flat_words(&lines);
        let confirmed = flat.match_indices("for this session").any(|(at, _)| {
            let said: String = {
                let mut tail: Vec<char> = flat[..at].chars().rev().take(100).collect();
                tail.reverse();
                tail.into_iter().collect()
            };
            let start = ["set model to", "model set to"]
                .iter()
                .filter_map(|k| said.rfind(k))
                .max();
            let whole = flat[at..].starts_with("for this session only");
            let said = start.map_or(said.as_str(), |i| &said[i..]);
            (start.is_some() || whole)
                && !said.contains("currently using")
                && (target == "default" || said.contains(&target))
        }) || {
            // Look 11-17 N3 (Claude 2.1.326 at 44 columns, a narrow Terminal pane): the line is cut before "for this
            // session": "Model set to sonnet (claude-sonnet-5-5)…". Its start, the target and the cut, within one line.
            ["model set to ", "set model to "].iter().any(|start| {
                flat.match_indices(start).any(|(at, _)| {
                    let rest = &flat[at + start.len()..];
                    target != "default"
                        && rest.starts_with(&target)
                        && rest
                            .find('\u{2026}')
                            .is_some_and(|cut| cut < 60 && !rest[..cut].contains("currently using"))
                })
            })
        };
        return if top.is_none() && confirmed {
            Step::Done
        } else {
            Step::Wait
        };
    }
    let Some(top) = top else { return Step::Wait };
    let body = &lines[top + 1..];
    let text = flat_words(body); // ticket 991 B2: the key hints wrap in a narrow terminal
    // A block left in view above the input box is not the live picker (which replaces the box), and without the
    // 2.1.310 key hints a block must carry one 2.1.318 picker line: no key goes to a screen that only looks like it.
    if composer(&lines[top..].join("\n"), AgentKind::Claude).is_some()
        || !(text.contains("to set as default")
            || text.contains("switch between claude models")
            || text.contains("to adjust"))
    {
        return Step::Wait;
    }
    if text.contains("type to search") {
        return Step::Keys(b"\x1b[B"); // leave search mode for the list; letters would filter
    }
    // Rows are `❯ 2. Sonnet   description`; only the focused one carries the cursor.
    let rows: Vec<(usize, bool, String)> = body
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let bare = l.trim_start();
            let rest = bare.strip_prefix('❯').unwrap_or(bare).trim_start();
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let rest = rest[digits..].strip_prefix('.').filter(|_| digits > 0)?;
            let label = rest
                .trim()
                .split("  ")
                .next()?
                .trim_end_matches([' ', '✔', '✓']);
            Some((i, bare.starts_with('❯'), label.to_lowercase()))
        })
        .collect();
    // Ticket 287: Claude 2.1.318 labels rows with versions ("Sonnet 5.5") and lists older ones below ("Sonnet 5"), so
    // an alias names the family and its first row, the newest.
    let is_target = |label: &str| {
        label == target
            || target == "default" && label.starts_with("default")
            || label.split(' ').next() == Some(target.as_str())
    };
    let Some(focused) = rows.iter().position(|(_, f, _)| *f) else {
        return Step::Fail("the picker shows no focused model row");
    };
    let wanted = rows.iter().position(|(_, _, l)| is_target(l));
    if wanted != Some(focused) {
        return match wanted {
            Some(at) if at < focused => Step::Keys(b"\x1b[A"),
            _ => Step::Keys(b"\x1b[B"),
        };
    }
    if let Some(want) = effort {
        // The effort line sits under the list; a row description may say "effort" too.
        let after = rows.last().map_or(0, |(i, _, _)| i + 1);
        let shown = body[after..].iter().find_map(|l| {
            let words: Vec<String> = l.split_whitespace().map(str::to_lowercase).collect();
            let at = words.iter().position(|w| w == "effort")?;
            Some(if at == 0 {
                "unsupported".to_string()
            } else {
                words[at - 1].clone()
            })
        });
        let Some(shown) = shown else {
            return Step::Fail("the picker shows no effort line");
        };
        let order = |e: &str| CLAUDE_EFFORTS.iter().position(|x| *x == e);
        match (order(&shown), order(want)) {
            (Some(a), Some(b)) if a < b => return Step::Keys(b"\x1b[C"),
            (Some(a), Some(b)) if a > b => return Step::Keys(b"\x1b[D"),
            (Some(_), Some(_)) => {}
            _ => return Step::Fail("the picker does not offer that effort for this model"),
        }
    }
    // Claude 2.1.310 draws "s to use this session only" under the list, 2.1.318 draws no key hints; only the
    // confirmation ("... for this session only") proves the key. A hint line that omits `s` is another picker.
    if text.contains("to set as default") && !text.contains("use this session only") {
        return Step::Fail("the picker offers no session-only choice");
    }
    Step::Keys(b"s")
}
impl Sessions {
    pub(super) fn switch_model(
        &mut self,
        id: &str,
        model: Option<String>,
        effort: Option<String>,
    ) -> Response {
        let meta = self.entry(id)?.meta.clone();
        if meta.model_strict && model.is_some() && model != meta.model {
            return Err(
                "staffing_model_conflict: the running model does not match the staffed seat".into(),
            );
        }
        // Ticket 358: an ACP agent's model is its own config option, set over ACP and only to a value it reported.
        // Ticket 994: its thinking level likewise, only to a value it listed (any other keeps the old refusal).
        if meta.kind == AgentKind::Acp {
            if model.is_none() && effort.is_none() {
                return Err("pick one of the agent's models".into());
            }
            let acp = self.entry(id)?.acp.as_mut().ok_or("agent is not running")?;
            acp.switch(model, effort)?;
            return Ok(Reply::Ack);
        }
        // Ticket 358: Claude's own picker, which this switch walks, lists only its models, so a custom id starts a
        // new Claude session and never switches one; Codex restarts with `--model` and can take it.
        if meta.kind == AgentKind::Codex {
            self.check_stored_model(meta.kind, model.as_deref(), effort.as_deref())?;
        } else {
            check_model(meta.kind, model.as_deref(), effort.as_deref())?;
        }
        handoff::check_switch_against_handoffs(
            self.entry(id)?,
            model.as_deref(),
            effort.as_deref(),
        )?;
        let (snapshot, screen) = self.switch_checks(id, meta.kind)?; // W35: claude_modes.rs
        if meta.kind == AgentKind::Codex {
            let args = carried_codex_args(self.entry(id)?.args.as_deref())?;
            return self.restart_resumed(id, args, model, effort, None); // claude_modes.rs, shared with fast mode
        }
        if !crate::delivery::ready(meta.kind, &snapshot.attention, &snapshot.pending, &screen) {
            return Err("Claude is not at its prompt".into());
        }
        let content = format!(
            "model picker: {} · effort {} · this session only",
            model.as_deref().unwrap_or("default"),
            effort.as_deref().unwrap_or("unchanged")
        );
        let send = self.begin_send("user", id, content, vec![], false, "attempting")?;
        if let Err(error) = crate::pty::write_seat_text(self.live(id)?, id, PICKER_OPEN) {
            self.finish_send(id, &send.id, "failed")?;
            return Err(error);
        }
        let now = std::time::Instant::now();
        let entry = self.entry(id)?;
        let seen = entry.observer.output_offset;
        entry.switch = Some(Switch {
            send: send.id.clone(),
            model,
            effort,
            confirming: false,
            keys: 1,
            sent: now,
            seen,
            last: seen,
            quiet: now,
            before: screen.clone(),
        });
        Ok(Reply::Delivery { send })
    }
    /// CHAT-MODELIST: whether other input to this session is held (see `send_inner`).
    /// Held while a walk runs, and after a walk that failed with the footer in (or last seen in) Skip permissions the
    /// owner never confirmed: until a mode other than that is positively read (`settle_walks`), so neither a refused
    /// pick nor a footer notice over the mode row lifts it. A turn must not start in a mode the owner only passed through.
    pub(super) fn walk_hold(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| {
            e.walk.is_some()
                || e.skip_hold.is_some() && !e.skip_chosen && e.meta.state == SessionState::Running
        })
    }
    /// CHAT-MODELIST (ticket 285): starts the walk to `mode`. Only the owner's click gets here (`check_agent` refuses a
    /// session caller, the server's remote list a forwarded one); `sender` is checked again because Skip permissions
    /// turns off every permission prompt. The first press is the same logged `shift+tab` send the chip used, so every
    /// refusal of that path (a dialog on screen, not at the composer, busy, queue blocked) holds here too.
    /// Ticket 362: the stored Claude choice is Ask, whose sessions leave Bypass permissions out of the cycle.
    pub(super) fn claude_asks(&self) -> bool {
        let stored = self
            .settings
            .features
            .get(crate::agent_permission::FEATURE_KEY);
        crate::agent_permission::stored_choice(stored, "claude") == PermissionChoice::Ask
    }
    fn check_mode_ceilings(&self, id: &str, meta: &Session, mode: &str) -> Result<(), String> {
        // Carbon M1 + Fable S2: persisted remote MachineStart ceiling applies even when Destination allows Full access.
        if let Some(access) = meta.machine_access
            && access < crate::machines::MachineAccess::FullAccess
        {
            let cap = crate::agent_permission::capped_choice(access, PermissionChoice::FullAccess);
            crate::caps::check_claude_mode_switch(cap, mode)?;
        }
        // ORCH-2 K3 step 5: a session the core or another session started stays under its place's ceiling, a
        // read-only one (its launch or its seat) under `Ask`, and a child under its parent's mode.
        let ledger = crate::ledger::Ledger::open(&self.home).load_snapshot();
        let read_only = self.launched_read_only(id) || ledger.seats_read_only(&[id.to_string()]);
        if meta.parent.is_some() || meta.no_mcp || read_only {
            let place = ledger.place(&meta.project);
            let parent = meta.parent.as_deref().map(|p| {
                crate::caps::ran_choice(
                    self.entries.get(p).and_then(|e| e.meta.ran_mode.as_deref()),
                )
            });
            let cap = crate::caps::session_ceiling(&place.seats, read_only, parent);
            crate::caps::check_claude_mode_switch(cap, mode)?;
        }
        Ok(())
    }
    pub(super) fn set_mode(&mut self, sender: &str, id: &str, mode: &str) -> Response {
        self.set_mode_inner(sender, id, mode, false)
    }
    #[cfg(test)]
    pub(super) fn set_mode_relayed(&mut self, id: &str, mode: &str) -> Response {
        self.set_mode_inner("user", id, mode, true)
    }
    fn set_mode_inner(&mut self, sender: &str, id: &str, mode: &str, from_relay: bool) -> Response {
        if sender != "user" {
            return Err("operation not granted".into());
        }
        self.refresh()?;
        self.observe()?;
        let meta = self.entry(id)?.meta.clone();
        if meta.kind == AgentKind::Acp {
            return self.set_acp_mode(id, &meta, mode, from_relay);
        }
        if !MODES.contains(&mode) {
            return Err(format!("unknown mode: {mode}"));
        }
        if meta.kind != AgentKind::Claude {
            return Err("only Claude sessions have a live permission-mode cycle".into());
        }
        // Synced core Allow Full access master lock refuses Full access before any key or composer check.
        if mode == BYPASS && !super::settings::allow_full_access(&self.settings, &self.home) {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        self.check_mode_ceilings(id, &meta, mode)?;
        if self.entry(id)?.walk.is_some() {
            return Err("a mode change is already running for this session".into());
        }
        if self.entry(id)?.switch.is_some() {
            return Err("model switch in progress".into());
        }
        self.current(id)?;
        let screen = self.entry(id)?.observer.screen.text();
        let Some(current) = permission_mode(&screen, meta.kind) else {
            return Err("agent is not at its composer; mode not changed".into());
        };
        if mode == BYPASS {
            self.check_claude_bypass(id, &meta, &current)?;
        }
        if current == mode {
            let entry = self.entry(id)?;
            entry.skip_chosen |= mode == BYPASS; // the owner's pick, with the footer already there
            entry.walk_error = None;
            return Ok(Reply::Ack);
        }
        let reply = self.send_inner(
            "user",
            id,
            String::new(),
            vec!["shift+tab".into()],
            false,
            true,
        )?;
        // The pick counts once the walk has reached Bypass permissions (`advance_walks`), not when it starts. The last
        // failure shows until here: a pick refused before its first press leaves it (and the hold) as they were.
        let entry = self.entry(id)?;
        entry.walk_error = None;
        entry.walk = Some(Walk {
            target: mode.into(),
            chosen: mode == BYPASS,
            failure: None,
            start: current.clone(),
            before: current,
            sent: std::time::Instant::now(),
            keys: 1,
        });
        Ok(reply)
    }
    fn check_claude_bypass(
        &mut self,
        id: &str,
        meta: &Session,
        current: &str,
    ) -> Result<(), String> {
        if current != BYPASS {
            let (config, cwd) = (meta.config_dir.clone(), meta.cwd.clone());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::agent_permission::claude_limits(
                    config.as_deref(),
                    &cwd,
                ));
            });
            let limits = rx
                .recv_timeout(std::time::Duration::from_millis(300))
                .unwrap_or_default();
            self.entry(id)?.bypass_disabled = limits.bypass_disabled;
            if limits.bypass_disabled {
                return Err("bypass permissions is turned off by Claude's settings (disableBypassPermissionsMode)".into());
            }
        }
        let asks = self.claude_asks();
        let allow_full = super::settings::allow_full_access(&self.settings, &self.home);
        let what = match skip_state(self.entry(id)?, Some(current), asks, allow_full) {
            SkipPermissions::Locked => return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into()),
            SkipPermissions::Unavailable => "start a new session to use it",
            SkipPermissions::NeedsSetting => {
                "change the permission setting and start a new session"
            }
            _ => "",
        };
        if !what.is_empty() {
            return Err(format!(
                "skip permissions is not in this session's mode cycle: {what}"
            ));
        }
        Ok(())
    }
    /// Live `session/set_mode` for advertised ACP modes, or startup-only update (`Applies after restart`)
    /// for launch-only modes on local owner sessions. Enforces `Allow Full access` core lock and seat ceilings.
    fn set_acp_mode(&mut self, id: &str, meta: &Session, mode: &str, from_relay: bool) -> Response {
        use crate::api::CanonicalMode;
        if meta.side_chat {
            return Err("this session keeps the settings it started with".into());
        }
        let canonical = crate::caps::canonical::from_native(AgentKind::Acp, mode)
            .ok_or_else(|| format!("unknown mode: {mode}"))?;
        let allow_full = super::settings::allow_full_access(&self.settings, &self.home);
        if canonical == CanonicalMode::FullAccess && !allow_full {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
        let ledger = crate::ledger::Ledger::open(&self.home).load_snapshot();
        let ceiling = acp_mode_ceiling_with(self, &ledger, id, meta, allow_full);
        let check_val =
            crate::caps::canonical::to_native(AgentKind::Acp, canonical).unwrap_or("turbo");
        crate::caps::check_acp_mode_option(ceiling, check_val)?;
        if meta.state != SessionState::Running {
            return Err("agent is not running".into());
        }
        let (has_live, can_launch, launch_only_allowed) = {
            let acp = self
                .entries
                .get(id)
                .and_then(|e| e.acp.as_ref())
                .ok_or("agent is not running")?;
            if !acp.handshaken() {
                return Err("agent is starting".into());
            }
            (
                acp.has_live_mode(canonical),
                acp.can_launch_only_mode(canonical),
                acp_launch_only_allowed(self, &ledger, id, meta, acp, from_relay),
            )
        };
        if has_live {
            let sent_rpc = self
                .entry(id)?
                .acp
                .as_mut()
                .ok_or("agent is not running")?
                .start_live_mode_switch(canonical, ceiling)?;
            let ran_canon = meta
                .ran_mode
                .as_deref()
                .and_then(|r| crate::caps::canonical::from_native(AgentKind::Acp, r));
            let downgrade = ran_canon.is_some_and(|r| {
                crate::acp::modes::mode_rank(canonical) < crate::acp::modes::mode_rank(r)
            });
            if (!sent_rpc && ran_canon != Some(canonical)) || downgrade {
                self.entry(id)?.meta.ran_mode = Some(canonical.as_str().into());
                self.save()?;
            }
            self.changed();
            return Ok(Reply::ModeUpdated {
                mode: canonical,
                live: true,
                applies_after_restart: false,
            });
        }
        if !can_launch {
            return Err("this agent does not support that mode".into());
        }
        if !launch_only_allowed {
            return Err(
                "launch-only mode changes are only available on local owner sessions".into(),
            );
        }
        let choice = crate::caps::canonical::to_choice(canonical);
        self.set_agent_permission(AgentKind::Acp, choice, meta.acp_agent.as_deref())?;
        if let Some(acp) = self.entry(id)?.acp.as_mut() {
            acp.mark_pending_restart_mode(canonical);
        }
        self.changed();
        Ok(Reply::ModeUpdated {
            mode: canonical,
            live: false,
            applies_after_restart: true,
        })
    }
    /// CHAT-MODELIST: one verified step per tick: the footer shows the target (done), moved to another mode (press
    /// again), came back to where it started (the cycle has no target), or did not move for `WALK_WAIT` (stop). Never
    /// a key from a stale screen, and never a key while no composer shows.
    pub(super) fn advance_walks(&mut self) {
        let ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.walk.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        if !ids.is_empty() {
            self.changed(); // as `settle_walks`
        }
        for id in ids {
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let walk = entry.walk.as_ref().unwrap();
            let seen = permission_mode(&entry.observer.screen.text(), entry.meta.kind);
            let outcome: Result<bool, String> = if !entry.agent_live() {
                Err("the session ended".into())
            } else if entry.observer.behind {
                if walk.sent.elapsed() > WALK_BEHIND {
                    Err("the terminal output is behind: the footer cannot be trusted; mode not confirmed".into())
                } else {
                    continue;
                }
            } else {
                match seen.as_deref() {
                    Some(m) if m == walk.target => Ok(true),
                    Some(m) if m != walk.before && m == walk.start => {
                        Err(format!("this session's mode cycle has no {}", walk.target))
                    }
                    Some(m) if m != walk.before && walk.keys >= WALK_KEYS => {
                        Err(format!("did not reach {} in a full cycle", walk.target))
                    }
                    Some(m) if m != walk.before => Ok(false),
                    _ if walk.sent.elapsed() > WALK_WAIT => {
                        Err("the footer did not change; mode not changed".into())
                    }
                    _ => continue,
                }
            };
            match outcome {
                Ok(true) => finish_walk(entry),
                Ok(false) => {
                    let m = seen.clone().unwrap();
                    match self.send_inner(
                        "user",
                        &id,
                        String::new(),
                        vec!["shift+tab".into()],
                        false,
                        true,
                    ) {
                        Ok(_) => {
                            let walk = self.entry(&id).unwrap().walk.as_mut().unwrap();
                            walk.before = m;
                            walk.sent = std::time::Instant::now();
                            walk.keys += 1;
                        }
                        Err(error) => self.end_walk(&id, seen, error),
                    }
                }
                Err(error) => self.end_walk(&id, seen, error),
            }
        }
    }
    /// A walk is over the moment the footer the observer has read shows its target: ending it here (every request
    /// observes first) means a pick right after the footer reached the target is not refused as busy, and the confirm
    /// that came with it is already kept.
    pub(super) fn settle_walks(&mut self) {
        // A walk or hold can end on the clock alone (`WALK_BEHIND`): the window's snapshot key is moved while one runs.
        if self
            .entries
            .values()
            .any(|e| e.walk.is_some() || e.skip_hold.is_some())
        {
            self.changed();
        }
        let (settings, home) = (&self.settings, &self.home);
        let mut allow_full = None;
        for entry in self.entries.values_mut() {
            let reached = entry.walk.as_ref().is_some_and(|w| {
                entry.agent_live()
                    && !entry.observer.behind
                    && permission_mode(&entry.observer.screen.text(), entry.meta.kind).as_deref()
                        == Some(w.target.as_str())
            });
            if reached {
                finish_walk(entry);
            }
            // The hold after a failed walk: lifted by a positive read of another mode (or the owner's confirm, or the
            // session ending); an unreadable footer (or a stale screen: the observer is behind) keeps it, up to
            // `WALK_BEHIND`.
            if entry.skip_hold.is_some() {
                let seen = (!entry.observer.behind)
                    .then(|| permission_mode(&entry.observer.screen.text(), entry.meta.kind))
                    .flatten();
                // An earlier pick of Skip permissions counts only while Allow Full access is on.
                let skip_ok = entry.skip_chosen
                    && *allow_full
                        .get_or_insert_with(|| super::settings::allow_full_access(settings, home));
                let over =
                    !entry.agent_live() || skip_ok || seen.as_deref().is_some_and(|m| m != BYPASS);
                if over {
                    entry.skip_hold = None;
                } else if let Some(hold) = entry.skip_hold.as_mut() {
                    if seen.is_some() {
                        hold.unreadable_since = None;
                    } else {
                        let since = *hold
                            .unreadable_since
                            .get_or_insert_with(std::time::Instant::now);
                        if since.elapsed() > WALK_BEHIND {
                            entry.skip_hold = None;
                        }
                    }
                }
            }
        }
    }
    /// A walk that stopped short. Crossing Skip permissions on the way to another mode must not leave the session
    /// there unconfirmed: a walk back to the start mode follows (its first press is the walk's own key, never held back
    /// by the walk it ends; the hold stays until the footer has left Skip permissions). If even that press fails, the
    /// reason says where the session is left.
    fn end_walk(&mut self, id: &str, seen: Option<String>, error: String) {
        let allow_full = super::settings::allow_full_access(&self.settings, &self.home);
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let walk = entry.walk.take().unwrap();
        // An earlier pick of Skip permissions counts only while Allow Full access is on.
        let skip_ok = entry.skip_chosen && allow_full;
        let in_skip = seen.as_deref() == Some(BYPASS) && !skip_ok;
        // Last read in Skip permissions and now unreadable: it may still be there. Hold either way.
        let maybe_in_skip = in_skip || (seen.is_none() && walk.before == BYPASS && !skip_ok);
        if maybe_in_skip {
            entry.skip_hold = Some(SkipHold {
                unreadable_since: None,
            });
        }
        let (target, mut reason) = match walk.failure.clone() {
            Some((first, why)) => (first, format!("{why}; {error}")),
            None => (walk.target.clone(), error),
        };
        if in_skip {
            if walk.failure.is_none() && walk.start != BYPASS {
                match self.send_inner(
                    "user",
                    id,
                    String::new(),
                    vec!["shift+tab".into()],
                    false,
                    true,
                ) {
                    Ok(_) => {
                        if let Some(entry) = self.entries.get_mut(id) {
                            entry.walk = Some(Walk {
                                target: walk.start.clone(),
                                start: BYPASS.into(),
                                before: BYPASS.into(),
                                chosen: false,
                                failure: Some((target, reason)),
                                sent: std::time::Instant::now(),
                                keys: 1,
                            });
                        }
                        return;
                    }
                    Err(left) => {
                        reason = format!(
                            "{reason}; the session is still in Skip permissions (leaving it failed: {left})"
                        );
                    }
                }
            } else {
                reason = format!("{reason}; the session is still in Skip permissions");
            }
        }
        if let Some(entry) = self.entries.get_mut(id) {
            entry.walk_error = Some(ModeWalk {
                target,
                error: Some(reason),
            });
        }
    }
    pub(super) fn advance_switches(&mut self) -> Result<(), String> {
        let now = std::time::Instant::now();
        let ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.switch.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let entry = self.entry(&id)?;
            let offset = entry.observer.output_offset;
            let ended = !entry.agent_live() || entry.pty.is_none();
            let behind = entry.observer.behind; // v1a-19 r3
            let screen = entry.observer.screen.text();
            let switch = entry.switch.as_mut().unwrap();
            if offset != switch.last {
                (switch.last, switch.quiet) = (offset, now);
            }
            let fresh = offset > switch.seen
                && now - switch.quiet >= SWITCH_SETTLE
                && screen != switch.before;
            let elapsed = now - switch.sent;
            let mut step = if ended {
                Step::Fail("the session ended")
            } else if behind {
                // v1a-19 r3: no key from a stale screen, not even the failure's Esc; the deadline waits too.
                continue;
            } else if !fresh {
                Step::Wait
            } else {
                picker_step(
                    &screen,
                    switch.model.as_deref(),
                    switch.effort.as_deref(),
                    switch.confirming,
                )
            };
            if step == Step::Wait
                && elapsed > std::time::Duration::from_secs(if switch.confirming { 10 } else { 4 })
            {
                step = Step::Fail("the picker did not show what was expected in time");
            }
            if matches!(step, Step::Keys(_)) && switch.keys >= 40 {
                step = Step::Fail("the picker did not reach the choice");
            }
            match step {
                Step::Wait => {}
                Step::Keys(bytes) => {
                    let switch = self.entry(&id)?.switch.as_mut().unwrap();
                    switch.keys += 1;
                    (switch.sent, switch.seen) = (now, offset);
                    switch.before = screen.clone();
                    if bytes == b"s" {
                        switch.confirming = true;
                    }
                    if let Err(e) = crate::pty::write_seat_text(self.live(&id)?, &id, bytes) {
                        eprintln!("switch write failed: {e}");
                    }
                }
                Step::Done | Step::Fail(_) => {
                    let switch = self.entry(&id)?.switch.take().unwrap();
                    let result = if let Step::Fail(reason) = step {
                        clean_failed_switch(self, &id, ended, &screen, &switch.send, reason);
                        format!("failed: {reason}")
                    } else {
                        let entry = self.entry(&id)?;
                        // Default effort leaves Claude's effort alone unless the model changed.
                        if switch.effort.is_some() || entry.meta.model != switch.model {
                            entry.meta.effort = switch.effort.clone();
                        }
                        entry.meta.model = switch.model.clone();
                        "switched".into()
                    };
                    self.finish_send(
                        &id,
                        &switch.send,
                        if step == Step::Done {
                            "delivered"
                        } else {
                            "failed"
                        },
                    )?;
                    switch_log(
                        &id,
                        Some(AgentKind::Claude),
                        &switch.model,
                        &switch.effort,
                        &result,
                    );
                }
            }
        }
        Ok(())
    }
}

/// Cleans up a failed Claude model-picker switch: raises any dialog beside the picker as a card,
/// otherwise closes the picker or backspaces any leaked `p`/`s` keys, and records the failure reason.
fn clean_failed_switch(
    sessions: &mut Sessions,
    id: &str,
    ended: bool,
    screen: &str,
    send_id: &str,
    reason: &str,
) {
    // v1a-22: the key closes the picker or takes back the typed `p`/`s` (meta+p rebound); a dialog
    // on this tick's screen gets no key and becomes a card, an ended session gets nothing.
    if ended {
    } else if let Some(item) = dialog_beside_picker(screen) {
        // The send still closes below; a card error must not leave it attempting.
        if let Err(error) =
            sessions
                .queue
                .screen(id, item.kind, item.text, item.choices, queue::now_ms())
        {
            eprintln!("switch dialog card failed: {error}");
        }
    } else {
        // Ticket 287: every key the switch can have typed into the box (`p` when meta+p is
        // rebound, then `s`) is taken back with one Backspace each; otherwise Esc closes the picker.
        let typed =
            composer(screen, AgentKind::Claude).filter(|t| ["p", "s", "ps"].contains(&t.as_str()));
        if let Ok(pty) = sessions.live(id) {
            let keys = typed.map_or_else(|| b"\x1b".to_vec(), |t| b"\x7f".repeat(t.len()));
            let _ = crate::pty::write_seat_text(pty, id, &keys);
        }
    }
    next_switch::fail_claude_switch(sessions, id, send_id, reason);
}

/// True when `request` is `Request::SetMode` (kept in domain layer for transport relay checks).
pub(crate) fn is_set_mode_request(request: &Request) -> bool {
    matches!(
        request,
        Request::Permission(crate::api::PermissionReq::SetMode { .. })
    )
}

/// Dispatches an owner socket request with the eagerly-computed fail-closed `from_relay` flag,
/// preserving `Sessions::handle`'s `self.left` and `self.changed()` invariants.
pub(crate) fn handle_heard_with_relay(
    sessions: &mut Sessions,
    request: Request,
    from_relay: bool,
) -> Response {
    if from_relay
        && matches!(
            request,
            Request::Permission(crate::api::PermissionReq::SetMode { .. })
        )
    {
        if !crate::access::access_row(&request).idle_read {
            sessions.changed();
        }
        if sessions.left {
            return Err("core is stopping".into());
        }
        let Request::Permission(crate::api::PermissionReq::SetMode { id, mode }) = request else {
            unreachable!();
        };
        return sessions.set_mode_inner("user", &id, &mode, true);
    }
    sessions.handle_heard(request)
}

/// Effective ceiling for a live ACP session: `Ask` when read-only, `AcceptEdits` on a Home seat
/// (`DL-A7`), `machine_access` cap for relayed starts below `FullAccess`, parent/place/ledger/schedule
/// ceiling for child or staffed seats, and `Auto` while `Allow Full access` is off.
pub(super) fn acp_mode_ceiling_with(
    sessions: &Sessions,
    ledger: &crate::ledger::LedgerSnapshot,
    id: &str,
    meta: &Session,
    allow_full: bool,
) -> PermissionChoice {
    acp_ceiling_inner(sessions, ledger, id, meta, allow_full, true)
}

/// Same ceiling as `acp_mode_ceiling_with` without the `read_only` -> `Ask` short-circuit, so
/// non-Home `--read-only` ACP reviewers still respect `machine_access`, `home_lock`, `place.seats`,
/// parent mode, and `strict_mode_ceiling` when deciding strict read-only inspection auto-allow.
pub(super) fn acp_readonly_auto_ceiling_with(
    sessions: &Sessions,
    ledger: &crate::ledger::LedgerSnapshot,
    id: &str,
    meta: &Session,
    allow_full: bool,
) -> PermissionChoice {
    acp_ceiling_inner(sessions, ledger, id, meta, allow_full, false)
}

fn acp_ceiling_inner(
    sessions: &Sessions,
    ledger: &crate::ledger::LedgerSnapshot,
    id: &str,
    meta: &Session,
    allow_full: bool,
    cap_read_only: bool,
) -> PermissionChoice {
    let mut cap = if allow_full {
        PermissionChoice::FullAccess
    } else {
        PermissionChoice::Auto
    };
    // Only the inspected seat can skip its own read-only cap. For each ancestor
    // meet both its live mode and its limits, even if a child still records Auto.
    let mut seen = std::collections::BTreeSet::new();
    let (mut current, mut seat) = (id, meta);
    loop {
        if seen.len() == 16 || !seen.insert(current) {
            return PermissionChoice::Ask;
        }
        cap = crate::caps::meet(
            cap,
            acp_seat_ceiling(
                sessions,
                ledger,
                current,
                seat,
                cap_read_only || current != id,
            ),
        );
        let Some(parent) = seat.parent.as_deref() else {
            return cap;
        };
        let Some(entry) = sessions.entries.get(parent) else {
            return PermissionChoice::Ask;
        };
        cap = crate::caps::meet(cap, crate::caps::ran_choice(entry.meta.ran_mode.as_deref()));
        if cap == PermissionChoice::Ask {
            return cap;
        }
        (current, seat) = (parent, &entry.meta);
    }
}

fn acp_seat_ceiling(
    sessions: &Sessions,
    ledger: &crate::ledger::LedgerSnapshot,
    id: &str,
    meta: &Session,
    cap_read_only: bool,
) -> PermissionChoice {
    let ledger_task = ledger.of_seat(id);
    if cap_read_only {
        let read_only = meta.read_only
            || sessions.launched_read_only(id)
            || ledger.seats_read_only(&[id.to_string()]);
        if read_only {
            return PermissionChoice::Ask;
        }
    }
    let mut cap = PermissionChoice::FullAccess;
    if let Some(access) = meta.machine_access
        && access < crate::machines::MachineAccess::FullAccess
    {
        let mcap = crate::agent_permission::capped_choice(access, PermissionChoice::FullAccess);
        cap = crate::caps::meet(cap, mcap);
    }
    let home_lock = meta.home_lock
        || crate::home_lock::in_home(&sessions.home, &meta.cwd)
        || crate::home_lock::in_home(&sessions.home, &meta.project);
    if home_lock {
        cap = crate::caps::meet(cap, PermissionChoice::AcceptEdits);
    }
    if meta.parent.is_some() || meta.no_mcp || ledger_task.is_some() || meta.schedule.is_some() {
        let place = ledger.place(&meta.project);
        let seat_cap = crate::caps::ceiling(&place.seats);
        cap = crate::caps::meet(cap, seat_cap);
        if let Some(task) = ledger_task
            && let Some(seat) = task.seats.iter().find(|s| s.session == id)
        {
            if cap_read_only && !seat.writes {
                return PermissionChoice::Ask;
            }
            cap = crate::caps::meet(cap, crate::caps::of_seat(seat, &place).permission);
        }
    }
    if let Some(strict) = sessions
        .entries
        .get(id)
        .and_then(|e| e.acp.as_ref())
        .and_then(crate::acp::Acp::strict_mode_ceiling)
    {
        cap = crate::caps::meet(cap, crate::caps::canonical::to_choice(strict));
    }
    cap
}

/// Launch-only (`Applies after restart`) updates to global `agents.permission` are allowed only for
/// local, writable, non-Home, non-child, non-staffed, non-scheduled, non-machine-relayed owner sessions
/// whose `agents.toml` entry does not hardcode an explicit `--mode` or skip/bypass flag.
pub(super) fn acp_launch_only_allowed(
    sessions: &Sessions,
    ledger: &crate::ledger::LedgerSnapshot,
    id: &str,
    meta: &Session,
    acp: &crate::acp::Acp,
    from_relay: bool,
) -> bool {
    if from_relay
        || meta.machine.is_some()
        || meta.machine_access.is_some()
        || meta.remote_worker
        || meta.parent.is_some()
        || meta.no_mcp
        || meta.teammate.is_some()
        || meta.schedule.is_some()
        || meta.token_origin.is_some()
        || meta.side_chat
        || meta.read_only
        || meta.home_lock
        || acp.entry_has_fixed_mode()
        || acp.strict_mode_ceiling().is_some()
    {
        return false;
    }
    if sessions.launched_read_only(id)
        || crate::home_lock::in_home(&sessions.home, &meta.cwd)
        || crate::home_lock::in_home(&sessions.home, &meta.project)
        || ledger.of_seat(id).is_some()
        || ledger.seats_read_only(&[id.to_string()])
    {
        return false;
    }
    true
}

/// A walk reached its target: it ends, its Skip confirm is kept, and a walk back from a failure says so.
fn finish_walk(entry: &mut Entry) {
    let Some(walk) = entry.walk.take() else {
        return;
    };
    entry.skip_chosen |= walk.chosen;
    entry.walk_error = walk.failure.map(|(target, why)| ModeWalk {
        target,
        error: Some(format!("{why}; back in {}", walk.target)),
    });
}
/// CHAT-MODELIST: Claude puts `bypass permissions` into its Shift+Tab cycle only for a session launched with
/// `--allow-dangerously-skip-permissions` (or in it already, `--dangerously-skip-permissions`). `current` is the footer.
pub(super) fn skip_state(
    entry: &Entry,
    current: Option<&str>,
    asks: bool,
    allow_full_access: bool,
) -> SkipPermissions {
    // A resumed or restored session has no launch args (`None`): its cycle may hold Skip permissions, so it is offered
    // and the walk finds out from the footer, one key at a time (it stops with a reason when the cycle has none).
    let lists = |args: &[String]| args.iter().any(|a| a == ALLOW_SKIP || a == START_IN_SKIP);
    let launched = entry.args.as_deref().is_none_or(lists) || lists(&entry.permission);
    if !allow_full_access
        || entry
            .meta
            .machine_access
            .is_some_and(|a| a < crate::machines::MachineAccess::FullAccess)
    {
        SkipPermissions::Locked
    } else if current == Some(BYPASS) {
        SkipPermissions::Available
    } else if entry.bypass_disabled {
        SkipPermissions::Disabled
    } else if launched {
        SkipPermissions::Available
    } else if asks {
        SkipPermissions::NeedsSetting
    } else {
        SkipPermissions::Unavailable
    }
}

pub(super) fn handle_switch_model(
    sessions: &mut Sessions,
    id: &str,
    model: Option<String>,
    effort: Option<String>,
    ultracode: Option<bool>,
    fast: Option<bool>,
) -> Response {
    if let Some(on) = ultracode {
        return sessions.ultracode_toggle(id, on);
    }
    if let Some(on) = fast {
        return sessions.fast_restart(id, on);
    }
    let result = sessions.switch_model(id, model.clone(), effort.clone());
    if result.is_ok()
        && let Some(e) = sessions.entries.get_mut(id)
        && e.delivery
            .next_switch
            .as_ref()
            .is_some_and(|ns| !ns.is_applying())
    {
        e.delivery.next_switch = None;
        sessions.changed();
    }
    if let Err(error) = &result {
        switch_log(id, None, &model, &effort, &format!("refused: {error}"));
    }
    result
}
