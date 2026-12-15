//! A recording test double for the API (the PHP `ApprovalsFake`).

use std::sync::Mutex;

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::contract::ApprovalsApi;
use crate::data::{self, ApprovalProgress, ThresholdVerdict, WorkflowPreset};
use crate::enums::{ApprovalOperation, ApprovalStatus};
use crate::error::ApprovalsError;
use crate::manager::ApprovalsManager;
use crate::models::{Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};

/// What a recorded operation was about. A decision's `subject` is its approvable and its
/// `actor` the deciding actor; a delegation's `actor` is the delegator; a confirmation's
/// `subject` is what it is about and its `actor` the person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationContext {
    /// The approvable or subject.
    pub subject: Option<ModelRef>,
    /// The actor, delegator or person.
    pub actor: Option<ModelRef>,
    /// The delegate.
    pub delegate: Option<ModelRef>,
    /// The delegation's scope.
    pub scope: Option<ModelRef>,
    /// The pinned round.
    pub request: Option<i64>,
    /// The workflow preset a round opened from.
    pub workflow: Option<String>,
    /// The stage whose approvers were replaced.
    pub stage: Option<String>,
    /// A close's outcome, or a re-check's closing outcome.
    pub outcome: Option<ApprovalStatus>,
    /// A sweep's subject type.
    pub subject_type: Option<String>,
    /// The reason given.
    pub reason: Option<String>,
}

/// What a recorded operation returned.
// Records are few and test-only, so their size doesn't matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum OperationResult {
    /// A decision.
    Approval(Approval),
    /// A withdrawn decision, if any.
    Withdrawn(Option<Approval>),
    /// Whether a toggle left the approvable approved.
    Toggled(bool),
    /// A round.
    Request(ApprovalRequest),
    /// A count: closed, voided, revoked or lapsed.
    Count(u64),
    /// A delegation.
    Delegation(ApprovalDelegation),
    /// A re-check's verdict.
    Verdict(Option<ThresholdVerdict>),
    /// A confirmation.
    Confirmation(ApprovalConfirmation),
}

impl OperationResult {
    fn count(&self) -> u64 {
        match self {
            Self::Count(count) => *count,
            _ => 0,
        }
    }
}

/// One recorded operation.
#[derive(Debug, Clone)]
pub struct RecordedOperation {
    /// Which.
    pub operation: ApprovalOperation,
    /// About what.
    pub context: OperationContext,
    /// What it returned.
    pub result: OperationResult,
}

/// A test double for the package's API: runs every call for real (on the test database) and
/// records each state-changing operation that succeeded, for the `assert_*` helpers.
///
/// ```ignore
/// let fake = Arc::new(ApprovalsFake::default());
/// app.swap_as(fake.clone() as Arc<dyn ApprovalsApi>);
/// // … run the code under test …
/// fake.assert_approved(&post, Some(&user));
/// ```
#[derive(Debug, Default)]
pub struct ApprovalsFake {
    inner: ApprovalsManager,
    recorded: Mutex<Vec<RecordedOperation>>,
}

impl ApprovalsFake {
    fn record<T>(
        &self,
        operation: ApprovalOperation,
        context: OperationContext,
        result: Result<T, ApprovalsError>,
        wrap: impl FnOnce(&T) -> OperationResult,
    ) -> Result<T, ApprovalsError> {
        if let Ok(value) = &result
            && let Ok(mut recorded) = self.recorded.lock()
        {
            recorded.push(RecordedOperation {
                operation,
                context,
                result: wrap(value),
            });
        }
        result
    }

    /// Every recorded operation, in call order.
    #[must_use]
    pub fn recorded(&self) -> Vec<RecordedOperation> {
        self.recorded
            .lock()
            .map_or_else(|_| Vec::new(), |recorded| recorded.clone())
    }

    /// The recorded operations of one kind, in call order.
    #[must_use]
    pub fn recorded_of(&self, operation: ApprovalOperation) -> Vec<RecordedOperation> {
        self.recorded()
            .into_iter()
            .filter(|recorded| recorded.operation == operation)
            .collect()
    }

