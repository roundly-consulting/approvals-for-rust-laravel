use laravel::db::{Builder, Condition};
use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::data::{ApprovalProgress, DecisionTally, NamedApprover};
use crate::enums::{ApprovalRule, ApprovalStatus};
use crate::error::ApprovalsError;
use crate::events::{
    ApprovalCancelled, ApprovalRequestResolved, ApprovalStageCleared, ApprovalStageOpened, ApprovalStatusChanged,
    StatusSubject,
};
use crate::models::{Approval, ApprovalRequestStage};
use crate::support::keys::{self, HostKey, key_of, reference};
use crate::support::{rules, time};

/// A multi-approver round on a subject (`approval_requests`): its rule, the approvers it names
/// (a flat round) or its stages (a staged one), and its outcome. Soft-deleted like the PHP
/// twin's.
#[model(table = "approval_requests", morph = "approval_request")]
pub struct ApprovalRequest {
    /// The key.
    pub id: i64,
    /// The subject's morph type.
    pub subject_type: Option<String>,
    /// The subject's key.
    pub subject_id: Option<HostKey>,
    /// How a flat round resolves (a staged round's stages carry their own).
    pub rule: ApprovalRule,
    /// The quorum/weighted threshold.
    pub quorum: Option<i64>,
    /// The approvals it needs.
    pub required_approvers: Option<i64>,
    /// The named approvers, `[{type, id, weight}]`; `None` lets anyone decide.
    pub approvers: Option<Value>,
    /// Its status: pending while open.
    #[default]
    pub status: ApprovalStatus,
    /// When it closed.
    pub resolved_at: Option<Timestamp>,
    /// Its deadline.
    pub expires_at: Option<Timestamp>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
    /// Trashed.
    pub deleted_at: Option<Timestamp>,
    /// Whether it is staged.
    #[default]
    pub staged: bool,
    /// Whether a rejected stage rejects the round.
    #[default]
    pub reject_on_stage_rejection: bool,
    /// The workflow preset it was opened from.
    pub workflow: Option<String>,
    /// The actors its opener excluded, `[{type, id}]`.
    pub excluded_approvers: Option<Value>,
    /// The subject's fingerprint when it opened.
    pub subject_fingerprint: Option<String>,
}

impl ApprovalRequest {
    /// Rows not trashed.
    #[must_use]
    pub fn kept() -> Condition {
        Self::deleted_at.is_null()
    }

    /// Open rounds.
    #[must_use]
    pub fn open() -> Condition {
        Self::status.eq(ApprovalStatus::Pending)
    }

    /// Rounds of `subject`.
    #[must_use]
    pub fn of(subject: &ModelRef) -> Condition {
        key_of(subject).map_or_else(
            |_| laravel::db::any(Vec::<Condition>::new()),
            |id| Self::subject_type.eq(Some(subject.kind.clone())) & Self::subject_id.eq(Some(id)),
        )
    }

    /// The subject.
    #[must_use]
    pub fn subject(&self) -> Option<ModelRef> {
        match (&self.subject_type, self.subject_id) {
            (Some(kind), Some(id)) => Some(reference(kind, id)),
            _ => None,
        }
    }

    /// Whether `subject` is this round's subject.
    #[must_use]
    pub fn belongs_to(&self, subject: &ModelRef) -> bool {
        self.subject_type.as_deref() == Some(subject.kind.as_str())
            && self.subject_id.is_some_and(|id| keys::is_stored(id, &subject.id))
    }

    /// The approvers a flat round names; empty when anyone may decide. A staged round names its
    /// approvers per stage.
    #[must_use]
    pub fn named_approvers(&self) -> Vec<NamedApprover> {
        NamedApprover::list_from(self.approvers.as_ref())
    }

    /// The actors the round's opener excluded (those the exclusion resolver names come on top).
    #[must_use]
    pub fn excluded(&self) -> Vec<NamedApprover> {
        NamedApprover::list_from(self.excluded_approvers.as_ref())
    }

