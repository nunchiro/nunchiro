//! The local paid route has no owner account. Only the receipt can carry a spend lease.
use super::{
    AccountPermit, AgentKind, Billing, Harness, HarnessFacts, Instant, Launch, Path, PathBuf,
    Pending, PoolFacts, PoolId, Reservation, Sessions, SignedIn, StartSession, Supply, Value,
    billing, facts, json, meter,
};
use crate::providers::openrouter::{self as provider, meter::SpendLease};
use std::cell::Cell;

pub(super) fn include(world: &mut Supply, home: &Path) {
    if world.overflow.is_none() && !provider::has_key(home) {
        return;
    }
    let h = world
        .overflow
        .as_ref()
        .map(|o| o.harness.clone())
        .unwrap_or_else(|| Harness("claude".into()));
    if h.as_str() == "acp:hermes" && !world.harnesses.iter().any(|x| x.harness == h) {
        world.harnesses.push(HarnessFacts {
            harness: h.clone(),
            models: vec![],
            folder_trusted: true,
            isolation_proved: false,
            declared_maker: None,
        });
    }
    let verified = world
        .overflow
        .as_ref()
        .is_some_and(|o| o.available_micro_usd.is_some());
    world.pools.push(PoolFacts {
        id: PoolId(meter::POOL.into()),
        harnesses: vec![h],
        auto: true,
        billing: Billing::Metered,
        signed_in: if verified {
            SignedIn::Yes
        } else {
            SignedIn::Unknown
        },
        folder_trusted: true,
        windows: vec![],
        fingerprint: None,
        overage: billing::Overage::Unknown,
    });
}

pub(in crate::sessions) fn model(start: &StartSession) -> Result<(), String> {
    if !start
        .model
        .as_deref()
        .is_some_and(provider::valid_seat_model)
    {
        return Err("invalid OpenRouter model slug".into());
    }
    if start.kind != AgentKind::Acp {
        super::super::check_model(start.kind, None, start.effort.as_deref())?;
    }
    Ok(())
}

pub(super) fn reserve(s: &Sessions, pool: &PoolFacts) -> Result<Option<SpendLease>, String> {
    if pool.id.as_str() != meter::POOL {
        return Ok(None);
    }
    let config = facts::overflow(&s.settings.features).ok_or("overflow_off")?;
    s.worker_slots
        .overflow
        .reserve(&s.home, config, pool)
        .map(Some)
}

pub(in crate::sessions) struct Seat {
    lease: SpendLease,
    ran: Cell<bool>,
    skin: Option<provider::ClaudeSkinSeat>,
    pub(in crate::sessions) codex: Option<PathBuf>,
    pub(in crate::sessions) hermes: Option<provider::HermesOpenrouterSeat>,
}

pub(super) fn attach(
    launch: &mut Launch,
    r: &Reservation,
    lease: SpendLease,
) -> Result<(), String> {
    let p = &r.plan;
    let mut permit = AccountPermit::metered(&p.task, &r.receipt, &p.pool, &lease)?;
    if !permit.consume(&p.task, &r.receipt, &p.stamp.pool)
        || p.expires <= Instant::now()
        || launch.start.resume.is_some()
        || launch.config.is_some()
        || !launch.env.is_empty()
    {
        return Err("operation not granted".into());
    }
    model(&launch.start)?;
    launch.start.account = None;
    launch.runtime.paid = Some(Seat {
        lease,
        ran: Cell::new(false),
        skin: None,
        codex: None,
        hermes: None,
    });
    Ok(())
}

pub(super) fn validate(s: &Sessions, launch: &Launch, p: &Pending) -> Result<(), String> {
    let seat = launch
        .runtime
        .paid
        .as_ref()
        .ok_or("operation not granted")?;
    let config = facts::overflow(&s.settings.features).ok_or("overflow_off")?;
    if launch.machine.is_some() {
        return Err("metered_local_only".into());
    }
    let granted = provider::seat_may_read_key(&s.home, &launch.id);
    let prepared = match launch.start.kind {
        AgentKind::Claude => granted && seat.skin.is_some(),
        AgentKind::Codex => !granted && seat.codex.is_some(),
        AgentKind::Acp => !granted && seat.hermes.is_some(),
        AgentKind::Shell => false,
    };
    let agent = launch.start.args.first().map(String::as_str);
    if seat.lease.id != launch.id
        || config != seat.lease.config
        || config.harness() != p.stamp.harness
        || crate::team::agent_key(launch.start.kind, agent) != p.stamp.harness.as_str()
        || launch.start.model != p.stamp.model
        || launch.config.is_some()
        || launch.start.account.is_some()
        || p.expires <= Instant::now()
        || !prepared
    {
        return Err("operation not granted".into());
    }
    model(&launch.start)?;
    seat.lease.check(&p.pool)
}