    fn matching(&self, operation: ApprovalOperation, subject: &ModelRef, actor: Option<&ModelRef>) -> usize {
        self.recorded_of(operation)
            .iter()
            .filter(|recorded| {
                names(recorded.context.subject.as_ref(), subject)
                    && actor.is_none_or(|actor| names(recorded.context.actor.as_ref(), actor))
            })
            .count()
    }

    #[track_caller]
    fn assert_decision(&self, operation: ApprovalOperation, verb: &str, approvable: &ModelRef, by: Option<&ModelRef>) {
        assert!(
            self.matching(operation, approvable, by) > 0,
            "{}",
            if by.is_none() {
                format!("Expected the model to be {verb}, but it was not.")
            } else {
                format!("Expected the model to be {verb} by the given actor, but it was not.")
            }
        );
    }

    #[track_caller]
    fn assert_none(&self, operation: ApprovalOperation, message: &str) {
        let count = self.recorded_of(operation).len();
        assert_eq!(count, 0, "{}", message.replace("%d", &count.to_string()));
    }

    /// Asserts `approvable` was approved (by `by` when given).
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_approved(&self, approvable: &ModelRef, by: Option<&ModelRef>) {
        self.assert_decision(ApprovalOperation::Approve, "approved", approvable, by);
    }

