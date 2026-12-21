//! Preview extra seats using only ranked candidates that passed the router for their role.
//! A plan carries no authority, reservations or permission to launch.
use super::{Cand, CandKey, PoolFacts, Style, pace::PaceForecast};
use crate::team::Level;
use nunchiro_vocab::{Billing, Maker, PoolId};

pub struct BoostTask<'a> {
    pub tags: &'a [String],
    pub kind: Option<&'a str>,
    pub level: Level,
    pub stall_rounds: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BoostSeat {
    pub key: CandKey,
    pub maker: Maker,
    pub effort: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BoostPlan {
    None {
        reason: &'static str,
    },
    ExtraCrossReview {
        reviewer: BoostSeat,
    },
    /// Independent worktrees for the builders. The judge sees anonymous candidates.
    JudgeCollapsedMoA {
        candidates: [BoostSeat; 2],
        judge: BoostSeat,
    },
    ParallelDivergentDrafts {
        drafts: [BoostSeat; 2],
        blind_owner_pick: bool,
    },
}

pub fn plan_boost(
    style: Style,
    task: BoostTask,
    builders: &[Cand],
    reviewers: &[Cand],
    pools: &[PoolFacts],
    forecasts: &[(PoolId, PaceForecast)],
) -> BoostPlan {
    if style != Style::QualityBoost {
        return BoostPlan::None {
            reason: "preset off",
        };
    }
    let Some(primary) = builders.first() else {
        return BoostPlan::None {
            reason: "no primary seat available",
        };
    };
    let eligible = |c: &&Cand| can_fund(c, pools, forecasts);
    let candidates: Vec<_> = builders.iter().filter(eligible).collect();
    if task.domain() == BoostDomain::Subjective {
        return match pair(&candidates) {
            Some(drafts) => BoostPlan::ParallelDivergentDrafts {
                drafts,
                blind_owner_pick: true,
            },
            None => BoostPlan::None {
                reason: "needs spare plan quota from two makers",
            },
        };
    }
    let mut review = reviewers
        .iter()
        .filter(eligible)
        .filter(|r| r.level >= primary.level && independent(r, primary));
    let escalate = task.escalate();
    if escalate {
        for judge in review.clone() {
            let choices: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|c| independent(judge, c) && judge.level >= c.level)
                .collect();
            if let Some(candidates) = pair(&choices) {
                return BoostPlan::JudgeCollapsedMoA {
                    candidates,
                    judge: seat(judge),
                };
            }
        }
    }
    if !escalate && task.level < Level::Standard {
        return BoostPlan::None {
            reason: "light task",
        };
    }
    if let Some(reviewer) = review.next() {
        return BoostPlan::ExtraCrossReview {
            reviewer: seat(reviewer),
        };
    }
    BoostPlan::None {
        reason: "needs an eligible reviewer from another maker with spare plan quota",
    }
}

fn independent(a: &Cand, b: &Cand) -> bool {
    a.maker.differs_from(&b.maker) && (a.key.bot.is_none() || a.key.bot != b.key.bot)
}

fn seat(c: &Cand) -> BoostSeat {
    BoostSeat {
        key: c.key.clone(),
        maker: c.maker.clone(),
        effort: c.effort.clone(),
    }
}

fn pair(candidates: &[&Cand]) -> Option<[BoostSeat; 2]> {
    let first = candidates.first()?;
    let second = candidates
        .iter()
        .find(|c| c.maker.differs_from(&first.maker))?;
    Some([seat(first), seat(second)])
}

fn can_fund(c: &Cand, pools: &[PoolFacts], forecasts: &[(PoolId, PaceForecast)]) -> bool {
    let id = &c.key.pool;
    c.billing == Billing::Plan
        && !c.maker.is_unknown()
        && id.as_str().split(':').next() != Some(super::makers::OPENROUTER)
        && pools
            .iter()
            .any(|p| p.id == *id && p.billing == Billing::Plan)
        && forecasts.iter().any(|(pool, f)| {
            pool == id
                && f.verified_plan
                && f.rem_5h.is_some_and(|r| r >= 35.0)
                && f.rem_7d >= 25.0
                && !f.reserve_only
                && !f.low_5h
                && (f.expiring_push || f.surplus >= 20.0)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoostDomain {
    Verifiable,
    Subjective,
}

impl BoostTask<'_> {
    fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags
            .iter()
            .map(String::as_str)
            .chain(self.kind)
            .map(str::trim)
    }

    fn escalate(&self) -> bool {
        self.level == Level::Deep
            || self.stall_rounds >= 2
            || self.tags().any(|tag| tag.eq_ignore_ascii_case("security"))
    }

    pub fn domain(&self) -> BoostDomain {
        if self.stall_rounds >= 2 {
            return BoostDomain::Verifiable;
        }
        let mut domain = BoostDomain::Verifiable;
        for tag in self.tags() {
            match tag.to_ascii_lowercase().as_str() {
                "security" => return BoostDomain::Verifiable,
                "writing" | "creative-writing" | "creative" | "visual-video" | "visual-design"
                | "video-design" | "ui-exploration" => domain = BoostDomain::Subjective,
                _ => {}
            }
        }
        domain
    }
}

impl BoostPlan {
    pub fn summary(&self) -> String {
        match self {
            Self::None { reason } => format!("Quality Boost: standing by ({reason})"),
            Self::ExtraCrossReview { .. } => "Quality Boost: +1 cross-review".into(),
            Self::JudgeCollapsedMoA { .. } => {
                "Quality Boost: 2 candidates and a blind judge from a third maker".into()
            }
            Self::ParallelDivergentDrafts { .. } => {
                "Quality Boost: 2 divergent drafts for you to pick blindly".into()
            }
        }
    }
}
