//! Reservations survive a core restart. Only a reading started after a seat ended
//! can settle it. Usage is account-wide, so overlapping intervals count once.
use super::{CreditSnapshot, has_fresh_verified_credits, now_ms, slot_for};
use crate::{
    accounts::SignedIn,
    staffing::{Overflow, OverflowFacts, PoolFacts},
    store,
};
use nunchiro_vocab::PoolId;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) const POOL: &str = "openrouter:local";
const SPENT: &str = "overflow_spent";
const UNVERIFIED: &str = "provider_unverified";

#[derive(Debug, Default)]
pub(crate) struct OverflowMeter {
    // Reservations in the planning/preparation phase are cancelled on drop.
    pending: Arc<Mutex<std::collections::BTreeSet<String>>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hold {
    day: u64,
    amount: u64,
    credits_before_micro_usd: u64,
    usage_before_micro_usd: u64,
    ended: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    day: u64,
    spent: u64,
    holds: BTreeMap<String, Hold>,
}

fn day() -> u64 {
    now_ms() / 86_400_000
}

fn access<T>(
    home: &Path,
    write: bool,
    f: impl FnOnce(&mut Ledger) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    let path = home.join("openrouter-spend.json");
    if !write
        && fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return f(&mut Ledger {
            day: day(),
            ..Default::default()
        });
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_extension("lock"))
        .map_err(|_| SPENT)?;
    lock.lock().map_err(|_| SPENT)?;
    let mut ledger: Ledger = match store::open_regular(&path) {
        Ok(file) => serde_json::from_slice(&store::read_capped(file, 1 << 20).map_err(|_| SPENT)?)
            .map_err(|_| SPENT)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ledger::default(),
        Err(_) => return Err(SPENT),
    };
    let today = day();
    if ledger.day > today
        || ledger
            .holds
            .iter()
            .any(|(id, h)| !store::valid_id(id) || h.amount == 0 || h.day > ledger.day)
    {
        return Err(SPENT);
    }
    if ledger.day != today {
        ledger.day = today;
        ledger.spent = 0;
    }
    let result = f(&mut ledger)?;
    if write {
        let bytes = serde_json::to_vec(&ledger).map_err(|_| SPENT)?;
        if bytes.len() > 1 << 20 {
            return Err(SPENT);
        }
        store::atomic_write(&path, &bytes).map_err(|_| SPENT)?;
    }
    Ok(result)
}

fn balance(home: &Path) -> Option<(u64, CreditSnapshot)> {
    if !has_fresh_verified_credits(home) {
        return None;
    }
    let slot = slot_for(home);
    let state = slot.state.lock().ok()?;
    if state.error.is_some() || state.fetched_at?.elapsed() >= super::CACHE_TTL {
        return None;
    }
    Some((state.generation, state.snapshot.clone()?))
}

fn available(s: &CreditSnapshot) -> Option<u64> {
    let credits = s.credits_remaining_micro_usd?;
    if s.key_limit_micro_usd.is_some() && s.key_limit_remaining_micro_usd.is_none() {
        return None;
    }
    Some(credits.min(s.key_limit_remaining_micro_usd.unwrap_or(u64::MAX)))
}

impl Ledger {
    fn reserved(&self) -> u64 {
        self.holds
            .values()
            .filter(|h| !h.ended || h.day == self.day)
            .fold(0u64, |sum, h| sum.saturating_add(h.amount))
    }
}

impl OverflowMeter {
    pub(crate) fn facts(&self, home: &Path, config: Overflow) -> OverflowFacts {
        let (spent, reserved) =
            access(home, false, |l| Ok((l.spent, l.reserved()))).unwrap_or((u64::MAX, 0));
        OverflowFacts {
            pool: PoolId(POOL.into()),
            harness: config.harness(),
            per_run_micro_usd: config.per_run_micro_usd,
            per_day_micro_usd: config.per_day_micro_usd,
            spent_micro_usd: spent,
            reserved_micro_usd: reserved,
            available_micro_usd: balance(home).and_then(|(_, s)| available(&s)),
            config: Some(config),
        }
    }

    pub(crate) fn reserve(
        &self,
        home: &Path,
        config: Overflow,
        pool: &PoolFacts,
    ) -> Result<SpendLease, String> {
        let id = store::new_id()?;
        let mut facts = self.facts(home, config.clone());
        let (generation, snap) = balance(home).ok_or(UNVERIFIED)?;
        facts.available_micro_usd = available(&snap);
        access(home, true, |l| {
            facts.spent_micro_usd = l.spent;
            facts.reserved_micro_usd = l.reserved();
            if let Some(code) = facts.refusal(pool) {
                return Err(code);
            }
            if !config.enabled || l.holds.contains_key(&id) {
                return Err("overflow_off");
            }
            l.holds.insert(
                id.clone(),
                Hold {
                    day: l.day,
                    amount: config.per_run_micro_usd,
                    credits_before_micro_usd: snap.credits_remaining_micro_usd.ok_or(UNVERIFIED)?,
                    usage_before_micro_usd: snap.credits_usage_micro_usd.ok_or(UNVERIFIED)?,
                    ended: false,
                },
            );
            Ok(())
        })?;
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone());
        Ok(SpendLease {
            home: home.into(),
            id,
            generation,
            config,
            pending: self.pending.clone(),
        })
    }
}