    /// Asserts nothing was approved.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_approved(&self) {
        self.assert_none(
            ApprovalOperation::Approve,
            "Expected nothing to be approved, but %d approval(s) were recorded.",
        );
    }

    /// Asserts `approvable` was rejected (by `by` when given).
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_rejected(&self, approvable: &ModelRef, by: Option<&ModelRef>) {
        self.assert_decision(ApprovalOperation::Reject, "rejected", approvable, by);
    }

    /// Asserts nothing was rejected.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_rejected(&self) {
        self.assert_none(
            ApprovalOperation::Reject,
            "Expected nothing to be rejected, but %d rejection(s) were recorded.",
        );
    }

    /// Asserts a decision on `approvable` was asked (of `actor` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_asked(&self, approvable: &ModelRef, actor: Option<&ModelRef>) {
        self.assert_decision(ApprovalOperation::Ask, "asked for", approvable, actor);
    }

    /// Asserts no decision was asked for.
    ///
    /// # Panics
    ///
    /// When one was.
    #[track_caller]
    pub fn assert_nothing_asked(&self) {
        self.assert_none(
            ApprovalOperation::Ask,
            "Expected no decision to be asked for, but %d were recorded.",
        );
    }

    /// Asserts a decision on `approvable` was withdrawn (by `by` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_cancelled(&self, approvable: &ModelRef, by: Option<&ModelRef>) {
        self.assert_decision(ApprovalOperation::Cancel, "cancelled", approvable, by);
    }

    /// Asserts nothing was withdrawn.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_cancelled(&self) {
        self.assert_none(
            ApprovalOperation::Cancel,
            "Expected nothing to be cancelled, but %d cancellation(s) were recorded.",
        );
    }

    /// Asserts an approval of `approvable` was toggled (by `by` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_toggled(&self, approvable: &ModelRef, by: Option<&ModelRef>) {
        self.assert_decision(ApprovalOperation::Toggle, "toggled", approvable, by);
    }

    /// Asserts nothing was toggled.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_toggled(&self) {
        self.assert_none(
            ApprovalOperation::Toggle,
            "Expected nothing to be toggled, but %d toggle(s) were recorded.",
        );
    }

    /// Asserts a round was opened for `subject` (from the preset `workflow` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_opened(&self, subject: &ModelRef, workflow: Option<&str>) {
        let matched = self.recorded_of(ApprovalOperation::Open).iter().any(|recorded| {
            names(recorded.context.subject.as_ref(), subject)
                && workflow.is_none_or(|workflow| recorded.context.workflow.as_deref() == Some(workflow))
        });
        assert!(
            matched,
            "{}",
            workflow.map_or_else(
                || "Expected an approval request to be opened for the subject, but none was.".to_owned(),
                |workflow| format!(
                    "Expected an approval request to be opened for the subject from the [{workflow}] workflow, but none was."
                ),
            )
        );
    }

    /// Asserts a round was opened.
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_round_opened(&self) {
        assert!(
            !self.recorded_of(ApprovalOperation::Open).is_empty(),
            "Expected an approval round to be opened, but none was."
        );
    }

    /// Asserts a round `check` accepts was opened.
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_round_opened_where(&self, check: impl Fn(&ApprovalRequest, &RecordedOperation) -> bool) {
        let matched = self
            .recorded_of(ApprovalOperation::Open)
            .iter()
            .any(|recorded| match &recorded.result {
                OperationResult::Request(round) => check(round, recorded),
                _ => false,
            });
        assert!(
            matched,
            "Expected an approval round matching the callback to be opened, but none was."
        );
    }

    /// Asserts no round was opened.
    ///
    /// # Panics
    ///
    /// When one was.
    #[track_caller]
    pub fn assert_no_rounds_opened(&self) {
        self.assert_none(
            ApprovalOperation::Open,
            "Expected no approval round to be opened, but %d were recorded.",
        );
    }

    /// Asserts no request was opened.
    ///
    /// # Panics
    ///
    /// When one was.
    #[track_caller]
    pub fn assert_nothing_opened(&self) {
        self.assert_none(
            ApprovalOperation::Open,
            "Expected no approval request to be opened, but %d were recorded.",
        );
    }

    /// Asserts `delegator` delegated (to `to` when given).
    ///
    /// # Panics
    ///
    /// When it didn't.
    #[track_caller]
    pub fn assert_delegated(&self, delegator: &ModelRef, to: Option<&ModelRef>) {
        let matched = self.recorded_of(ApprovalOperation::Delegate).iter().any(|recorded| {
            names(recorded.context.actor.as_ref(), delegator)
                && to.is_none_or(|to| names(recorded.context.delegate.as_ref(), to))
        });
        assert!(
            matched,
            "Expected approval authority to be delegated, but no matching delegation was recorded."
        );
    }

    /// Asserts `delegator` delegated within `scope` (to `to` when given).
    ///
    /// # Panics
    ///
    /// When it didn't.
    #[track_caller]
    pub fn assert_delegated_within(&self, delegator: &ModelRef, scope: &ModelRef, to: Option<&ModelRef>) {
        let matched = self.recorded_of(ApprovalOperation::Delegate).iter().any(|recorded| {
            names(recorded.context.actor.as_ref(), delegator)
                && names(recorded.context.scope.as_ref(), scope)
                && to.is_none_or(|to| names(recorded.context.delegate.as_ref(), to))
        });
        assert!(
            matched,
            "Expected approval authority to be delegated within the scope, but no matching delegation was recorded."
        );
    }

    /// Asserts nothing was delegated.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_delegated(&self) {
        self.assert_none(
            ApprovalOperation::Delegate,
            "Expected nothing to be delegated, but %d delegation(s) were recorded.",
        );
    }

    /// Asserts `delegator`'s delegations were revoked (those to `delegate` when given).
    ///
    /// # Panics
    ///
    /// When they weren't.
    #[track_caller]
    pub fn assert_revoked(&self, delegator: &ModelRef, delegate: Option<&ModelRef>) {
        let matched = self.recorded_of(ApprovalOperation::Revoke).iter().any(|recorded| {
            names(recorded.context.actor.as_ref(), delegator)
                && delegate.is_none_or(|delegate| names(recorded.context.delegate.as_ref(), delegate))
        });
        assert!(
            matched,
            "Expected delegations to be revoked, but no matching revocation was recorded."
        );
    }

    /// Asserts nothing was revoked.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_revoked(&self) {
        self.assert_none(
            ApprovalOperation::Revoke,
            "Expected nothing to be revoked, but %d revocation(s) were recorded.",
        );
    }

    fn sweeps(&self, operation: ApprovalOperation, subject_type: Option<&str>) -> Vec<RecordedOperation> {
        self.recorded_of(operation)
            .into_iter()
            .filter(|sweep| subject_type.is_none_or(|kind| sweep.context.subject_type.as_deref() == Some(kind)))
            .collect()
    }

    fn lapsed(sweeps: &[RecordedOperation]) -> u64 {
        sweeps.iter().map(|sweep| sweep.result.count()).sum()
    }

    /// Asserts an expiry sweep ran (of `subject_type` when given) and, with `count`, that the
    /// sweeps lapsed exactly that many decisions and rounds.
    ///
    /// # Panics
    ///
    /// When none ran, or the count differs.
    #[track_caller]
    pub fn assert_expired(&self, count: Option<u64>, subject_type: Option<&str>) {
        let sweeps = self.sweeps(ApprovalOperation::Expire, subject_type);
        assert!(
            !sweeps.is_empty(),
            "{}",
            subject_type.map_or_else(
                || "Expected an expiry sweep to run, but none did.".to_owned(),
                |kind| format!("Expected an expiry sweep of [{kind}] to run, but none did."),
            )
        );
        if let Some(count) = count {
            assert_eq!(
                Self::lapsed(&sweeps),
                count,
                "Expected {count} decision(s) to be expired."
            );
        }
    }

    /// Asserts no sweep lapsed anything.
    ///
    /// # Panics
    ///
    /// When one did.
    #[track_caller]
    pub fn assert_nothing_expired(&self) {
        let lapsed = Self::lapsed(&self.sweeps(ApprovalOperation::Expire, None));
        assert_eq!(
            lapsed, 0,
            "Expected nothing to be expired, but {lapsed} decision(s) were."
        );
    }

    /// Asserts a round of `subject` was closed (as `outcome` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_closed(&self, subject: &ModelRef, outcome: Option<ApprovalStatus>) {
        let matched = self.recorded_of(ApprovalOperation::Close).iter().any(|recorded| {
            names(recorded.context.subject.as_ref(), subject)
                && outcome.is_none_or(|outcome| recorded.context.outcome == Some(outcome))
        });
        assert!(
            matched,
            "{}",
            outcome.map_or_else(
                || "Expected an approval round of the subject to be closed, but none was.".to_owned(),
                |outcome| format!(
                    "Expected an approval round of the subject to be closed as [{outcome}], but none was."
                ),
            )
        );
    }

    /// Asserts no round was closed.
    ///
    /// # Panics
    ///
    /// When one was.
    #[track_caller]
    pub fn assert_nothing_closed(&self) {
        self.assert_none(
            ApprovalOperation::Close,
            "Expected no approval round to be closed, but %d close(s) were recorded.",
        );
    }

    /// Asserts approvers of `subject` were replaced (of the stage `stage` when given).
    ///
    /// # Panics
    ///
    /// When none were.
    #[track_caller]
    pub fn assert_approvers_replaced(&self, subject: &ModelRef, stage: Option<&str>) {
        let matched = self.recorded_of(ApprovalOperation::Replace).iter().any(|recorded| {
            names(recorded.context.subject.as_ref(), subject)
                && stage.is_none_or(|stage| recorded.context.stage.as_deref() == Some(stage))
        });
        assert!(
            matched,
            "{}",
            stage.map_or_else(
                || "Expected the approvers of a stage of the subject to be replaced, but none were.".to_owned(),
                |stage| format!(
                    "Expected the approvers of the subject's [{stage}] stage to be replaced, but none were."
                ),
            )
        );
    }

    /// Asserts no approvers were replaced.
    ///
    /// # Panics
    ///
    /// When some were.
    #[track_caller]
    pub fn assert_nothing_replaced(&self) {
        self.assert_none(
            ApprovalOperation::Replace,
            "Expected no approvers to be replaced, but %d replacement(s) were recorded.",
        );
    }

    /// Asserts a void of `subject`'s changed rounds voided at least one.
    ///
    /// # Panics
    ///
    /// When none did.
    #[track_caller]
    pub fn assert_voided(&self, subject: &ModelRef) {
        let matched = self
            .recorded_of(ApprovalOperation::Void)
            .iter()
            .any(|recorded| names(recorded.context.subject.as_ref(), subject) && recorded.result.count() > 0);
        assert!(
            matched,
            "Expected an approval round of the subject to be voided, but none was."
        );
    }

    /// Asserts no void voided a round.
    ///
    /// # Panics
    ///
    /// When one did.
    #[track_caller]
    pub fn assert_nothing_voided(&self) {
        let voided = Self::lapsed(&self.recorded_of(ApprovalOperation::Void));
        assert_eq!(voided, 0, "Expected no approval round to be voided, but {voided} were.");
    }

    /// Asserts the threshold of `subject`'s round was re-checked (and, with `closed_as`, that
    /// the re-check closed it that way).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_rechecked(&self, subject: &ModelRef, closed_as: Option<ApprovalStatus>) {
        let matched = self.recorded_of(ApprovalOperation::Recheck).iter().any(|recorded| {
            names(recorded.context.subject.as_ref(), subject)
                && closed_as.is_none_or(|closed_as| {
                    matches!(&recorded.result, OperationResult::Verdict(Some(verdict)) if verdict.closed_as == Some(closed_as))
                })
        });
        assert!(
            matched,
            "{}",
            closed_as.map_or_else(
                || "Expected the threshold of an approval round of the subject to be re-checked, but none was."
                    .to_owned(),
                |outcome| format!(
                    "Expected a re-check to close an approval round of the subject as [{outcome}], but none did."
                ),
            )
        );
    }

    /// Asserts no threshold was re-checked.
    ///
    /// # Panics
    ///
    /// When one was.
    #[track_caller]
    pub fn assert_nothing_rechecked(&self) {
        self.assert_none(
            ApprovalOperation::Recheck,
            "Expected no approval threshold to be re-checked, but %d re-check(s) were recorded.",
        );
    }

    #[track_caller]
    fn assert_confirmation(
        &self,
        operation: ApprovalOperation,
        subject: &ModelRef,
        person: Option<&ModelRef>,
        none: &str,
        none_by: &str,
    ) {
        assert!(
            self.matching(operation, subject, person) > 0,
            "{}",
            if person.is_none() { none } else { none_by }
        );
    }

    /// Asserts a confirmation about `subject` was requested (of `person` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_confirmation_requested(&self, subject: &ModelRef, person: Option<&ModelRef>) {
        self.assert_confirmation(
            ApprovalOperation::RequestConfirmation,
            subject,
            person,
            "Expected a confirmation about the subject to be requested, but none was.",
            "Expected a confirmation about the subject to be requested of the given person, but none was.",
        );
    }

    /// Asserts no confirmation was requested.
    ///
    /// # Panics
    ///
    /// When one was.
    #[track_caller]
    pub fn assert_no_confirmations_requested(&self) {
        self.assert_none(
            ApprovalOperation::RequestConfirmation,
            "Expected no confirmation to be requested, but %d were recorded.",
        );
    }

    /// Asserts a confirmation about `subject` was confirmed (by `by` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_confirmed(&self, subject: &ModelRef, by: Option<&ModelRef>) {
        self.assert_confirmation(
            ApprovalOperation::Confirm,
            subject,
            by,
            "Expected a confirmation about the subject to be confirmed, but none was.",
            "Expected a confirmation about the subject to be confirmed by the given person, but none was.",
        );
    }

    /// Asserts nothing was confirmed.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_confirmed(&self) {
        self.assert_none(
            ApprovalOperation::Confirm,
            "Expected nothing to be confirmed, but %d confirmation(s) were recorded.",
        );
    }

    /// Asserts a confirmation about `subject` was declined (by `by` when given).
    ///
    /// # Panics
    ///
    /// When none was.
    #[track_caller]
    pub fn assert_declined(&self, subject: &ModelRef, by: Option<&ModelRef>) {
        self.assert_confirmation(
            ApprovalOperation::Decline,
            subject,
            by,
            "Expected a confirmation about the subject to be declined, but none was.",
            "Expected a confirmation about the subject to be declined by the given person, but none was.",
        );
    }

    /// Asserts nothing was declined.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_declined(&self) {
        self.assert_none(
            ApprovalOperation::Decline,
            "Expected nothing to be declined, but %d decline(s) were recorded.",
        );
    }

    /// Asserts a confirmation expiry sweep ran and, with `count`, lapsed exactly that many.
    ///
    /// # Panics
    ///
    /// When none ran, or the count differs.
    #[track_caller]
    pub fn assert_confirmations_expired(&self, count: Option<u64>) {
        let sweeps = self.sweeps(ApprovalOperation::ExpireConfirmations, None);
        assert!(
            !sweeps.is_empty(),
            "Expected a confirmation expiry sweep to run, but none did."
        );
        if let Some(count) = count {
            assert_eq!(
                Self::lapsed(&sweeps),
                count,
                "Expected {count} confirmation(s) to be expired."
            );
        }
    }

    /// Asserts no confirmation sweep lapsed anything.
    ///
    /// # Panics
    ///
    /// When one did.
    #[track_caller]
    pub fn assert_no_confirmations_expired(&self) {
        let lapsed = Self::lapsed(&self.sweeps(ApprovalOperation::ExpireConfirmations, None));
        assert_eq!(lapsed, 0, "Expected no confirmation to be expired, but {lapsed} were.");
    }
}

