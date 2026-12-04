use laravel::db;
use laravel::model::create;

use crate::actions::shared;
use crate::data::{self, NamedApprover};
use crate::enums::{ApprovalRule, ApprovalStatus};
use crate::error::ApprovalsError;
use crate::events::{ApprovalRoundOpened, ApprovalStageOpened};
use crate::models::{ApprovalRequest, ApprovalRequestStage};
use crate::support::registry::host_models;
use crate::support::{approvers, exclusions, fingerprint, keys, time};

/// Opens a staged round: every stage is validated first, then the round and its stages are
/// written in one transaction with the first stage open.
#[derive(Debug, Clone, Copy, Default)]
pub struct RequestStagedApproval;

impl RequestStagedApproval {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: a stage could never resolve, requires more approvals than it names,
    /// names an excluded approver, or a database error.
    pub async fn execute(&self, input: data::OpenStagedRequest) -> Result<ApprovalRequest, ApprovalsError> {
        let models = host_models().await;
        let subject_id = keys::key_of(&input.subject)?;
        let excluded = approvers::excluded(&input.excluded)?;
        let mut refused = excluded.clone();
        refused.extend(exclusions::excluded_for(&input.subject, None).await?);
        let mut named = Vec::with_capacity(input.stages.len());
        let mut required = Vec::with_capacity(input.stages.len());
        for definition in &input.stages {
            let stage_named = approvers::name(&models, &definition.approvers, &input.subject).await?;
            let stage_required = approvers::required(&stage_named, definition.required_approvers)?;
            approvers::ensure_none_excluded(&stage_named, &refused)?;
            approvers::ensure_reachable(definition.rule, definition.quorum, stage_required, &stage_named)?;
            named.push(stage_named);
            required.push(stage_required);
        }
        let fingerprint = fingerprint::current(&models, &input.subject).await?;
        let total = required.iter().copied().fold(0_i64, i64::saturating_add);
        let (request, first) = shared::transaction(async || {
            let request = create!(ApprovalRequest {
                subject_type: input.subject.kind.as_str(),
                subject_id: subject_id,
                rule: ApprovalRule::Unanimous,
                required_approvers: total,
                status: ApprovalStatus::Pending,
                expires_at: input.expires_at.map(time::second),
                staged: true,
                reject_on_stage_rejection: input.reject_on_stage_rejection,
                workflow: input.workflow.clone(),
                excluded_approvers: NamedApprover::exclusion_payload(&excluded),
                subject_fingerprint: fingerprint.clone(),
            })
            .await?;
            let mut first: Option<ApprovalRequestStage> = None;
            for (index, ((definition, stage_named), stage_required)) in
                input.stages.iter().zip(&named).zip(&required).enumerate()
            {
                let position = i64::try_from(index).unwrap_or(i64::MAX - 1) + 1;
                let stage = create!(ApprovalRequestStage {
                    approval_request_id: request.id,
                    position: position,
                    name: definition.name.clone(),
                    rule: definition.rule,
                    quorum: definition.quorum,
                    approvers: NamedApprover::payload(stage_named),
                    required_approvers: *stage_required,
                    status: ApprovalStatus::Pending,
                    opened_at: (position == 1).then(time::now),
                })
                .await?;
                if first.is_none() {
                    first = Some(stage);
                }
            }
            Ok((request, first))
        })
        .await?;
        let opening = input
            .stages
            .first()
            .map_or_else(Vec::new, |stage| approvers::unique(&stage.approvers));
        ApprovalRoundOpened {
            round: request.clone(),
            approvers: opening,
            stage: first.clone(),
        }
        .dispatch()
        .await?;
        if let Some(first) = first {
            db::after_commit(move || async move {
                ApprovalStageOpened { stage: first }.dispatch().await?;
                Ok(())
            })
            .await
            .map_err(ApprovalsError::lift)?;
        }
        Ok(request)
    }
}
