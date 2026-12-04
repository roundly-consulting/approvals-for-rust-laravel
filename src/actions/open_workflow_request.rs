use crate::actions::{OpenApprovalRequest, RequestStagedApproval};
use crate::data::{self, StageDefinition};
use crate::error::ApprovalsError;
use crate::models::ApprovalRequest;
use crate::support::{time, workflows};

/// Opens a round from a named workflow preset: a flat preset takes every approver given, a
/// staged one exactly one approver group per stage.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenWorkflowRequest {
    open_request: OpenApprovalRequest,
    open_staged_request: RequestStagedApproval,
}

impl OpenWorkflowRequest {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::UnknownWorkflow`], [`ApprovalsError::InvalidWorkflow`] (including a
    /// staged preset given the wrong number of approver groups), or what opening the round
    /// fails with.
    pub async fn execute(&self, input: data::OpenWorkflowRequest) -> Result<ApprovalRequest, ApprovalsError> {
        let preset = workflows::resolve(&input.workflow)?;
        let expires_at = input
            .expires_at
            .or_else(|| preset.expiry.map(|seconds| time::plus_seconds(time::now(), seconds)));
        if !preset.is_staged() {
            let mut request = data::OpenRequest::new(input.subject)
                .from(input.approvers.into_iter().flatten())
                .rule(preset.rule, preset.quorum)
                .excluding(input.excluded);
            request.required_approvers = preset.required_approvers;
            request.expires_at = expires_at;
            request.workflow = Some(preset.name);
            return self.open_request.execute(request).await;
        }
        if input.approvers.len() != preset.stages.len() {
            return Err(ApprovalsError::InvalidWorkflow {
                name: preset.name,
                detail: "one approver group per stage is required for a staged workflow.".to_owned(),
            });
        }
        let definitions = preset
            .stages
            .iter()
            .zip(input.approvers)
            .map(|(stage, group)| StageDefinition {
                approvers: group,
                rule: stage.rule,
                quorum: stage.quorum,
                name: stage.name.clone(),
                required_approvers: Some(stage.required_approvers),
            });
        let mut request = data::OpenStagedRequest::new(input.subject, definitions).excluding(input.excluded);
        request.reject_on_stage_rejection = preset.reject_on_stage_rejection;
        request.expires_at = expires_at;
        request.workflow = Some(preset.name);
        self.open_staged_request.execute(request).await
    }
}