#[derive(Debug)]
pub(crate) struct SpendLease {
    home: PathBuf,
    pub(crate) id: String,
    generation: u64,
    pub(crate) config: Overflow,
    pending: Arc<Mutex<std::collections::BTreeSet<String>>>,
}

impl SpendLease {
    pub(crate) fn check(&self, pool: &PoolFacts) -> Result<(), String> {
        if pool.id.as_str() != POOL
            || !pool.auto
            || pool.signed_in != SignedIn::Yes
            || pool.billing != nunchiro_vocab::Billing::Metered
            || !self.pending.lock().map_err(|_| SPENT)?.contains(&self.id)
        {
            return Err("operation not granted".into());
        }
        let (generation, snap) = balance(&self.home).ok_or(UNVERIFIED)?;
        if generation != self.generation {
            return Err("provider_unverified".into());
        }
        access(&self.home, false, |l| {
            let h = l.holds.get(&self.id).ok_or("overflow_spent")?;
            if h.ended
                || h.day != l.day
                || h.amount != self.config.per_run_micro_usd
                || l.reserved()
                    > available(&snap)
                        .ok_or(UNVERIFIED)?
                        .min(self.config.per_day_micro_usd.saturating_sub(l.spent))
            {
                return Err(SPENT);
            }
            Ok(())
        })
        .map_err(String::from)
    }

    pub(crate) fn spawned(&self) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
    pub(crate) fn cancel(&self) {
        if self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id)
        {
            let _ = access(&self.home, true, |l| {
                l.holds.remove(&self.id);
                Ok(())
            });
        }
    }
}

impl Drop for SpendLease {
    fn drop(&mut self) {
        self.cancel()
    }
}

/// What is left of the owner's day limit now, whether paid use is on or off.
pub(super) fn left(home: &Path) -> Option<u64> {
    let config = crate::staffing::facts::overflow_limits(&crate::accounts::auto::features(home))?;
    let facts = OverflowMeter::default().facts(home, config);
    let used = facts
        .spent_micro_usd
        .saturating_add(facts.reserved_micro_usd);
    let day = facts.per_day_micro_usd.saturating_sub(used);
    Some(facts.available_micro_usd?.min(day))
}

pub(super) fn ended(home: &Path) -> Vec<String> {
    if !home.join("openrouter-spend.json").exists() {
        return vec![];
    }
    access(home, false, |l| {
        Ok(l.holds
            .iter()
            .filter(|(_, h)| h.ended)
            .map(|(id, _)| id.clone())
            .collect())
    })
    .unwrap_or_default()
}

pub(super) fn reconcile(home: &Path, ids: &[String], snap: &CreditSnapshot) {
    let Some(usage) = snap.credits_usage_micro_usd else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    let _ = access(home, true, |l| {
        let mut delta = 0;
        for id in ids {
            let Some(h) = l.holds.get(id).filter(|h| h.ended) else {
                continue;
            };
            let Some(cost) = usage.checked_sub(h.usage_before_micro_usd) else {
                continue;
            };
            if h.day == l.day {
                delta = delta.max(cost)
            }
            l.holds.remove(id);
        }
        if delta > 0 {
            l.spent = l.spent.checked_add(delta).ok_or(SPENT)?;
            for h in l.holds.values_mut().filter(|h| h.day == l.day) {
                h.usage_before_micro_usd = h.usage_before_micro_usd.max(usage);
            }
        }
        Ok(())
    });
}

pub(crate) fn finish(home: &Path, id: &str) {
    super::revoke_seat_key_access(home, id);
    let changed = access(home, true, |l| {
        let h = l.holds.get_mut(id).ok_or(SPENT)?;
        if h.ended {
            return Err(SPENT);
        }
        h.day = l.day;
        h.ended = true;
        Ok(())
    });
    if changed.is_ok() {
        refresh(home);
    }
}

pub(crate) fn finish_orphans(home: &Path, live: impl Fn(&str) -> bool) {
    if !home.join("openrouter-spend.json").exists() {
        return;
    }
    let root = home.join("openrouter-seats");
    let result = access(home, true, |l| {
        let mut refresh = false;
        let mut changed = false;
        l.holds.retain(|id, h| {
            if h.ended || live(id) {
                return true;
            }
            changed = true;
            // Only definite absence proves preparation never started.
            if !root.is_symlink()
                && root
                    .join(id)
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                return false;
            }
            h.ended = true;
            h.day = l.day;
            refresh = true;
            true
        });
        if !changed {
            return Err(SPENT);
        }
        Ok(refresh)
    });
    if matches!(result, Ok(true)) {
        refresh(home);
    }
}

fn refresh(home: &Path) {
    #[cfg(test)]
    if super::TEST_KEYCHAIN.lock().unwrap().contains_key(home) {
        return;
    }
    let home = home.to_owned();
    let _ = std::thread::Builder::new()
        .name("credit-check".into())
        .spawn(move || {
            super::refresh_credits_single_flight(&home, true);
        });
}
