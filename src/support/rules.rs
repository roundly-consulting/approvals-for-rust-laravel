//! Evaluates a rule against the decisions tallied so far.
//!
//! - Any: approved on the first approval; rejected once every approver decided without one.
//! - Unanimous: rejected on the first rejection; approved once the required headcount approved.
//! - Quorum and Weighted: approved once the summed approval weight reaches the threshold;
//!   rejected once it is out of reach (the approvals in plus what the undecided approvers could
//!   still add fall short). When that weight can't be known (an unnamed Weighted request), only
//!   once every approver decided.

use crate::data::DecisionTally;
use crate::enums::{ApprovalRule, ApprovalStatus};

/// The outcome `rule` reaches on `tally`, `None` while it is undecided.
#[must_use]
pub fn evaluate(rule: ApprovalRule, tally: &DecisionTally) -> Option<ApprovalStatus> {
    match rule {
        ApprovalRule::Any => {
            if tally.approved_count >= 1 {
                Some(ApprovalStatus::Approved)
            } else if tally.required > 0 && tally.outstanding_count == 0 {
                Some(ApprovalStatus::Rejected)
            } else {
                None
            }
        }
        ApprovalRule::Unanimous => {
            if tally.rejected_count >= 1 {
                Some(ApprovalStatus::Rejected)
            } else if tally.required > 0 && tally.approved_count >= tally.required {
                Some(ApprovalStatus::Approved)
            } else {
                None
            }
        }
        ApprovalRule::Quorum | ApprovalRule::Weighted => {
            let threshold = tally.threshold();
            if threshold > 0 && tally.approved_weight >= threshold {
                return Some(ApprovalStatus::Approved);
            }
            if tally.required <= 0 {
                return None;
            }
            let unreachable = tally.outstanding_weight.map_or(tally.outstanding_count == 0, |weight| {
                tally.approved_weight.saturating_add(weight) < threshold
            });
            unreachable.then_some(ApprovalStatus::Rejected)
        }
    }
}
