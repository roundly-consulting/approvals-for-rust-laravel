use crate::actions::shared::{self, DecisionFields};
use crate::config::ApprovalsConfig;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::{ApprovalApproved, StatusSubject};
use crate::models::Approval;
use crate::support::registry::host_models;
use crate::support::time;

/// Records an approval: in the approvable's open round when it has one, standalone otherwise,
/// and resolves the round. Approving again in the same slot is a no-op.
#[derive(Debug, Clone, Copy, Default)]
pub struct Approve;

impl Approve {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: the gate refused the actor, it isn't a named approver, the round is
    /// closed or the subject changed, or a database error.
    pub async fn execute(&self, input: data::Approve) -> Result<Approval, ApprovalsError> {
        // Authorize against the acting model before delegation is unwound.
        shared::authorize(&input.actor, &input.approvable).await?;
        let expires_at = input.expires_at.or_else(|| {
            ApprovalsConfig::current()
                .expiry_default
                .0
                .map(|seconds| time::plus_seconds(time::now(), seconds))
        });
        let fields = DecisionFields {
            reason: input.reason.clone(),
            expires_at,
            weight: input.weight,
        };
        let models = host_models().await;
        let attempt = async || {
            let target = shared::decision_target(&models, &input.actor, &input.approvable, input.request, true).await?;
            Box::pin(shared::guard_subject_version(&models, &target)).await?;
            shared::lapse_overdue_decision(&target).await?;
            let recorded = shared::write_in_slot(async || {
                shared::write_decision(&models, &target, ApprovalStatus::Approved, &fields).await
            })
            .await?;
            Ok::<_, ApprovalsError>((target, recorded))
        };
        // A stage that settled between choosing it and writing (a concurrent decision resolved
        // it) refuses the write; the decision is worked out again, for the stage open now.
        let mut tries = 1;
        let outcome = loop {
            match Box::pin(attempt()).await {
                Err(ApprovalsError::StageNotOpen { .. }) if tries < 3 => tries += 1,
                outcome => break outcome,
            }
        };
        let (target, recorded) = match outcome {
            Ok(done) => done,
            Err(closed @ ApprovalsError::ClosedRequest { .. }) => {
                return shared::held_in_closed_round(closed, &input.actor, &input.approvable, ApprovalStatus::Approved)
                    .await;
            }
            Err(error) => return Err(error),
        };
        if !recorded.changed {
            // The same decision is already recorded; its round may still be unresolved when the
            // call that wrote it lost its follow-up (a dropped future), so settle it now.
            if let Some(mut request) = target.request {
                Box::pin(request.resolve()).await?;
            }
            return Ok(recorded.approval);
        }
        if let Some((superseded, from)) = recorded.superseded {
            shared::status_changed(
                StatusSubject::Approval(superseded),
                from,
                ApprovalStatus::Cancelled,
                Some(target.actor.clone()),
            )
            .await?;
        }
        ApprovalApproved {
            approval: recorded.approval.clone(),
        }
        .dispatch()
        .await?;
        shared::status_changed(
            StatusSubject::Approval(recorded.approval.clone()),
            recorded.from,
            ApprovalStatus::Approved,
            Some(target.actor.clone()),
        )
        .await?;
        if let Some(mut request) = target.request {
            Box::pin(request.resolve()).await?;
        }
        Ok(recorded.approval)
    }
}