fn decision(subject: &ModelRef, actor: &ModelRef, request: Option<i64>, reason: Option<&String>) -> OperationContext {
    OperationContext {
        subject: Some(subject.clone()),
        actor: Some(actor.clone()),
        request,
        reason: reason.cloned(),
        ..OperationContext::default()
    }
}

fn about(subject: &ModelRef, request: Option<i64>) -> OperationContext {
    OperationContext {
        subject: Some(subject.clone()),
        request,
        ..OperationContext::default()
    }
}

fn sweep(sweep: &data::Sweep) -> OperationContext {
    OperationContext {
        subject_type: sweep.subject_type.clone(),
        ..OperationContext::default()
    }
}

#[async_trait]
impl ApprovalsApi for ApprovalsFake {
    async fn approve(&self, input: data::Approve) -> Result<Approval, ApprovalsError> {
        let context = decision(&input.approvable, &input.actor, input.request, input.reason.as_ref());
        let result = self.inner.approve(input).await;
        self.record(ApprovalOperation::Approve, context, result, |value| {
            OperationResult::Approval(value.clone())
        })
    }

    async fn reject(&self, input: data::Reject) -> Result<Approval, ApprovalsError> {
        let context = decision(&input.approvable, &input.actor, input.request, input.reason.as_ref());
        let result = self.inner.reject(input).await;
        self.record(ApprovalOperation::Reject, context, result, |value| {
            OperationResult::Approval(value.clone())
        })
    }