    /// The fingerprint stored when the round opened.
    #[must_use]
    pub fn opened_with_fingerprint(&self) -> Option<&str> {
        self.subject_fingerprint.as_deref()
    }

    /// The approvers who may decide now: the open stage's on a staged round, the round's own on
    /// a flat one. Empty means anyone may decide.
    #[must_use]
    pub fn approvers_for(&self, stage: Option<&ApprovalRequestStage>) -> Vec<NamedApprover> {
        match stage {
            Some(stage) => stage.named_approvers(),
            None if self.staged => Vec::new(),
            None => self.named_approvers(),
        }
    }

    /// Whether the round (or its open stage) names `model`.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn has_named_approver(&self, model: &ModelRef) -> Result<bool, ApprovalsError> {
        let stage = self.current_stage().await?;
        Ok(NamedApprover::list_includes(&self.approvers_for(stage.as_ref()), model))
    }

    /// The decisions recorded in the round.
    pub fn decisions(&self) -> Builder<Approval> {
        Approval::query()
            .filter(Approval::approval_request_id.eq(Some(self.id)))
            .filter(Approval::kept())
    }

    /// Its stages, in order.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn stages(&self) -> Result<Vec<ApprovalRequestStage>, ApprovalsError> {
        Ok(ApprovalRequestStage::query()
            .filter(ApprovalRequestStage::approval_request_id.eq(self.id))
            .filter(ApprovalRequestStage::kept())
            .order_by(ApprovalRequestStage::position.asc())
            .order_by(ApprovalRequestStage::id.asc())
            .get()
            .await?)
    }

    async fn first_pending_stage(&self) -> Result<Option<ApprovalRequestStage>, ApprovalsError> {
        Ok(ApprovalRequestStage::query()
            .filter(ApprovalRequestStage::approval_request_id.eq(self.id))
            .filter(ApprovalRequestStage::kept())
            .filter(ApprovalRequestStage::status.eq(ApprovalStatus::Pending))
            .order_by(ApprovalRequestStage::position.asc())
            .order_by(ApprovalRequestStage::id.asc())
            .first()
            .await?)
    }

    /// The stage open for decisions, on a pending staged round within its expiry.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn current_stage(&self) -> Result<Option<ApprovalRequestStage>, ApprovalsError> {
        if !self.staged || self.status != ApprovalStatus::Pending || self.is_overdue() {
            return Ok(None);
        }
        self.first_pending_stage().await
    }

    /// Whether it is pending but past its expiry at `at`: it takes no more decisions.
    #[must_use]
    pub fn is_overdue_at(&self, at: Timestamp) -> bool {
        self.status == ApprovalStatus::Pending && self.expires_at.is_some_and(|expires| expires <= at)
    }

    /// Whether it is pending but past its expiry now.
    #[must_use]
    pub fn is_overdue(&self) -> bool {
        self.is_overdue_at(time::now())
    }

    /// The status as it reads now: expired once overdue, before the sweep lapses it.
    #[must_use]
    pub fn reported_status(&self) -> ApprovalStatus {
        if self.is_overdue() {
            ApprovalStatus::Expired
        } else {
            self.status
        }
    }

    /// Evaluates the rule against the decisions and closes the round when it is decided.
    /// Idempotent: a closed round is left as it is, an overdue one closes as expired.
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn resolve(&mut self) -> Result<(), ApprovalsError> {
        if self.status.is_final() {
            return Ok(());
        }
        // Under the round's row lock, which every decision write takes too: the tally and the
        // close (or a stage's settle) see no decision written or withdrawn in between.
        let id = self.id;
        let resolved = Box::pin(crate::actions::shared::transaction(async || {
            let Some(mut locked) = ApprovalRequest::query()
                .filter(ApprovalRequest::id.eq(id))
                .lock_for_update()
                .first()
                .await?
            else {
                return Ok(None);
            };
            locked.resolve_locked().await?;
            Ok(Some(locked))
        }))
        .await?;
        if let Some(resolved) = resolved {
            *self = resolved;
        }
        Ok(())
    }

    async fn resolve_locked(&mut self) -> Result<(), ApprovalsError> {
        if self.status.is_final() {
            return Ok(());
        }
        if self.is_overdue() {
            self.finalize(ApprovalStatus::Expired).await?;
            return Ok(());
        }
        if self.staged {
            self.resolve_staged().await
        } else {
            if let Some(outcome) = self.flat_outcome().await? {
                self.finalize(outcome).await?;
            }
            Ok(())
        }
    }

    async fn resolve_staged(&mut self) -> Result<(), ApprovalsError> {
        for mut stage in self.stages().await? {
            if stage.status.is_final() {
                continue;
            }
            stage.mark_opened().await?;
            let Some(outcome) = self.stage_outcome(&stage).await? else {
                // The earliest unresolved stage is the gate: stop here.
                return Ok(());
            };
            // A concurrent resolution settled this stage first; it carries on from here.
            if !stage.settle(outcome).await? {
                return Ok(());
            }
            // The stage takes no more decisions, so nobody is waiting on its asks.
            retire_outstanding_asks(stage.decisions()).await?;
            if outcome == ApprovalStatus::Rejected && self.reject_on_stage_rejection {
                self.finalize(ApprovalStatus::Rejected).await?;
                return Ok(());
            }
            if outcome == ApprovalStatus::Approved {
                ApprovalStageCleared { stage: stage.clone() }.dispatch().await?;
            }
            if let Some(mut next) = self.first_pending_stage().await? {
                next.mark_opened().await?;
                ApprovalStageOpened { stage: next }.dispatch().await?;
            }
        }
        // Every stage settled without an early rejection: approved when one cleared.
        let cleared = ApprovalRequestStage::query()
            .filter(ApprovalRequestStage::approval_request_id.eq(self.id))
            .filter(ApprovalRequestStage::kept())
            .filter(ApprovalRequestStage::status.eq(ApprovalStatus::Approved))
            .exists()
            .await?;
        self.finalize(if cleared {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        })
        .await?;
        Ok(())
    }

    /// The outcome the stage's rule reaches on its decisions as they stand.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn stage_outcome(&self, stage: &ApprovalRequestStage) -> Result<Option<ApprovalStatus>, ApprovalsError> {
        Ok(rules::evaluate(stage.rule, &stage_tally(stage).await?))
    }

    /// The outcome a flat round's rule reaches on its decisions as they stand.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn flat_outcome(&self) -> Result<Option<ApprovalStatus>, ApprovalsError> {
        Ok(rules::evaluate(self.rule, &self.flat_tally().await?))
    }

    async fn flat_tally(&self) -> Result<DecisionTally, ApprovalsError> {
        Ok(tally(
            &self.decisions().get().await?,
            self.rule,
            self.required_approvers.unwrap_or(0),
            self.quorum,
            &self.named_approvers(),
        ))
    }

    /// Lapses the round when it is overdue (it closes as expired).
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn lapse_if_overdue(&mut self) -> Result<bool, ApprovalsError> {
        self.lapse_if_overdue_at(time::now()).await
    }

    /// Lapses the round when it is overdue at `at`.
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn lapse_if_overdue_at(&mut self, at: Timestamp) -> Result<bool, ApprovalsError> {
        if !self.is_overdue_at(at) {
            return Ok(false);
        }
        self.finalize(ApprovalStatus::Expired).await
    }

    /// Closes the round from outside, as cancelled or expired (an overdue one as expired). A
    /// closed round is left as it is.
    pub(crate) async fn close(&mut self, outcome: ApprovalStatus) -> Result<bool, ApprovalsError> {
        if !matches!(outcome, ApprovalStatus::Cancelled | ApprovalStatus::Expired) {
            return Err(ApprovalsError::NotAClosingOutcome(outcome));
        }
        let outcome = if self.is_overdue() {
            ApprovalStatus::Expired
        } else {
            outcome
        };
        self.finalize(outcome).await
    }

    async fn finalize(&mut self, outcome: ApprovalStatus) -> Result<bool, ApprovalsError> {
        if !self.claim_final(outcome).await? {
            return Ok(false);
        }
        self.announce_final().await?;
        Ok(true)
    }

    /// Moves the round from pending to `outcome` with one conditional update and reads it back:
    /// of two writers closing it at once, exactly one does.
    pub(crate) async fn claim_final(&mut self, outcome: ApprovalStatus) -> Result<bool, ApprovalsError> {
        let claimed = update!(ApprovalRequest::query()
            .filter(ApprovalRequest::id.eq(self.id))
            .filter(ApprovalRequest::kept())
            .filter(ApprovalRequest::status.eq(ApprovalStatus::Pending)) {
            status: outcome,
            resolved_at: Some(time::now()),
        })
        .await?;
        self.refresh().await?;
        Ok(claimed == 1)
    }

    /// Announces a round [`claim_final`](Self::claim_final) closed: its outstanding asks are
    /// retired, then `ApprovalRequestResolved` and `ApprovalStatusChanged` (pending → status).
    pub(crate) async fn announce_final(&self) -> Result<(), ApprovalsError> {
        retire_outstanding_asks(self.decisions()).await?;
        ApprovalRequestResolved { request: self.clone() }.dispatch().await?;
        ApprovalStatusChanged {
            subject: StatusSubject::Request(self.clone()),
            from: ApprovalStatus::Pending,
            to: self.status,
            actor: None,
        }
        .dispatch()
        .await?;
        Ok(())
    }

    /// How far the round has progressed.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn progress(&self) -> Result<ApprovalProgress, ApprovalsError> {
        if self.staged {
            return self.staged_progress().await;
        }
        let tally = self.flat_tally().await?;
        let weighted = self.rule.is_weighted();
        Ok(ApprovalProgress {
            status: self.reported_status(),
            approved: if weighted {
                tally.approved_weight
            } else {
                tally.approved_count
            },
            rejected: if weighted {
                tally.rejected_weight
            } else {
                tally.rejected_count
            },
            required: self.required_approvers.unwrap_or(0),
            threshold: self.quorum,
            current_stage: None,
            total_stages: 0,
            cleared_stages: 0,
        })
    }

    async fn staged_progress(&self) -> Result<ApprovalProgress, ApprovalsError> {
        let stages = self.stages().await?;
        let cleared = stages
            .iter()
            .filter(|stage| stage.status == ApprovalStatus::Approved)
            .count();
        let current = self.current_stage().await?;
        let mut progress = ApprovalProgress {
            status: self.reported_status(),
            approved: 0,
            rejected: 0,
            required: 0,
            threshold: None,
            current_stage: current.as_ref().map(|stage| stage.position),
            total_stages: i64::try_from(stages.len()).unwrap_or(i64::MAX),
            cleared_stages: i64::try_from(cleared).unwrap_or(i64::MAX),
        };
        if let Some(current) = &current {
            let tally = stage_tally(current).await?;
            let weighted = current.rule.is_weighted();
            progress.approved = if weighted {
                tally.approved_weight
            } else {
                tally.approved_count
            };
            progress.rejected = if weighted {
                tally.rejected_weight
            } else {
                tally.rejected_count
            };
            progress.required = current.required_approvers.unwrap_or(0);
            progress.threshold = current.quorum;
        }
        Ok(progress)
    }

    /// Soft-deletes it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn trash(&mut self) -> Result<(), ApprovalsError> {
        update!(self {
            deleted_at: Some(time::now())
        })
        .await?;
        Ok(())
    }

    /// Restores it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn restore(&mut self) -> Result<(), ApprovalsError> {
        update!(self { deleted_at: None }).await?;
        Ok(())
    }
}

