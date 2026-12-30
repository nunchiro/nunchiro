//! The Usage page's numbers for one range, summed record by record from the agents' transcripts and the ACP ledger.
use super::{
    Acc, Agent, Bucket, DAY, Detail, Event, GRID_DAYS, Group, MAX_ENTRIES, MAX_GROUPS, MAX_TRACKED,
    ProviderDays, Sum,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

pub(super) struct Detailer<'a> {
    days: u32,
    today: i64,
    first_day: i64,
    /// Local hour index of `series[0]` when `days == 1`; local day of `series[0]` otherwise.
    series_start: i64,
    offset: &'a dyn Fn(i64) -> i64,
    total: Sum,
    active: BTreeSet<i64>,
    /// `active` for Claude, Codex and Antigravity.
    active_by: [BTreeSet<i64>; 3],
    daily: Vec<u64>,
    hours: Vec<u64>,
    series: Vec<Bucket>,
    pub(super) tabs: [BTreeMap<Arc<str>, Acc>; 4],
    /// Each kept string once, shared by every group that names it.
    pub(super) names: HashSet<Arc<str>>,
    /// Sessions and models held inside groups, against `MAX_ENTRIES`.
    pub(super) entries: usize,
    /// A cap was hit: nothing more is read.
    pub(super) full: bool,
}
fn init_series(now: i64, days: u32, offset: &dyn Fn(i64) -> i64) -> (i64, Vec<Bucket>) {
    let local_now = now + offset(now);
    let today = local_now.div_euclid(DAY);
    if days == 1 {
        let now_hour = local_now.div_euclid(3600);
        let first_hour = now_hour - 23;
        let buckets = (0..24)
            .map(|i| {
                let h_abs = first_hour + i;
                let local_start = h_abs * 3600;
                Bucket {
                    start: local_start - offset(local_start),
                    span_secs: 3600,
                    hour: Some(h_abs.rem_euclid(24) as u8),
                    day: local_start.div_euclid(DAY),
                    span_days: 1,
                    ..Default::default()
                }
            })
            .collect();
        return (first_hour, buckets);
    }
    if days == 90 {
        let first = today - 89;
        let buckets = (0..13)
            .map(|w| {
                // 90 days are 12 weeks and 6 days: the oldest week is the short one, so the last one ends today.
                let day = first + (w * 7 - 1).max(0);
                let span_days: u8 = if w == 0 { 6 } else { 7 };
                let local_start = day * DAY;
                Bucket {
                    start: local_start - offset(local_start),
                    span_secs: u64::from(span_days) * DAY as u64,
                    hour: None,
                    day,
                    span_days,
                    ..Default::default()
                }
            })
            .collect();
        return (first, buckets);
    }
    let count = i64::from(days);
    let first = today - (count - 1);
    let buckets = (0..count)
        .map(|i| {
            let day = first + i;
            let local_start = day * DAY;
            Bucket {
                start: local_start - offset(local_start),
                span_secs: DAY as u64,
                hour: None,
                day,
                span_days: 1,
                ..Default::default()
            }
        })
        .collect();
    (first, buckets)
}
impl<'a> Detailer<'a> {
    pub(super) fn new(now: i64, days: u32, offset: &'a dyn Fn(i64) -> i64) -> Self {
        let today = (now + offset(now)).div_euclid(DAY);
        let (series_start, series) = init_series(now, days, offset);
        Self {
            days,
            today,
            first_day: today - (GRID_DAYS - 1),
            series_start,
            offset,
            total: Sum::default(),
            active: Default::default(),
            active_by: Default::default(),
            daily: vec![0; GRID_DAYS as usize],
            hours: vec![0; 7 * 24],
            series,
            tabs: Default::default(),
            names: HashSet::new(),
            entries: 0,
            full: false,
        }
    }
    fn add_series(
        &mut self,
        provider: &str,
        local: i64,
        day: i64,
        tokens: u64,
        cost_micro: u64,
        unpriced: u64,
    ) {
        let idx = if self.days == 1 {
            local.div_euclid(3600) - self.series_start
        } else if self.days == 90 {
            let delta = day - self.series_start;
            if !(0..90).contains(&delta) {
                return;
            }
            (delta + 1) / 7
        } else {
            day - self.series_start
        };
        let Ok(idx) = usize::try_from(idx) else {
            return;
        };
        let Some(b) = self.series.get_mut(idx) else {
            return;
        };
        match provider {
            "claude" => b.claude.add(tokens, cost_micro, unpriced),
            "codex" => b.codex.add(tokens, cost_micro, unpriced),
            "antigravity" => b.antigravity.add(tokens, cost_micro, unpriced),
            _ => {}
        }
    }
    fn name(names: &mut HashSet<Arc<str>>, s: &str) -> Arc<str> {
        if let Some(n) = names.get(s) {
            return n.clone();
        }
        let n: Arc<str> = s.into();
        names.insert(n.clone());
        n
    }
    /// False once a cap is hit (the record is not kept): the reader stops.
    pub(super) fn add(&mut self, agent: Agent, account: &str, e: &Event) -> bool {
        self.add_record(crate::accounts::agent_name(agent), Some(agent), account, e)
    }
    pub(super) fn add_record(
        &mut self,
        provider: &str,
        agent: Option<Agent>,
        account: &str,
        e: &Event,
    ) -> bool {
        let session = e.session.as_ref().map(|s| format!("{provider}:{s}"));
        let model_name = e.model.as_deref().unwrap_or_default();
        let model_key = format!("{provider}\0{model_name}");
        let keys = [
            Some(provider),
            Some(model_key.as_str()),
            Some(e.cwd.as_deref().unwrap_or_default()),
            session.as_deref(),
        ];
        // A record adds at most three entries to each of its four groups.
        self.full |= self.entries + 12 > MAX_ENTRIES
            || self.tabs.iter().zip(keys).any(|(tab, key)| {
                key.is_some_and(|k| tab.len() >= MAX_TRACKED && !tab.contains_key(k))
            });
        if self.full {
            return false;
        }
        let local = e.at + (self.offset)(e.at);
        let day = local.div_euclid(DAY);
        if let Some(slot) = usize::try_from(day - self.first_day)
            .ok()
            .and_then(|i| self.daily.get_mut(i))
        {
            *slot += e.tokens;
        }
        let in_window = if self.days == 1 {
            let h = local.div_euclid(3600);
            (self.series_start..self.series_start + 24).contains(&h)
        } else {
            (self.series_start..=self.today).contains(&day)
        };
        if !in_window {
            return true;
        }
        self.total.add(e);
        let (cost_micro, unpriced) = match Sum::event_cost_micro(e) {
            Some((c, _)) => (c, 0),
            None => (0, e.tokens),
        };
        self.add_series(provider, local, day, e.tokens, cost_micro, unpriced);
        self.active.insert(day);
        let provider_i = ["claude", "codex", "antigravity"]
            .iter()
            .position(|p| *p == provider);
        if let Some(i) = provider_i {
            self.active_by[i].insert(day);
        }
        // 1970-01-01 was a Thursday: Monday is 0.
        let weekday = (day + 3).rem_euclid(7) as usize;
        self.hours[weekday * 24 + (local.rem_euclid(DAY) / 3600) as usize] += e.tokens;
        let names = &mut self.names;
        let session = session.as_deref().map(|s| Self::name(names, s));
        let model = e.model.as_deref().map(|m| Self::name(names, m));
        let cwd = e.cwd.as_deref().map(|c| Self::name(names, c));
        for (tab_i, (tab, key)) in self.tabs.iter_mut().zip(keys).enumerate() {
            let Some(key) = key else { continue };
            if !tab.contains_key(key) {
                tab.insert(Self::name(names, key), Acc::default());
            }
            let g = tab.get_mut(key).expect("inserted above");
            g.sum.add(e);
            if tab_i == 1 && g.display_key.is_none() {
                g.display_key = Some(Self::name(names, model_name));
            }
            if tab_i == 2 {
                g.by_provider
                    .add_provider(provider, e.tokens, cost_micro, unpriced);
            } else if g.provider.is_none() {
                g.provider = Some(Self::name(names, provider));
            }
            if let Some(s) = &session {
                self.entries += usize::from(g.sessions.insert(s.clone()));
            }
            if let Some(m) = &model {
                let n = g.models.entry(m.clone()).or_insert_with(|| {
                    self.entries += 1;
                    0
                });
                *n += e.tokens;
            }
            if let Some(a) = agent {
                g.agent.get_or_insert(a);
            }
            if g.account.is_none() {
                g.account = Some(Self::name(names, account));
            }
            if let Some(c) = &cwd {
                let n = g.cwds.entry(c.clone()).or_insert_with(|| {
                    self.entries += 1;
                    0
                });
                *n += e.tokens;
            }
        }
        true
    }
    pub(super) fn finish(self, partial: bool) -> Detail {
        let [claude, codex, antigravity] = self.active_by.map(|days| days.len() as u32);
        let [agents, models, folders, sessions] = self.tabs.map(|tab| {
            let mut rows: Vec<(Arc<str>, Acc)> = tab.into_iter().collect();
            rows.sort_by(|a, b| {
                b.1.sum
                    .tokens
                    .cmp(&a.1.sum.tokens)
                    .then_with(|| a.0.cmp(&b.0))
            });
            rows.truncate(MAX_GROUPS);
            rows.into_iter()
                .map(|(key, a)| Group {
                    key: a.display_key.unwrap_or(key).to_string(),
                    sessions: a.sessions.len() as u64,
                    top_model: a
                        .models
                        .into_iter()
                        .max_by_key(|(_, n)| *n)
                        .map(|(m, _)| m.to_string()),
                    agent: a.agent,
                    provider: a.provider.map(|s| s.to_string()),
                    account: a.account.map(|s| s.to_string()),
                    cwd: a
                        .cwds
                        .into_iter()
                        .max_by_key(|(_, n)| *n)
                        .map(|(c, _)| c.to_string()),
                    by_provider: (!a.by_provider.is_empty()).then_some(a.by_provider),
                    sum: a.sum,
                })
                .collect()
        });
        Detail {
            days: self.days,
            total: self.total,
            active_days: self.active.len() as u32,
            active_days_by_provider: Some(ProviderDays {
                claude,
                codex,
                antigravity,
            }),
            first_day: self.first_day,
            daily: self.daily,
            hours: self.hours,
            series: self.series,
            agents,
            models,
            folders,
            sessions,
            partial: partial || self.full,
        }
    }
}

#[cfg(test)]
#[path = "detail_tests.rs"]
mod tests;