    async fn ask(&self, input: data::Ask) -> Result<Approval, ApprovalsError> {
        let context = decision(&input.approvable, &input.actor, input.request, input.reason.as_ref());
        let result = self.inner.ask(input).await;
        self.record(ApprovalOperation::Ask, context, result, |value| {
            OperationResult::Approval(value.clone())
        })
    }

    async fn cancel(&self, input: data::Cancel) -> Result<Option<Approval>, ApprovalsError> {
        let context = decision(&input.approvable, &input.actor, input.request, input.reason.as_ref());
        let result = self.inner.cancel(input).await;
        self.record(ApprovalOperation::Cancel, context, result, |value| {
            OperationResult::Withdrawn(value.clone())
        })
    }

    async fn toggle(&self, input: data::Approve) -> Result<bool, ApprovalsError> {
        let context = decision(&input.approvable, &input.actor, input.request, input.reason.as_ref());
        let result = self.inner.toggle(input).await;
        self.record(ApprovalOperation::Toggle, context, result, |value| {
            OperationResult::Toggled(*value)
        })
    }

    async fn open_request(&self, input: data::OpenRequest) -> Result<ApprovalRequest, ApprovalsError> {
        let context = OperationContext {
            workflow: input.workflow.clone(),
            ..about(&input.subject, None)
        };
        let result = self.inner.open_request(input).await;
        self.record(ApprovalOperation::Open, context, result, |value| {
            OperationResult::Request(value.clone())
        })
    }

