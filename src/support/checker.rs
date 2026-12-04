//! Read-only questions about decisions and rounds (the PHP `ApprovalChecker`).

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::shared::{latest_open_request, latest_request};
use crate::data::ApprovalProgress;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::models::{Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};
use crate::support::delegations::{self, DelegationContext, Side};
use crate::support::registry::host_models;
use crate::support::{fingerprint, time};

async fn decided_by_with(
    approvable: &ModelRef,
    actor: &ModelRef,
    status: ApprovalStatus,
) -> Result<bool, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::on(approvable))
        .filter(Approval::by_actor(actor))
        .filter(Approval::status.eq(status))
        .filter(Approval::in_force())
        .filter(Approval::kept())
        .exists()
        .await?)
}

pub(crate) async fn is_approved_by(approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError> {
    decided_by_with(approvable, actor, ApprovalStatus::Approved).await
}

pub(crate) async fn is_rejected_by(approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError> {
    decided_by_with(approvable, actor, ApprovalStatus::Rejected).await
}

pub(crate) async fn has_pending(approvable: &ModelRef) -> Result<bool, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::on(approvable))
        .filter(Approval::status.eq(ApprovalStatus::Pending))
        .filter(Approval::in_force())
        .filter(Approval::kept())
        .exists()
        .await?)
}

pub(crate) async fn status(subject: &ModelRef) -> Result<ApprovalStatus, ApprovalsError> {
    Ok(latest_request(subject)
        .await?
        .map_or(ApprovalStatus::Pending, |request| request.reported_status()))
}

pub(crate) async fn subject_changed(subject: &ModelRef) -> Result<bool, ApprovalsError> {
    let Some(round) = latest_open_request(subject).await? else {
        return Ok(false);
    };
    let current = fingerprint::current(&*host_models().await, subject).await?;
    Ok(fingerprint::changed(&round, current.as_deref()))
}

pub(crate) async fn progress(subject: &ModelRef) -> Result<Option<ApprovalProgress>, ApprovalsError> {
    match latest_request(subject).await? {
        Some(request) => Ok(Some(request.progress().await?)),
        None => Ok(None),
    }
}

pub(crate) async fn current_stage(subject: &ModelRef) -> Result<Option<ApprovalRequestStage>, ApprovalsError> {
    match latest_request(subject).await? {
        Some(request) => request.current_stage().await,
        None => Ok(None),
    }
}

pub(crate) async fn approvals_of(approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::on(approvable))
        .filter(Approval::kept())
        .order_by(Approval::id.asc())
        .get()
        .await?)
}

pub(crate) async fn approvals_by(actor: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::by_actor(actor))
        .filter(Approval::kept())
        .order_by(Approval::id.asc())
        .get()
        .await?)
}

pub(crate) async fn approval_for(actor: &ModelRef, approvable: &ModelRef) -> Result<Option<Approval>, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::by_actor(actor))
        .filter(Approval::on(approvable))
        .filter(Approval::kept())
        .order_by(Approval::id.desc())
        .first()
        .await?)
}

pub(crate) async fn approval_count(approvable: &ModelRef) -> Result<u64, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::on(approvable))
        .filter(Approval::status.eq(ApprovalStatus::Approved))
        .filter(Approval::in_force())
        .filter(Approval::kept())
        .count()
        .await?)
}

pub(crate) async fn pending_approvals(approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::on(approvable))
        .filter(Approval::status.eq(ApprovalStatus::Pending))
        .filter(Approval::in_force())
        .filter(Approval::kept())
        .order_by(Approval::id.asc())
        .get()
        .await?)
}

pub(crate) async fn requests_of(subject: &ModelRef) -> Result<Vec<ApprovalRequest>, ApprovalsError> {
    Ok(ApprovalRequest::query()
        .filter(ApprovalRequest::of(subject))
        .filter(ApprovalRequest::kept())
        .order_by(ApprovalRequest::id.asc())
        .get()
        .await?)
}

pub(crate) async fn delegations_of(delegator: &ModelRef) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
    Ok(ApprovalDelegation::query()
        .filter(ApprovalDelegation::from_delegator(delegator))
        .filter(ApprovalDelegation::kept())
        .order_by(ApprovalDelegation::id.asc())
        .get()
        .await?)
}

pub(crate) async fn active_delegations(
    delegator: &ModelRef,
    at: Option<Timestamp>,
    scope: Option<&ModelRef>,
) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
    delegations::active(Side::Delegator, delegator, at, &DelegationContext::of(scope)).await
}

pub(crate) async fn delegation_for(
    delegate: &ModelRef,
    at: Option<Timestamp>,
    scope: Option<&ModelRef>,
) -> Result<Option<ApprovalDelegation>, ApprovalsError> {
    Ok(
        delegations::active(Side::Delegate, delegate, at, &DelegationContext::of(scope))
            .await?
            .into_iter()
            .next(),
    )
}

pub(crate) async fn pending_confirmations_for(person: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError> {
    Ok(ApprovalConfirmation::query()
        .filter(ApprovalConfirmation::pending_for(person, time::now()))
        .order_by(ApprovalConfirmation::id.asc())
        .get()
        .await?)
}

pub(crate) async fn confirmations_for(subject: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError> {
    Ok(ApprovalConfirmation::query()
        .filter(ApprovalConfirmation::for_subject(subject))
        .order_by(ApprovalConfirmation::id.asc())
        .get()
        .await?)
}
