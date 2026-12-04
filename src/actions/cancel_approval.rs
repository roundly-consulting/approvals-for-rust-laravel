use crate::actions::shared;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::{ApprovalCancelled, StatusSubject};
use crate::models::Approval;

/// Withdraws the actor's live decision (or one it made as a delegate) on the approvable, in its
/// open round. `None` when there is nothing to withdraw.
#[derive(Debug, Clone, Copy, Default)]
pub struct CancelApproval;

impl CancelApproval {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: the gate refused the actor, the round is closed, or a database error.
    pub async fn execute(&self, input: data::Cancel) -> Result<Option<Approval>, ApprovalsError> {
        // Withdrawing a decision changes the outcome as much as making one.
        shared::authorize(&input.actor, &input.approvable).await?;
        let request = shared::request_for(&input.approvable, input.request).await?;
        let withdrawn = shared::write_in_slot(async || {
            shared::ensure_round_still_open(request.as_ref()).await?;
            let Some(mut approval) = shared::withdrawable_by(&input.actor, &input.approvable, request.as_ref()).await?
            else {
                return Ok(None);
            };
            let from = approval.status;
            approval.cancel(input.reason.clone()).await?;
            Ok(Some((approval, from)))
        })
        .await?;
        let Some((approval, from)) = withdrawn else {
            return Ok(None);
        };
        ApprovalCancelled {
            approval: approval.clone(),
        }
        .dispatch()
        .await?;
        shared::status_changed(
            StatusSubject::Approval(approval.clone()),
            from,
            ApprovalStatus::Cancelled,
            Some(input.actor.clone()),
        )
        .await?;
        Ok(Some(approval))
    }
}