    async fn open_staged_request(&self, input: data::OpenStagedRequest) -> Result<ApprovalRequest, ApprovalsError> {
        let context = OperationContext {
            workflow: input.workflow.clone(),
            ..about(&input.subject, None)
        };
        let result = self.inner.open_staged_request(input).await;
        self.record(ApprovalOperation::Open, context, result, |value| {
            OperationResult::Request(value.clone())
        })
    }

    async fn open_workflow_request(&self, input: data::OpenWorkflowRequest) -> Result<ApprovalRequest, ApprovalsError> {
        let context = OperationContext {
            workflow: Some(input.workflow.clone()),
            ..about(&input.subject, None)
        };
        let result = self.inner.open_workflow_request(input).await;
        self.record(ApprovalOperation::Open, context, result, |value| {
            OperationResult::Request(value.clone())
        })
    }

    fn preset(&self, name: &str) -> Result<WorkflowPreset, ApprovalsError> {
        self.inner.preset(name)
    }

    async fn close(&self, input: data::Close) -> Result<u64, ApprovalsError> {
        let context = OperationContext {
            outcome: Some(input.outcome),
            ..about(&input.subject, input.request)
        };
        let result = self.inner.close(input).await;
        self.record(ApprovalOperation::Close, context, result, |value| {
            OperationResult::Count(*value)
        })
    }

