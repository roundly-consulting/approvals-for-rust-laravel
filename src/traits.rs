//! The traits host models implement: an approver ([`GivesApprovals`]), an approvable
//! ([`HasApprovals`]) and a subject of approval rounds ([`RequiresApproval`]). Every method
//! goes through [`approvals()`](crate::approvals), so a fake sees each call.

use laravel::model::Model;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::database::SoftDeletable;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::{self, ApprovalProgress, StageDefinition};
use crate::enums::{ApprovalRule, ApprovalStatus};
use crate::error::ApprovalsError;
use crate::helper::api;
use crate::models::{Approval, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};
use crate::support::keys::HostKey;

fn reference<M: Model<Key = HostKey>>(model: &M) -> ModelRef {
    ModelRef::new(M::META.morph, *M::META.key.get(model))
}

/// A host model that decides on approvables (a user, a team member). Register it with
/// [`ApprovalsServiceProvider::approver`](crate::ApprovalsServiceProvider::approver) so its
/// weight and existence can be read back from a stored `{type, id}`.
///
/// It is also [`SoftDeletable`](crate::SoftDeletable) (re-exported from the toolkit): when its
/// `DELETED_AT` names a column, a trashed approver no longer exists for the threshold re-check, as
/// PHP's `SoftDeletes` scope hides it.
pub trait GivesApprovals: Model<Key = HostKey> + SoftDeletable + Send + Sync + 'static {
    /// The weight this approver's decisions carry towards a quorum or weighted threshold on
    /// `approvable` (1 by default; negative reads as 0).
    fn approval_weight(&self, approvable: Option<&ModelRef>) -> i64 {
        let _ = approvable;
        1
    }

    /// Every decision it gave, oldest first.
    fn given_approvals(&self) -> impl Future<Output = Result<Vec<Approval>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.approvals_by(&me).await }
    }

    /// Whether it approved `model` (in force).
    fn has_approved(&self, model: &ModelRef) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let (me, model) = (reference(self), model.clone());
        async move { api().await?.is_approved_by(&model, &me).await }
    }

    /// Whether it rejected `model`.
    fn has_rejected(&self, model: &ModelRef) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let (me, model) = (reference(self), model.clone());
        async move { api().await?.is_rejected_by(&model, &me).await }
    }

    /// Its latest decision on `model`.
    fn approval_for(&self, model: &ModelRef) -> impl Future<Output = Result<Option<Approval>, ApprovalsError>> + Send {
        let (me, model) = (reference(self), model.clone());
        async move { api().await?.approval_for(&me, &model).await }
    }

    /// Approves `model`.
    fn approve(
        &self,
        model: &ModelRef,
        reason: Option<String>,
    ) -> impl Future<Output = Result<Approval, ApprovalsError>> + Send {
        let mut input = data::Approve::new(model.clone(), reference(self));
        input.reason = reason;
        async move { api().await?.approve(input).await }
    }

    /// Rejects `model`.
    fn reject(
        &self,
        model: &ModelRef,
        reason: Option<String>,
    ) -> impl Future<Output = Result<Approval, ApprovalsError>> + Send {
        let mut input = data::Reject::new(model.clone(), reference(self));
        input.reason = reason;
        async move { api().await?.reject(input).await }
    }

    /// Withdraws its live decision on `model`.
    fn cancel_approval(
        &self,
        model: &ModelRef,
        reason: Option<String>,
    ) -> impl Future<Output = Result<Option<Approval>, ApprovalsError>> + Send {
        let mut input = data::Cancel::new(model.clone(), reference(self));
        input.reason = reason;
        async move { api().await?.cancel(input).await }
    }

    /// Toggles its approval of `model`; whether it is approved now.
    fn toggle_approval(&self, model: &ModelRef) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let input = data::Approve::new(model.clone(), reference(self));
        async move { api().await?.toggle(input).await }
    }

    /// Every delegation it made, oldest first.
    fn approval_delegations(&self) -> impl Future<Output = Result<Vec<ApprovalDelegation>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.delegations_of(&me).await }
    }

    /// Hands its authority to `delegate`, from `from` until `until`, within `scope`.
    fn delegate_approvals_to(
        &self,
        delegate: &ModelRef,
        from: Option<Timestamp>,
        until: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> impl Future<Output = Result<ApprovalDelegation, ApprovalsError>> + Send {
        let mut input = data::Delegate::new(reference(self), delegate.clone());
        input.starts_at = from;
        input.ends_at = until;
        input.scope = scope.cloned();
        async move { api().await?.delegate(input).await }
    }

    /// Revokes its delegations (only those to `delegate` when given); how many.
    fn revoke_approval_delegation(
        &self,
        delegate: Option<&ModelRef>,
    ) -> impl Future<Output = Result<u64, ApprovalsError>> + Send {
        let (me, delegate) = (reference(self), delegate.cloned());
        async move { api().await?.revoke_delegations(&me, delegate.as_ref()).await }
    }
}