async fn stage_tally(stage: &ApprovalRequestStage) -> Result<DecisionTally, ApprovalsError> {
    Ok(tally(
        &stage.decisions().get().await?,
        stage.rule,
        stage.required_approvers.unwrap_or(0),
        stage.quorum,
        &stage.named_approvers(),
    ))
}

/// Tallies a decision set: approvals and rejections by headcount and by weight, and who is still
/// to decide.
///
/// With named approvers, the outstanding ones are those without a decision, and the weight they
/// could still add is what each carried when the round opened. Without names only a headcount is
/// known; each outstanding slot weighs 1, except under the Weighted rule, where it can't be known.
#[must_use]
pub fn tally(
    decisions: &[Approval],
    rule: ApprovalRule,
    required: i64,
    quorum: Option<i64>,
    named: &[NamedApprover],
) -> DecisionTally {
    let now = time::now();
    // A decision past its expiry stops counting at once, before the sweep lapses it.
    let decided: Vec<&Approval> = decisions
        .iter()
        .filter(|decision| decision.status.is_decided() && decision.is_in_force_at(now))
        .collect();
    let count = |status: ApprovalStatus| {
        i64::try_from(decided.iter().filter(|decision| decision.status == status).count()).unwrap_or(i64::MAX)
    };
    let weight = |status: ApprovalStatus| -> i64 {
        decided
            .iter()
            .filter(|decision| decision.status == status)
            .map(|decision| decision.weight)
            .fold(0_i64, i64::saturating_add)
    };
    let (outstanding_count, outstanding_weight) = if named.is_empty() {
        let count = required
            .saturating_sub(i64::try_from(decided.len()).unwrap_or(i64::MAX))
            .max(0);
        (count, (rule != ApprovalRule::Weighted).then_some(count))
    } else {
        let outstanding: Vec<&NamedApprover> = named
            .iter()
            .filter(|approver| !decided.iter().any(|decision| approver.is_actor_of(decision)))
            .collect();
        (
            i64::try_from(outstanding.len()).unwrap_or(i64::MAX),
            Some(
                outstanding
                    .iter()
                    .map(|approver| approver.weight)
                    .fold(0_i64, i64::saturating_add),
            ),
        )
    };
    DecisionTally {
        approved_count: count(ApprovalStatus::Approved),
        rejected_count: count(ApprovalStatus::Rejected),
        approved_weight: weight(ApprovalStatus::Approved),
        rejected_weight: weight(ApprovalStatus::Rejected),
        required,
        quorum,
        outstanding_count,
        outstanding_weight,
    }
}