    async fn replace_stage_approvers(
        &self,
        input: data::ReplaceStageApprovers,
    ) -> Result<ApprovalRequest, ApprovalsError> {
        let context = OperationContext {
            stage: Some(input.stage.clone()),
            ..about(&input.subject, input.request)
        };
        let result = self.inner.replace_stage_approvers(input).await;
        self.record(ApprovalOperation::Replace, context, result, |value| {
            OperationResult::Request(value.clone())
        })
    }

    async fn replace_flat_approvers(
        &self,
        input: data::ReplaceFlatApprovers,
    ) -> Result<ApprovalRequest, ApprovalsError> {
        let context = about(&input.subject, input.request);
        let result = self.inner.replace_flat_approvers(input).await;
        self.record(ApprovalOperation::Replace, context, result, |value| {
            OperationResult::Request(value.clone())
        })
    }

    async fn void_if_changed(&self, input: data::SubjectRounds) -> Result<u64, ApprovalsError> {
        let context = about(&input.subject, input.request);
        let result = self.inner.void_if_changed(input).await;
        self.record(ApprovalOperation::Void, context, result, |value| {
            OperationResult::Count(*value)
        })
    }

    async fn recheck_threshold(&self, input: data::Recheck) -> Result<Option<ThresholdVerdict>, ApprovalsError> {
        let context = OperationContext {
            outcome: input.close_as,
            ..about(&input.subject, input.request)
        };
        let result = self.inner.recheck_threshold(input).await;
        self.record(ApprovalOperation::Recheck, context, result, |value| {
            OperationResult::Verdict(value.clone())
        })
    }

    async fn is_approved_by(&self, approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError> {
        self.inner.is_approved_by(approvable, actor).await
    }

    async fn is_rejected_by(&self, approvable: &ModelRef, actor: &ModelRef) -> Result<bool, ApprovalsError> {
        self.inner.is_rejected_by(approvable, actor).await
    }

    async fn has_pending(&self, approvable: &ModelRef) -> Result<bool, ApprovalsError> {
        self.inner.has_pending(approvable).await
    }

    async fn approval_count(&self, approvable: &ModelRef) -> Result<u64, ApprovalsError> {
        self.inner.approval_count(approvable).await
    }

    async fn pending_approvals(&self, approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
        self.inner.pending_approvals(approvable).await
    }

    async fn approvals_of(&self, approvable: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
        self.inner.approvals_of(approvable).await
    }

    async fn approvals_by(&self, actor: &ModelRef) -> Result<Vec<Approval>, ApprovalsError> {
        self.inner.approvals_by(actor).await
    }

    async fn approval_for(&self, actor: &ModelRef, approvable: &ModelRef) -> Result<Option<Approval>, ApprovalsError> {
        self.inner.approval_for(actor, approvable).await
    }

    async fn status(&self, subject: &ModelRef) -> Result<ApprovalStatus, ApprovalsError> {
        self.inner.status(subject).await
    }

    async fn subject_changed(&self, subject: &ModelRef) -> Result<bool, ApprovalsError> {
        self.inner.subject_changed(subject).await
    }

    async fn progress(&self, subject: &ModelRef) -> Result<Option<ApprovalProgress>, ApprovalsError> {
        self.inner.progress(subject).await
    }

    async fn current_stage(&self, subject: &ModelRef) -> Result<Option<ApprovalRequestStage>, ApprovalsError> {
        self.inner.current_stage(subject).await
    }

    async fn requests_of(&self, subject: &ModelRef) -> Result<Vec<ApprovalRequest>, ApprovalsError> {
        self.inner.requests_of(subject).await
    }

    async fn delegate(&self, input: data::Delegate) -> Result<ApprovalDelegation, ApprovalsError> {
        let context = OperationContext {
            actor: Some(input.delegator.clone()),
            delegate: Some(input.delegate.clone()),
            scope: input.scope.clone(),
            ..OperationContext::default()
        };
        let result = self.inner.delegate(input).await;
        self.record(ApprovalOperation::Delegate, context, result, |value| {
            OperationResult::Delegation(value.clone())
        })
    }

    async fn revoke_delegations(
        &self,
        delegator: &ModelRef,
        delegate: Option<&ModelRef>,
    ) -> Result<u64, ApprovalsError> {
        let context = OperationContext {
            actor: Some(delegator.clone()),
            delegate: delegate.cloned(),
            ..OperationContext::default()
        };
        let result = self.inner.revoke_delegations(delegator, delegate).await;
        self.record(ApprovalOperation::Revoke, context, result, |value| {
            OperationResult::Count(*value)
        })
    }

    async fn active_delegations(
        &self,
        delegator: &ModelRef,
        at: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
        self.inner.active_delegations(delegator, at, scope).await
    }

    async fn delegations_of(&self, delegator: &ModelRef) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
        self.inner.delegations_of(delegator).await
    }

