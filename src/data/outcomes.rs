use serde::{Deserialize, Serialize};

use crate::data::NamedApprover;
use crate::enums::ApprovalStatus;
use crate::models::{ApprovalRequest, ApprovalRequestStage};

/// The decisions counted towards a request (or stage) so far, and what is still outstanding:
/// the input to the rule evaluation.
///
/// Counts are headcounts (one live decision per approver); weights are the summed `weight` of
/// those decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DecisionTally {
    /// Approvals in.
    pub approved_count: i64,
    /// Rejections in.
    pub rejected_count: i64,
    /// The approvals' summed weight.
    pub approved_weight: i64,
    /// The rejections' summed weight.
    pub rejected_weight: i64,
    /// The approvals the request needs (its headcount).
    pub required: i64,
    /// The threshold of the quorum and weighted rules; the headcount when `None`.
    pub quorum: Option<i64>,
    /// Approvers who haven't decided yet.
    pub outstanding_count: i64,
    /// The weight they could still add; `None` when it can't be known.
    pub outstanding_weight: Option<i64>,
}

impl DecisionTally {
    /// The approval weight the quorum and weighted rules resolve on.
    #[must_use]
    pub fn threshold(&self) -> i64 {
        self.quorum.unwrap_or(self.required)
    }
}

/// How far a request has progressed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalProgress {
    /// The request's status (`expired` once it is overdue, before the sweep lapses it).
    pub status: ApprovalStatus,
    /// Approvals in (their weight under the quorum and weighted rules).
    pub approved: i64,
    /// Rejections in (their weight under the quorum and weighted rules).
    pub rejected: i64,
    /// The approvals needed.
    pub required: i64,
    /// The quorum/weighted threshold, when one was set.
    pub threshold: Option<i64>,
    /// The open stage's position, on a staged request.
    pub current_stage: Option<i64>,
    /// How many stages it has (0 for a flat request).
    pub total_stages: i64,
    /// How many stages cleared.
    pub cleared_stages: i64,
}

impl ApprovalProgress {
    /// The fraction of the way to resolution, between 0.0 and 1.0.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // counts stay far below 2^52
    pub fn ratio(&self) -> f64 {
        if self.total_stages > 0 {
            return (self.cleared_stages as f64 / self.total_stages as f64).min(1.0);
        }
        let target = self.threshold.unwrap_or(self.required);
        if target <= 0 {
            return if self.status == ApprovalStatus::Approved {
                1.0
            } else {
                0.0
            };
        }
        (self.approved as f64 / target as f64).min(1.0)
    }

    /// [`ratio`](Self::ratio) as a whole percentage (rounded half away from zero, as PHP's `round`).
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // 0..=100
    pub fn percentage(&self) -> i64 {
        (self.ratio() * 100.0).round() as i64
    }
}

/// Whether an open round can still reach its threshold with the approvers who can still decide.
#[derive(Debug, Clone)]
pub struct ThresholdVerdict {
    /// The round.
    pub request: ApprovalRequest,
    /// Whether the decisions in, plus what the approvers who can still decide could add, can
    /// still approve it.
    pub reachable: bool,
    /// The outstanding named approvers who can no longer decide.
    pub unavailable: Vec<NamedApprover>,
    /// The first stage that can no longer clear, on a staged round.
    pub stage: Option<ApprovalRequestStage>,
    /// How the re-check closed the round (cancelled or rejected), `None` when it left it open.
    pub closed_as: Option<ApprovalStatus>,
}
