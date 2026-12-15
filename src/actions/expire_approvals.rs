use crate::actions::shared;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::{ApprovalExpired, StatusSubject};
use crate::models::{Approval, ApprovalRequest};
use crate::support::registry::host_models;
use crate::support::time;

/// Lapses the decisions (pending or approved) past their expiry and the open rounds past
/// theirs, optionally only on one subject type. Returns how many it lapsed.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpireApprovals;

impl ExpireApprovals {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn execute(&self, input: data::Sweep) -> Result<u64, ApprovalsError> {
        let now = input.at.unwrap_or_else(time::now);
        Ok(expire_decisions(&input, now).await? + expire_requests(&input, now).await?)
    }
}

async fn expire_decisions(input: &data::Sweep, now: laravel::time::Timestamp) -> Result<u64, ApprovalsError> {
    let query = Approval::query()
        .filter(Approval::status.is_in([ApprovalStatus::Pending, ApprovalStatus::Approved]))
        .filter(Approval::expiring_before(now))
        .filter(Approval::kept());
    let query = match &input.subject_type {
        Some(kind) => query.filter(Approval::approvable_type.eq(kind.as_str())),
        None => query,
    };
    let models = host_models().await;
    let mut count = 0;
    for mut approval in query.order_by(Approval::id.asc()).get().await? {
        let from = approval.status;
        // The row may have changed since the sweep read it (its actor decided again, which
        // lapses it first): only a decision still as read is lapsed and announced.
        if !approval.claim_expired(from).await? {
            continue;
        }
        ApprovalExpired {
            approval: approval.clone(),
        }
        .dispatch()
        .await?;
        // The PHP twin names the actor when it can still load it.
        let actor = approval.actor();
        let actor = models.exists(&actor).await?.then_some(actor);
        shared::status_changed(StatusSubject::Approval(approval), from, ApprovalStatus::Expired, actor).await?;
        count += 1;
    }
    Ok(count)
}

async fn expire_requests(input: &data::Sweep, now: laravel::time::Timestamp) -> Result<u64, ApprovalsError> {
    let query = ApprovalRequest::query()
        .filter(ApprovalRequest::open())
        .filter(ApprovalRequest::kept())
        .filter(ApprovalRequest::expires_at.is_not_null())
        .filter(ApprovalRequest::expires_at.le(Some(now)));
    let query = match &input.subject_type {
        Some(kind) => query.filter(ApprovalRequest::subject_type.eq(Some(kind.clone()))),
        None => query,
    };
    let mut count = 0;
    for mut request in query.order_by(ApprovalRequest::id.asc()).get().await? {
        if request.lapse_if_overdue_at(now).await? {
            count += 1;
        }
    }
    Ok(count)
}