    async fn delegation_for(
        &self,
        delegate: &ModelRef,
        at: Option<Timestamp>,
        scope: Option<&ModelRef>,
    ) -> Result<Option<ApprovalDelegation>, ApprovalsError> {
        self.inner.delegation_for(delegate, at, scope).await
    }

    async fn expire(&self, input: data::Sweep) -> Result<u64, ApprovalsError> {
        let context = sweep(&input);
        let result = self.inner.expire(input).await;
        self.record(ApprovalOperation::Expire, context, result, |value| {
            OperationResult::Count(*value)
        })
    }

    async fn request_confirmation(
        &self,
        input: data::RequestConfirmation,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        let context = OperationContext {
            actor: Some(input.person.clone()),
            ..about(&input.subject, None)
        };
        let result = self.inner.request_confirmation(input).await;
        self.record(ApprovalOperation::RequestConfirmation, context, result, |value| {
            OperationResult::Confirmation(value.clone())
        })
    }

    async fn confirm(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        hash: &str,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        let context = decision(&confirmation.subject(), person, None, None);
        let result = self.inner.confirm(confirmation, person, hash).await;
        self.record(ApprovalOperation::Confirm, context, result, |value| {
            OperationResult::Confirmation(value.clone())
        })
    }

    async fn decline(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        reason: Option<String>,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        let context = decision(&confirmation.subject(), person, None, reason.as_ref());
        let result = self.inner.decline(confirmation, person, reason).await;
        self.record(ApprovalOperation::Decline, context, result, |value| {
            OperationResult::Confirmation(value.clone())
        })
    }

    async fn pending_confirmations_for(&self, person: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError> {
        self.inner.pending_confirmations_for(person).await
    }

    async fn confirmations_for(&self, subject: &ModelRef) -> Result<Vec<ApprovalConfirmation>, ApprovalsError> {
        self.inner.confirmations_for(subject).await
    }

    async fn expire_confirmations(&self, input: data::Sweep) -> Result<u64, ApprovalsError> {
        let context = sweep(&input);
        let result = self.inner.expire_confirmations(input).await;
        self.record(ApprovalOperation::ExpireConfirmations, context, result, |value| {
            OperationResult::Count(*value)
        })
    }
}

/// Whether the recorded reference names `wanted`: the same kind and the same key in any spelling
/// the real API accepts (`"5"` is `5`, a ULID in either case), as the real API compares them.
fn names(recorded: Option<&ModelRef>, wanted: &ModelRef) -> bool {
    recorded
        .is_some_and(|recorded| recorded.kind == wanted.kind && crate::support::keys::same(&recorded.id, &wanted.id))
}