pub(in crate::sessions) fn prepare(launch: &mut Launch) -> Result<(), String> {
    let Some(seat) = &mut launch.runtime.paid else {
        launch.id = crate::store::new_id()?;
        return Ok(());
    };
    launch.id = seat.lease.id.clone();
    let root = provider::seat_root(&launch.home, &launch.id)?;
    let model = launch
        .start
        .model
        .as_deref()
        .ok_or("invalid OpenRouter model slug")?;
    match launch.start.kind {
        AgentKind::Claude => {
            let exe = std::env::current_exe()
                .map_err(|_| "invalid Nunchiro executable path for OpenRouter key helper")?;
            let mut skin = provider::prepare_claude_skin_seat(
                &root,
                &exe,
                &Default::default(),
                seat.lease.config.light.as_deref(),
            )?;
            for key in [
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
            ] {
                skin.settings["env"][key] = json!(model);
            }
            #[cfg(not(test))]
            let owner = crate::accounts::config_home(AgentKind::Claude, None)
                .ok_or("no config folder for the agent's own account")?;
            #[cfg(test)]
            let owner = launch.home.join("owner-claude");
            copy_policy(&owner, &skin.config_dir)?;
            seat.skin = Some(skin);
            provider::grant_seat_key_access(&launch.home, &launch.id);
        }
        AgentKind::Codex => {
            seat.codex = Some(provider::prepare_codex_openrouter_seat(&root)?.codex_home);
            launch.no_mcp = true;
        }
        AgentKind::Acp => {
            let mut hermes = provider::prepare_hermes_openrouter_seat(&launch.home, Some(model))?;
            hermes.profile_dir = root;
            let config = json!({"model":{"provider":hermes.provider,"default":model}});
            crate::store::atomic_write(
                &hermes.profile_dir.join("config.yaml"),
                config.to_string().as_bytes(),
            )?;
            seat.hermes = Some(hermes);
        }
        _ => return Err("operation not granted".into()),
    }
    Ok(())
}

fn copy_policy(owner: &Path, seat: &Path) -> Result<(), String> {
    let path = owner.join("settings.json");
    if path
        .symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(());
    }
    let mut policy: serde_json::Map<String, Value> = crate::store::read_dotfile(&path, false)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or("cannot read or parse Claude user settings")?;
    policy.retain(|key, _| {
        matches!(
            key.as_str(),
            "permissions" | "hooks" | "disableBypassPermissionsMode"
        )
    });
    crate::store::atomic_write(
        &seat.join("settings.json"),
        Value::Object(policy).to_string().as_bytes(),
    )
}

impl Seat {
    pub(in crate::sessions) fn apply(
        &self,
        cmd: &mut portable_pty::CommandBuilder,
        settings: &mut serde_json::Map<String, Value>,
        home: &Path,
    ) -> Result<(), String> {
        cmd.env_remove(provider::CODEX_OPENROUTER_ENV_KEY);
        if let Some(skin) = &self.skin {
            for key in &skin.strip_env {
                cmd.env_remove(key)
            }
            for (k, v) in &skin.env {
                cmd.env(k, v)
            }
            settings.insert("apiKeyHelper".into(), skin.settings["apiKeyHelper"].clone());
            let env = settings
                .entry("env")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or("operation not granted")?;
            for key in &skin.strip_env {
                env.remove(key);
            }
            for (k, v) in skin.settings["env"]
                .as_object()
                .ok_or("operation not granted")?
            {
                env.insert(k.clone(), v.clone());
                cmd.env(k, v.as_str().ok_or("operation not granted")?);
            }
        } else if self.codex.is_some() {
            cmd.env(
                provider::CODEX_OPENROUTER_ENV_KEY,
                provider::read_key_for_helper(home)?,
            );
        } else {
            return Err("operation not granted".into());
        }
        Ok(())
    }

    pub(in crate::sessions) fn spawned(&self) {
        self.lease.spawned();
        self.ran.set(true);
    }

    pub(in crate::sessions) fn rollback(&self, home: &Path, id: &str) {
        if !self.ran.get() {
            self.lease.cancel();
            provider::revoke_seat_key_access(home, id)
        }
    }
}

impl crate::acp::Spawned for Seat {
    fn spawned(&self) {
        self.spawned()
    }
}

pub(in crate::sessions) fn cleanup(home: &Path, id: &str) {
    if !crate::store::valid_id(id) {
        return;
    }
    let root = home.join("openrouter-seats");
    if provider::seat_may_read_key(home, id) || (!root.is_symlink() && root.join(id).is_dir()) {
        meter::finish(home, id);
    }
    if !root.is_symlink() && root.join(id).is_dir() {
        crate::sandbox::daily::remove_seat_codex_home(home, id);
        let _ = std::fs::remove_dir_all(root.join(id));
    }
}

pub(in crate::sessions) fn finish_ended(s: &Sessions) {
    for entry in s.entries.values().filter(|e| {
        e.meta
            .route
            .as_ref()
            .is_some_and(|r| r.pool.as_str() == meter::POOL)
            && (e.agent_ended || e.meta.state != crate::api::SessionState::Running)
    }) {
        if provider::seat_may_read_key(&s.home, &entry.meta.id)
            || s.home
                .join("openrouter-seats")
                .join(&entry.meta.id)
                .is_dir()
        {
            cleanup(&s.home, &entry.meta.id)
        }
    }
}
