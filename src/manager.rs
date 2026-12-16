//! The API's implementation: thin methods that run an action (or a read) each.

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use package_toolkit_for_rust_laravel::{app, async_trait};

use crate::actions;
use crate::contract::ApprovalsApi;
use crate::data::{self, ApprovalProgress, ThresholdVerdict, WorkflowPreset};
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::models::{Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};
use crate::support::{checker, workflows};

/// The package's API, for dependency injection: every method runs the same code as the
/// [`approvals()`](crate::approvals) helper.
#[derive(Debug, Clone, Copy, Default)]
pub struct ApprovalsManager;

#[async_trait]
impl ApprovalsApi for ApprovalsManager {
    async fn approve(&self, input: data::Approve) -> Result<Approval, ApprovalsError> {
        running()?;
        Box::pin(actions::Approve.execute(input)).await
    }

    async fn reject(&self, input: data::Reject) -> Result<Approval, ApprovalsError> {
        running()?;
        Box::pin(actions::Reject.execute(input)).await
    }

    async fn ask(&self, input: data::Ask) -> Result<Approval, ApprovalsError> {
        running()?;
        Box::pin(actions::RequestApproval.execute(input)).await
    }

    async fn cancel(&self, input: data::Cancel) -> Result<Option<Approval>, ApprovalsError> {
        running()?;
        actions::CancelApproval.execute(input).await
    }

    async fn toggle(&self, input: data::Approve) -> Result<bool, ApprovalsError> {
        running()?;
        Box::pin(actions::ToggleApproval::default().execute(input)).await
    }

    async fn open_request(&self, input: data::OpenRequest) -> Result<ApprovalRequest, ApprovalsError> {
        running()?;
        actions::OpenApprovalRequest.execute(input).await
    }

    async fn open_staged_request(&self, input: data::OpenStagedRequest) -> Result<ApprovalRequest, ApprovalsError> {
        running()?;
        actions::RequestStagedApproval.execute(input).await
    }

    async fn open_workflow_request(&self, input: data::OpenWorkflowRequest) -> Result<ApprovalRequest, ApprovalsError> {
        running()?;
        actions::OpenWorkflowRequest::default().execute(input).await
    }

    fn preset(&self, name: &str) -> Result<WorkflowPreset, ApprovalsError> {
        running()?;
        workflows::resolve(name)
    }

    async fn close(&self, input: data::Close) -> Result<u64, ApprovalsError> {
        running()?;
        actions::CloseApprovalRequest.execute(input).await
    }

    async fn replace_stage_approvers(
        &self,
        input: data::ReplaceStageApprovers,
    ) -> Result<ApprovalRequest, ApprovalsError> {
        running()?;
        actions::ReplaceStageApprovers.execute(input).await
    }

    async fn replace_flat_approvers(
        &self,
        input: data::ReplaceFlatApprovers,
    ) -> Result<ApprovalRequest, ApprovalsError> {
        running()?;
        actions::ReplaceRequestApprovers.execute(input).await
    }

    async fn void_if_changed(&self, input: data::SubjectRounds) -> Result<u64, ApprovalsError> {
        running()?;
        Box::pin(actions::VoidChangedApprovalRequests.execute(input)).await
    }

    async fn recheck_threshold(&self, input: data::Recheck) -> Result<Option<ThresholdVerdict>, ApprovalsError> {
        running()?;
        Box::pin(actions::RecheckApprovalThreshold.execute(input)).await
    }

    async fn is_approved_by(&self, approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError> {
        running()?;
        checker::is_approved_by(approvable, actor).await
    }

    async fn is_rejected_by(&self, approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError> {
        running()?;
        checker::is_rejected_by(approvable, actor).await
    }

    async fn has_pending(&self, approvable: &ModelRef) -> Result<bool, ApprovalsError> {
        running()?;
        checker::has_pending(approvable).await
    }

    async fn approval_count(&self, approvable: &ModelRef) -> Result<u64, ApprovalsError> {
        running()?;
        checker::approval_count(approvable).await
    }

    async fn pending_approvals(&self, approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
        running()?;
        checker::pending_approvals(approvable).await
    }

    async fn approvals_of(&self, approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
        running()?;
        checker::approvals_of(approvable).await
    }

    async fn approvals_by(&self, actor: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
        running()?;
        checker::approvals_by(actor).await
    }

    async fn approval_for(&self, actor: &ModelRef, approvable: &ModelRef) -> Result<Option<Approval>, ApprovalsError> {
        running()?;
        checker::approval_for(actor, approvable).await
    }

    async fn status(&self, subject: &ModelRef) -> Result<ApprovalStatus, ApprovalsError> {
        running()?;
        checker::status(subject).await
    }

    async fn subject_changed(&self, subject: &ModelRef) -> Result<bool, ApprovalsError> {
        running()?;
        checker::subject_changed(subject).await
    }

    async fn progress(&self, subject: &ModelRef) -> Result<Option<ApprovalProgress>, ApprovalsError> {
        running()?;
        checker::progress(subject).await
    }

    async fn current_stage(&self, subject: &ModelRef) -> Result<Option<ApprovalRequestStage>, ApprovalsError> {
        running()?;
        checker::current_stage(subject).await
    }

    async fn requests_of(&self, subject: &ModelRef) -> Result<Vec<ApprovalRequest>, ApprovalsError> {
        running()?;
        checker::requests_of(subject).await
    }

    async fn delegate(&self, input: data::Delegate) -> Result<ApprovalDelegation, ApprovalsError> {
        running()?;
        actions::DelegateApprovals.execute(input).await
    }

    async fn revoke_delegations(
        &self,
        delegator: &ModelRef,
        delegate: Option<&ModelRef>,
    ) -> Result<u64, ApprovalsError> {
        running()?;
        actions::RevokeApprovalDelegation.execute(delegator, delegate).await
    }

    async fn active_delegations(
        &self,
        delegator: &ModelRef,
        at: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
        running()?;
        checker::active_delegations(delegator, at, scope).await
    }

    async fn delegations_of(&self, delegator: &ModelRef) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
        running()?;
        checker::delegations_of(delegator).await
    }

    async fn delegation_for(
        &self,
        delegate: &ModelRef,
        at: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> Result<Option<ApprovalDelegation>, ApprovalsError> {
        running()?;
        checker::delegation_for(delegate, at, scope).await
    }

    async fn expire(&self, sweep: data::Sweep) -> Result<u64, ApprovalsError> {
        running()?;
        actions::ExpireApprovals.execute(sweep).await
    }

    async fn request_confirmation(
        &self,
        input: data::RequestConfirmation,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        running()?;
        actions::RequestConfirmation.execute(input).await
    }

    async fn confirm(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        hash: &str,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        running()?;
        Box::pin(actions::Confirm.execute(confirmation, person, hash)).await
    }

    async fn decline(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        reason: Option<String>,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        running()?;
        Box::pin(actions::Decline.execute(confirmation, person, reason)).await
    }

    async fn pending_confirmations_for(&self, person: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError> {
        running()?;
        checker::pending_confirmations_for(person).await
    }

    async fn confirmations_for(&self, subject: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError> {
        running()?;
        checker::confirmations_for(subject).await
    }

    async fn expire_confirmations(&self, sweep: data::Sweep) -> Result<u64, ApprovalsError> {
        running()?;
        actions::ExpireConfirmations.execute(sweep).await
    }
}

/// The actions read the settings and the database: an error, not a panic, outside a running
/// application.
fn running() -> Result<(), ApprovalsError> {
    Ok(app::ensure_running("ApprovalsManager")?)
}