/// Withdraws the asks still outstanding in a round (or stage) that takes no more decisions,
/// announcing each (`ApprovalCancelled`, `ApprovalStatusChanged` pending → cancelled).
pub(crate) async fn retire_outstanding_asks(decisions: Builder<Approval>) -> Result<(), ApprovalsError> {
    let asks = decisions
        .filter(Approval::status.eq(ApprovalStatus::Pending))
        .filter(Approval::live_decisions())
        .order_by(Approval::id.asc())
        .get()
        .await?;
    for mut ask in asks {
        ask.cancel(None).await?;
        ApprovalCancelled { approval: ask.clone() }.dispatch().await?;
        ApprovalStatusChanged {
            subject: StatusSubject::Approval(ask),
            from: ApprovalStatus::Pending,
            to: ApprovalStatus::Cancelled,
            actor: None,
        }
        .dispatch()
        .await?;
    }
    Ok(())
}

/// Builds rounds: an open, unanimous flat round on a random subject.
#[factory(ApprovalRequest)]
pub struct ApprovalRequestFactory;

impl ApprovalRequestFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ApprovalRequest> {
        create!(ApprovalRequest {
            subject_type: Some("post".to_owned()),
            subject_id: Some(keys::random(fake)),
            rule: ApprovalRule::Unanimous,
            required_approvers: Some(1),
            status: ApprovalStatus::Pending,
        })
    }
}
