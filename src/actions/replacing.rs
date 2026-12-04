//! What the two approver-replacing actions share (the PHP `ReplacesApprovers` concern).

use laravel::db::Builder;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::shared;
use crate::data::NamedApprover;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::{ApprovalApproversReplaced, ApprovalCancelled, StatusSubject};
use crate::models::{Approval, ApprovalRequest, ApprovalRequestStage};
use crate::support::approvers;
use crate::support::exclusions;

/// The subject's latest open round.
pub(crate) async fn open_round_of(subject: &ModelRef) -> Result<ApprovalRequest, ApprovalsError> {
    if let Some(round) = shared::latest_open_request(subject).await? {
        return Ok(round);
    }
    Err(match shared::latest_request(subject).await? {
        Some(latest) => ApprovalsError::ClosedRequest {
            request: latest.id,
            status: latest.status,
        },
        None => ApprovalsError::NoRound(subject.clone()),
    })
}

/// The round, locked, refusing one that closed or ran past its expiry.
pub(crate) async fn lock_pending_round(
    round: &ApprovalRequest,
    subject: &ModelRef,
) -> Result<ApprovalRequest, ApprovalsError> {
    let locked = ApprovalRequest::query()
        .filter(ApprovalRequest::id.eq(round.id))
        .filter(ApprovalRequest::kept())
        .lock_for_update()
        .first()
        .await?
        .ok_or_else(|| ApprovalsError::NoRound(subject.clone()))?;
    if locked.status != ApprovalStatus::Pending {
        return Err(ApprovalsError::ClosedRequest {
            request: locked.id,
            status: locked.status,
        });
    }
    if locked.is_overdue() {
        return Err(ApprovalsError::OverdueRequest { request: locked.id });
    }
    Ok(locked)
}

/// Refuses an added approver who is excluded on the round.
pub(crate) async fn ensure_none_excluded(
    named: &[NamedApprover],
    subject: &ModelRef,
    round: &ApprovalRequest,
) -> Result<(), ApprovalsError> {
    approvers::ensure_none_excluded(named, &exclusions::excluded_for(subject, Some(round)).await?)
}

/// The approvers whose decisions stand (live, in force, approved or rejected): the named ones
/// in their order, then anyone else who decided, with their decision's weight.
pub(crate) async fn decided_approvers(
    decisions: Builder<Approval>,
    named: &[NamedApprover],
) -> Result<Vec<NamedApprover>, ApprovalsError> {
    let decided = decisions
        .filter(Approval::live_decisions())
        .filter(Approval::in_force())
        .filter(Approval::status.is_in([ApprovalStatus::Approved, ApprovalStatus::Rejected]))
        .order_by(Approval::id.asc())
        .get()
        .await?;
    let mut kept: Vec<NamedApprover> = named
        .iter()
        .filter(|approver| decided.iter().any(|decision| approver.is_actor_of(decision)))
        .cloned()
        .collect();
    for decision in &decided {
        if !kept.iter().any(|approver| approver.is_actor_of(decision)) {
            kept.push(NamedApprover::new(
                decision.actor_type.clone(),
                decision.actor_id,
                decision.weight,
            ));
        }
    }
    Ok(kept)
}

/// Withdraws the live asks of approvers no longer named.
pub(crate) async fn retire_asks_outside(
    decisions: Builder<Approval>,
    named: &[NamedApprover],
) -> Result<Vec<Approval>, ApprovalsError> {
    let asks = decisions
        .filter(Approval::live_decisions())
        .filter(Approval::status.eq(ApprovalStatus::Pending))
        .order_by(Approval::id.asc())
        .get()
        .await?;
    let mut retired = Vec::new();
    for mut ask in asks {
        if !named.iter().any(|approver| approver.is_actor_of(&ask)) {
            ask.cancel(None).await?;
            retired.push(ask);
        }
    }
    Ok(retired)
}

/// Announces a replacement: each retired ask, then `ApprovalApproversReplaced`.
pub(crate) async fn announce(
    retired: Vec<Approval>,
    round: &ApprovalRequest,
    stage: Option<ApprovalRequestStage>,
    before: &[NamedApprover],
    after: &[NamedApprover],
) -> Result<(), ApprovalsError> {
    for ask in retired {
        ApprovalCancelled { approval: ask.clone() }.dispatch().await?;
        shared::status_changed(
            StatusSubject::Approval(ask),
            ApprovalStatus::Pending,
            ApprovalStatus::Cancelled,
            None,
        )
        .await?;
    }
    ApprovalApproversReplaced {
        request: round.clone(),
        stage,
        added: missing_from(after, before),
        removed: missing_from(before, after),
    }
    .dispatch()
    .await?;
    Ok(())
}

fn missing_from(list: &[NamedApprover], other: &[NamedApprover]) -> Vec<NamedApprover> {
    list.iter()
        .filter(|approver| !other.iter().any(|candidate| candidate.is(approver)))
        .cloned()
        .collect()
}

/// The headcount after a replacement: "every named approver" stays every named approver, an
/// explicit count stays.
pub(crate) fn required_after(
    next: &[NamedApprover],
    current: i64,
    before: &[NamedApprover],
) -> Result<i64, ApprovalsError> {
    let every = usize::try_from(current).is_ok_and(|current| current == before.len());
    approvers::required(next, if every { None } else { Some(current) })
}
