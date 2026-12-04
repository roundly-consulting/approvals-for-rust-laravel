use laravel::model::create;

use crate::data;
use crate::data::NamedApprover;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::ApprovalRoundOpened;
use crate::models::ApprovalRequest;
use crate::support::registry::host_models;
use crate::support::{approvers, exclusions, fingerprint, keys, time};

/// Opens a flat round on a subject: its approvers (weights read now), rule, headcount, deadline
/// and exclusions, with the subject's fingerprint stamped.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenApprovalRequest;

impl OpenApprovalRequest {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: the round could never resolve, more approvals are required than were
    /// named, a named approver is excluded, or a database error.
    pub async fn execute(&self, input: data::OpenRequest) -> Result<ApprovalRequest, ApprovalsError> {
        let models = host_models().await;
        let subject_id = keys::key_of(&input.subject)?;
        let named = approvers::name(&models, &input.approvers, &input.subject).await?;
        let excluded = approvers::excluded(&input.excluded)?;
        let mut refused = excluded.clone();
        refused.extend(exclusions::excluded_for(&input.subject, None).await?);
        approvers::ensure_none_excluded(&named, &refused)?;
        let required = approvers::required(&named, input.required_approvers)?;
        approvers::ensure_reachable(input.rule, input.quorum, required, &named)?;
        let fingerprint = fingerprint::current(&models, &input.subject).await?;
        let request = create!(ApprovalRequest {
            subject_type: input.subject.kind.as_str(),
            subject_id: subject_id,
            rule: input.rule,
            quorum: input.quorum,
            required_approvers: required,
            approvers: NamedApprover::payload(&named),
            status: ApprovalStatus::Pending,
            expires_at: input.expires_at.map(time::second),
            workflow: input.workflow.clone(),
            excluded_approvers: NamedApprover::exclusion_payload(&excluded),
            subject_fingerprint: fingerprint,
        })
        .await?;
        ApprovalRoundOpened {
            round: request.clone(),
            approvers: approvers::unique(&input.approvers),
            stage: None,
        }
        .dispatch()
        .await?;
        Ok(request)
    }
}
