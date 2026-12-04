//! Naming a round's approvers (the PHP `ApproverList`): dedup, weights, headcount and
//! reachability checks, and the stored payloads.

use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::NamedApprover;
use crate::enums::ApprovalRule;
use crate::error::ApprovalsError;
use crate::support::keys::{self, key_of};
use crate::support::registry::HostModels;

/// Names `approvers` once each (by type and key), with the weight each carries on `subject`.
pub(crate) async fn name(
    models: &HostModels,
    approvers: &[ModelRef],
    subject: &ModelRef,
) -> Result<Vec<NamedApprover>, ApprovalsError> {
    let mut named: Vec<NamedApprover> = Vec::new();
    for approver in approvers {
        let id = key_of(approver)?;
        if NamedApprover::list_includes(&named, approver) {
            continue;
        }
        named.push(NamedApprover::new(
            approver.kind.clone(),
            id,
            models.weight(approver, Some(subject)).await?,
        ));
    }
    Ok(named)
}

/// `approvers` once each, in order.
#[must_use]
pub(crate) fn unique(approvers: &[ModelRef]) -> Vec<ModelRef> {
    let mut unique: Vec<ModelRef> = Vec::new();
    for approver in approvers {
        if !unique
            .iter()
            .any(|seen| seen.kind == approver.kind && keys::same(&seen.id, &approver.id))
        {
            unique.push(approver.clone());
        }
    }
    unique
}

/// The excluded actors once each.
pub(crate) fn excluded(actors: &[ModelRef]) -> Result<Vec<NamedApprover>, ApprovalsError> {
    let mut excluded: Vec<NamedApprover> = Vec::new();
    for actor in actors {
        let id = key_of(actor)?;
        if !NamedApprover::list_includes(&excluded, actor) {
            excluded.push(NamedApprover::new(actor.kind.clone(), id, 1));
        }
    }
    Ok(excluded)
}

/// Refuses a named approver who is excluded.
pub(crate) fn ensure_none_excluded(named: &[NamedApprover], excluded: &[NamedApprover]) -> Result<(), ApprovalsError> {
    for approver in named {
        if excluded.iter().any(|actor| approver.is(actor)) {
            return Err(ApprovalsError::ExcludedApprover(approver.clone()));
        }
    }
    Ok(())
}

/// The headcount: `explicit`, or one per named approver. More than were named is refused.
pub(crate) fn required(named: &[NamedApprover], explicit: Option<i64>) -> Result<i64, ApprovalsError> {
    let count = i64::try_from(named.len()).unwrap_or(i64::MAX);
    let required = explicit.unwrap_or(count);
    if !named.is_empty() && required > count {
        return Err(ApprovalsError::MoreRequiredThanNamed {
            required,
            named: named.len(),
        });
    }
    Ok(required)
}

/// Refuses a round that could never resolve: one needing no approvals, a quorum below 1, or a
/// weighted threshold its approvers can't carry.
pub(crate) fn ensure_reachable(
    rule: ApprovalRule,
    quorum: Option<i64>,
    required: i64,
    named: &[NamedApprover],
) -> Result<(), ApprovalsError> {
    if rule.is_weighted()
        && let Some(quorum) = quorum
        && quorum < 1
    {
        return Err(ApprovalsError::ThresholdBelowOne(quorum));
    }
    let needed = match rule {
        ApprovalRule::Any => 1,
        ApprovalRule::Unanimous => required,
        ApprovalRule::Quorum | ApprovalRule::Weighted => quorum.unwrap_or(required),
    };
    if needed < 1 {
        return Err(ApprovalsError::NeedsNoApprovals(rule));
    }
    if !rule.is_weighted() {
        return Ok(());
    }
    let threshold = quorum.unwrap_or(required);
    let reachable = if !named.is_empty() {
        Some(
            named
                .iter()
                .map(|approver| approver.weight)
                .fold(0_i64, i64::saturating_add),
        )
    } else if rule == ApprovalRule::Quorum && required > 0 {
        Some(required)
    } else {
        None
    };
    if let Some(reachable) = reachable
        && threshold > reachable
    {
        return Err(ApprovalsError::UnreachableThreshold { threshold, reachable });
    }
    Ok(())
}
