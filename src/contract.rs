//! The package's API: what the [`approvals()`](crate::approvals) helper resolves.

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::{
    ApprovalProgress, Approve, Ask, Cancel, Close, Delegate, OpenRequest, OpenStagedRequest, OpenWorkflowRequest,
    Recheck, Reject, ReplaceFlatApprovers, ReplaceStageApprovers, RequestConfirmation, SubjectRounds, Sweep,
    ThresholdVerdict, WorkflowPreset,
};
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::models::{Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};

/// Everything the package offers an application: decisions, rounds, delegations, expiry and
/// single-use confirmations. Host models come in as `{type, id}` references ([`ModelRef`]).
#[async_trait]
pub trait ApprovalsApi: Send + Sync {
    /// Records an approval (in the approvable's open round when it has one).
    async fn approve(&self, input: Approve) -> Result<Approval, ApprovalsError>;

    /// Records a rejection.
    async fn reject(&self, input: Reject) -> Result<Approval, ApprovalsError>;

    /// Asks one actor for a decision.
    async fn ask(&self, input: Ask) -> Result<Approval, ApprovalsError>;

    /// Withdraws the actor's live decision; `None` when there is none.
    async fn cancel(&self, input: Cancel) -> Result<Option<Approval>, ApprovalsError>;

    /// Toggles the actor's approval; whether it is approved now.
    async fn toggle(&self, input: Approve) -> Result<bool, ApprovalsError>;

    /// Opens a flat round.
    async fn open_request(&self, input: OpenRequest) -> Result<ApprovalRequest, ApprovalsError>;

    /// Opens a staged round.
    async fn open_staged_request(&self, input: OpenStagedRequest) -> Result<ApprovalRequest, ApprovalsError>;

    /// Opens a round from a named workflow preset.
    async fn open_workflow_request(&self, input: OpenWorkflowRequest) -> Result<ApprovalRequest, ApprovalsError>;

    /// The workflow preset `name`, validated.
    fn preset(&self, name: &str) -> Result<WorkflowPreset, ApprovalsError>;

    /// Closes a subject's open round(s) from outside; how many it closed.
    async fn close(&self, input: Close) -> Result<u64, ApprovalsError>;

    /// Hands the open stage of a staged round to other pending approvers.
    async fn replace_stage_approvers(&self, input: ReplaceStageApprovers) -> Result<ApprovalRequest, ApprovalsError>;

    /// Hands a flat round to other pending approvers.
    async fn replace_flat_approvers(&self, input: ReplaceFlatApprovers) -> Result<ApprovalRequest, ApprovalsError>;

    /// Voids the subject's open rounds whose subject changed since they opened; how many.
    async fn void_if_changed(&self, input: SubjectRounds) -> Result<u64, ApprovalsError>;

    /// Re-checks whether the subject's open round can still reach its threshold.
    async fn recheck_threshold(&self, input: Recheck) -> Result<Option<ThresholdVerdict>, ApprovalsError>;

    /// Whether `actor` approved `approvable` (in force).
    async fn is_approved_by(&self, approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError>;

    /// Whether `actor` rejected `approvable`.
    async fn is_rejected_by(&self, approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError>;

    /// Whether `approvable` has a pending decision (an ask) in force.
    async fn has_pending(&self, approvable: &ModelRef) -> Result<bool, ApprovalsError>;

    /// The approvals in force on `approvable`.
    async fn approval_count(&self, approvable: &ModelRef) -> Result<u64, ApprovalsError>;

    /// The asks in force on `approvable`.
    async fn pending_approvals(&self, approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError>;

    /// Every decision on `approvable`, oldest first.
    async fn approvals_of(&self, approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError>;

    /// Every decision `actor` gave, oldest first.
    async fn approvals_by(&self, actor: &ModelRef) -> Result<Vec<Approval>, ApprovalsError>;

    /// `actor`'s latest decision on `approvable`.
    async fn approval_for(&self, actor: &ModelRef, approvable: &ModelRef) -> Result<Option<Approval>, ApprovalsError>;

    /// The status of the subject's latest round (`Pending` without one, `Expired` once overdue).
    async fn status(&self, subject: &ModelRef) -> Result<ApprovalStatus, ApprovalsError>;

    /// Whether the subject changed since its open round opened.
    async fn subject_changed(&self, subject: &ModelRef) -> Result<bool, ApprovalsError>;

    /// How far the subject's latest round has progressed.
    async fn progress(&self, subject: &ModelRef) -> Result<Option<ApprovalProgress>, ApprovalsError>;

    /// The open stage of the subject's latest round.
    async fn current_stage(&self, subject: &ModelRef) -> Result<Option<ApprovalRequestStage>, ApprovalsError>;

    /// The subject's rounds, oldest first.
    async fn requests_of(&self, subject: &ModelRef) -> Result<Vec<ApprovalRequest>, ApprovalsError>;

    /// Hands a delegator's authority to a delegate.
    async fn delegate(&self, input: Delegate) -> Result<ApprovalDelegation, ApprovalsError>;

    /// Revokes a delegator's delegations (only those to `delegate` when given); how many.
    async fn revoke_delegations(
        &self,
        delegator: &ModelRef,
        delegate: Option<&ModelRef>,
    ) -> Result<u64, ApprovalsError>;

    /// A delegator's delegations active at `at` (now when `None`), within `scope` when given.
    async fn active_delegations(
        &self,
        delegator: &ModelRef,
        at: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> Result<Vec<ApprovalDelegation>, ApprovalsError>;

    /// Every delegation a delegator made, oldest first.
    async fn delegations_of(&self, delegator: &ModelRef) -> Result<Vec<ApprovalDelegation>, ApprovalsError>;

    /// The newest delegation to `delegate` active at `at`, within `scope` when given.
    async fn delegation_for(
        &self,
        delegate: &ModelRef,
        at: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> Result<Option<ApprovalDelegation>, ApprovalsError>;

    /// Lapses overdue decisions and rounds; how many.
    async fn expire(&self, sweep: Sweep) -> Result<u64, ApprovalsError>;

    /// Asks one person to confirm one exact action, once.
    async fn request_confirmation(&self, input: RequestConfirmation) -> Result<ApprovalConfirmation, ApprovalsError>;

    /// Confirms a confirmation with its payload hash.
    async fn confirm(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        hash: &str,
    ) -> Result<ApprovalConfirmation, ApprovalsError>;

    /// Declines a confirmation.
    async fn decline(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        reason: Option<String>,
    ) -> Result<ApprovalConfirmation, ApprovalsError>;

    /// The confirmations open for `person`.
    async fn pending_confirmations_for(&self, person: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError>;

    /// Every confirmation about `subject`.
    async fn confirmations_for(&self, subject: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError>;

    /// Lapses overdue confirmations; how many.
    async fn expire_confirmations(&self, sweep: Sweep) -> Result<u64, ApprovalsError>;
}
