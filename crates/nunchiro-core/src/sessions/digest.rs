//! Lead structure m5 F3: what the Digest reads under the registry lock, and the user's switches for it
//! (`crate::digest`).
use super::*;

impl Sessions {
    /// The Digest's inputs: the owner items, the user's modes, the schedules' runs and the Home lead's words to the
    /// user (its morning brief).
    pub(crate) fn digest_inputs(&self) -> crate::digest::Inputs {
        let modes = crate::digest::modes(self.settings.features.get(crate::digest::GROUPS_KEY));
        let shows = self
            .feature::<String>(crate::digest::SHOWS_KEY)
            .filter(|s| crate::digest::SHOWS.contains(&s.as_str()))
            .unwrap_or_else(|| "first".into());
        let runs = self
            .schedules
            .list()
            .unwrap_or_default()
            .into_iter()
            .flat_map(|e| {
                let (place, label) = (e.run.project.clone(), e.run.label.clone());
                e.last
                    .into_iter()
                    .chain(e.earlier)
                    .map(move |l| (place.clone(), label.clone(), l))
            })
            .collect();
        crate::digest::Inputs {
            owner: self.queue.owner_items(),
            modes,
            shows,
            runs,
            brief: self.home_brief(),
            retired_budget: self.queue.retired_budget(),
            faults: crate::digest::faults::snapshot(&self.home),
            machine_notices: crate::machines::meta::load(&self.home)
                .map(|m| m.notices)
                .unwrap_or_default(),
            receipts: self.queue.receipt_views(queue::now_ms()),
        }
    }
    /// The Home lead's last message to the user in the Home room (what its morning brief ends with).
    fn home_brief(&self) -> Option<crate::digest::Brief> {
        let team = crate::team::Team::open(&self.home);
        let lead = team.lead_of(None)?;
        let mut ids: Vec<String> = self
            .entries
            .values()
            .filter(|e| e.meta.teammate.as_deref() == Some(lead.id.as_str()))
            .map(|e| e.meta.id.clone())
            .collect();
        ids.push(lead.id.clone());
        let found = crate::room::Log::open(&self.home, &team.home())
            .find(|m| m.to == crate::room::PERSON && ids.contains(&m.from))
            .ok()?;
        let m = found.into_iter().max_by_key(|m| m.ts)?;
        Some(crate::digest::Brief {
            from: lead.name,
            at: m.ts,
            text: m.body,
        })
    }
    /// The user's switch (`digest-group <group> card|digest`, `digest-shows first|morning|off`). The callers refuse a
    /// session (ledger/ops.rs): only the user moves a kind between a card and the Digest.
    pub(crate) fn digest_set(&mut self, op: &str, text: &str) -> Result<(), String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let (key, value) = match (op, words.as_slice()) {
            ("digest-group", [group, mode])
                if crate::digest::GROUPS.contains(group) && ["card", "digest"].contains(mode) =>
            {
                let mut all = match self.settings.features.get(crate::digest::GROUPS_KEY) {
                    Some(serde_json::Value::Object(m)) => m.clone(),
                    _ => serde_json::Map::new(),
                };
                all.insert(group.to_string(), serde_json::Value::from(*mode));
                (crate::digest::GROUPS_KEY, serde_json::Value::Object(all))
            }
            ("digest-shows", [when]) if crate::digest::SHOWS.contains(when) => {
                (crate::digest::SHOWS_KEY, serde_json::Value::from(*when))
            }
            ("digest-group", _) => {
                return Err(format!(
                    "say a group ({}) and card or digest",
                    crate::digest::GROUPS.join(", ")
                ));
            }
            _ => return Err("the Digest shows first, morning or off".into()),
        };
        let path = self.home.join("settings.json");
        let mut file = settings::settings_file(&path)?;
        if !file
            .get("features")
            .is_some_and(serde_json::Value::is_object)
        {
            file["features"] = serde_json::json!({});
        }
        file["features"][key] = value.clone();
        crate::store::write_capped(
            &path,
            &serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?,
            crate::store::SETTINGS_READ_MAX,
        )?;
        self.settings.features.insert(key.into(), value);
        Ok(())
    }

    /// Wakes the teammate for a pending oversize-memory Tidy receipt in Digest (matching `sessions/answer.rs` Tidy).
    pub(crate) fn digest_tidy(&mut self, receipt_id: &str) -> Result<(), String> {
        let (teammate, file) = self.queue.take_tidy_notice(receipt_id)?;
        self.goal_wakes.push((
            teammate,
            format!(
                "The user asks you to tidy {file} now: it is over the 6 KB your brief quotes, so the rest does not reach you. Keep the user's rules and lasting facts, merge or drop old log lines, and bring it under 6 KB. Then say in one line what you removed."
            ).into(),
        ));
        Ok(())
    }
}