/// A host model decisions are made on. Register it with
/// [`ApprovalsServiceProvider::approvable`](crate::ApprovalsServiceProvider::approvable) so its
/// fingerprint can be read back from a stored `{type, id}`.
pub trait HasApprovals: Model<Key = HostKey> + Send + Sync + 'static {
    /// A version of the model (a number, or a digest of what approvers judge, at most 255
    /// characters): a round opened on one version takes no decision on another, as
    /// `APPROVALS_FINGERPRINT_ON_CHANGE` says. `None` (the default) opts out.
    fn approval_fingerprint(&self) -> Option<String> {
        None
    }

    /// Every decision on it, oldest first.
    fn approvals(&self) -> impl Future<Output = Result<Vec<Approval>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.approvals_of(&me).await }
    }

    /// Whether `actor` approved it (in force).
    fn has_been_approved_by(&self, actor: &ModelRef) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let (me, actor) = (reference(self), actor.clone());
        async move { api().await?.is_approved_by(&me, &actor).await }
    }

    /// Whether `actor` rejected it.
    fn has_been_rejected_by(&self, actor: &ModelRef) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let (me, actor) = (reference(self), actor.clone());
        async move { api().await?.is_rejected_by(&me, &actor).await }
    }

    /// [`has_been_approved_by`](Self::has_been_approved_by).
    fn is_approved_by(&self, actor: &ModelRef) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        self.has_been_approved_by(actor)
    }

    /// The approvals in force on it.
    fn approval_count(&self) -> impl Future<Output = Result<u64, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.approval_count(&me).await }
    }

    /// The asks in force on it.
    fn pending_approvals(&self) -> impl Future<Output = Result<Vec<Approval>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.pending_approvals(&me).await }
    }
}

/// A host model that goes through approval rounds.
pub trait RequiresApproval: HasApprovals {
    /// Its rounds, oldest first.
    fn approval_requests(&self) -> impl Future<Output = Result<Vec<ApprovalRequest>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.requests_of(&me).await }
    }

    /// Opens a flat round of `approvers` under `rule`.
    fn request_approval(
        &self,
        approvers: Vec<ModelRef>,
        rule: ApprovalRule,
        quorum: Option<i64>,
    ) -> impl Future<Output = Result<ApprovalRequest, ApprovalsError>> + Send {
        let input = data::OpenRequest::new(reference(self))
            .from(approvers)
            .rule(rule, quorum);
        async move { api().await?.open_request(input).await }
    }

    /// Opens a staged round.
    fn request_staged_approval(
        &self,
        stages: Vec<StageDefinition>,
        reject_on_stage_rejection: bool,
        expires_at: Option<Timestamp>,
    ) -> impl Future<Output = Result<ApprovalRequest, ApprovalsError>> + Send {
        let mut input = data::OpenStagedRequest::new(reference(self), stages);
        input.reject_on_stage_rejection = reject_on_stage_rejection;
        input.expires_at = expires_at;
        async move { api().await?.open_staged_request(input).await }
    }

    /// The open stage of its latest round.
    fn current_stage(&self) -> impl Future<Output = Result<Option<ApprovalRequestStage>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.current_stage(&me).await }
    }

    /// How far its latest round has progressed.
    fn approval_progress(&self) -> impl Future<Output = Result<Option<ApprovalProgress>, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.progress(&me).await }
    }

    /// The status of its latest round.
    fn current_approval_status(&self) -> impl Future<Output = Result<ApprovalStatus, ApprovalsError>> + Send {
        let me = reference(self);
        async move { api().await?.status(&me).await }
    }

    /// Whether its latest round was approved.
    fn is_approved(&self) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let status = self.current_approval_status();
        async move { Ok(status.await? == ApprovalStatus::Approved) }
    }

    /// Whether its latest round is still pending (or it has none).
    fn is_pending_approval(&self) -> impl Future<Output = Result<bool, ApprovalsError>> + Send {
        let status = self.current_approval_status();
        async move { Ok(status.await? == ApprovalStatus::Pending) }
    }
}
