use laravel::model::create;

use crate::actions::shared;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::ApprovalRequested;
use crate::models::Approval;
use crate::support::registry::host_models;
use crate::support::{keys, time};

/// Asks one actor for a decision: a pending decision in the approvable's open round (or
/// standalone). An actor who already holds a live decision in the slot keeps it.
#[derive(Debug, Clone, Copy, Default)]
pub struct RequestApproval;

impl RequestApproval {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: the gate refused the actor, it isn't a named approver, the round is
    /// closed or the subject changed, or a database error.
    pub async fn execute(&self, input: data::Ask) -> Result<Approval, ApprovalsError> {
        // The asked actor must be one who may decide on the approvable.
        shared::authorize(&input.actor, &input.approvable).await?;
        let models = host_models().await;
        let target = shared::decision_target(&models, &input.actor, &input.approvable, input.request, false).await?;
        Box::pin(shared::guard_subject_version(&models, &target)).await?;
        shared::lapse_overdue_decision(&target).await?;
        let (approval, asked) = shared::write_in_slot(async || {
            shared::ensure_round_still_open(target.request.as_ref()).await?;
            shared::ensure_still_named(&target).await?;
            let fingerprint = shared::ensure_subject_unchanged(&models, &target).await?;
            if let Some(live) = shared::live_in(&target).await? {
                return Ok((live, false));
            }
            let approval = create!(Approval {
                actor_type: target.actor.kind.as_str(),
                actor_id: keys::key_of(&target.actor)?,
                approvable_type: target.approvable.kind.as_str(),
                approvable_id: keys::key_of(&target.approvable)?,
                status: ApprovalStatus::Pending,
                reason: input.reason.clone(),
                approval_request_type: target.request.as_ref().map(|_| "approval_request".to_owned()),
                approval_request_id: target.request.as_ref().map(|request| request.id),
                approval_request_stage_id: target.stage.as_ref().map(|stage| stage.id),
                expires_at: input.expires_at.map(time::second),
                weight: 1,
                subject_fingerprint: fingerprint,
            })
            .await?;
            Ok((approval, true))
        })
        .await?;
        if asked {
            ApprovalRequested {
                approval: approval.clone(),
            }
            .dispatch()
            .await?;
        }
        Ok(approval)
    }
}
