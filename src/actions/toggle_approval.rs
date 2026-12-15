use crate::actions::Approve;
use crate::actions::shared;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::{ApprovalCancelled, ApprovalToggled, StatusSubject};
use crate::models::Approval;
use crate::support::registry::host_models;

/// Toggles the actor's approval: withdraws (and trashes) a live approval, or approves. Returns
/// whether it is approved now.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToggleApproval {
    approve: Approve,
}

impl ToggleApproval {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`], as [`Approve`] fails.
    pub async fn execute(&self, input: data::Approve) -> Result<bool, ApprovalsError> {
        shared::authorize(&input.actor, &input.approvable).await?;
        let models = host_models().await;
        let target = shared::decision_target(&models, &input.actor, &input.approvable, input.request, true).await?;
        shared::lapse_overdue_decision(&target).await?;
        if let Some(live) = shared::live_in(&target).await?
            && live.status == ApprovalStatus::Approved
        {
            let withdrawn = shared::write_in_slot(async || {
                shared::ensure_round_still_open(target.request.as_ref()).await?;
                // Re-read under a row lock: a decision superseded since it was read (the actor
                // rejected meanwhile) is no longer this toggle's to withdraw.
                let Some(mut live) = Approval::query()
                    .filter(Approval::id.eq(live.id))
                    .filter(Approval::status.eq(ApprovalStatus::Approved))
                    .filter(Approval::kept())
                    .lock_for_update()
                    .first()
                    .await?
                else {
                    return Ok(None);
                };
                live.cancel(input.reason.clone()).await?;
                live.trash().await?;
                Ok(Some(live))
            })
            .await?;
            // Superseded meanwhile: the toggle runs as if after that decision, so it approves.
            let Some(withdrawn) = withdrawn else {
                return Box::pin(self.execute(input)).await;
            };
            // Toggling off withdraws the approval, so it announces it as cancelling does.
            ApprovalCancelled {
                approval: withdrawn.clone(),
            }
            .dispatch()
            .await?;
            shared::status_changed(
                StatusSubject::Approval(withdrawn),
                ApprovalStatus::Approved,
                ApprovalStatus::Cancelled,
                Some(target.actor.clone()),
            )
            .await?;
            ApprovalToggled {
                actor: input.actor.clone(),
                entity: input.approvable.clone(),
                has_been_approved: false,
            }
            .dispatch()
            .await?;
            return Ok(false);
        }
        let actor = input.actor.clone();
        let entity = input.approvable.clone();
        Box::pin(self.approve.execute(input)).await?;
        ApprovalToggled {
            actor,
            entity,
            has_been_approved: true,
        }
        .dispatch()
        .await?;
        Ok(true)
    }
}
