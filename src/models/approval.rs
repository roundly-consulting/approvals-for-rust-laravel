use laravel::db::{self, Condition};
use laravel::model::{Changes, Draft, Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::support::keys::{self, HostKey, key_of, reference};
use crate::support::{scope, time};

/// One decision (`approvals`): who decided (the actor), on what (the approvable), in which slot
/// (standalone, a request, or a request's stage), and its status.
///
/// Soft-deleted like the PHP twin's: [`trash`](Self::trash) stamps `deleted_at` and frees the
/// decision's slot, and every package read leaves trashed rows out ([`Approval::kept`]).
#[model(hooks, table = "approvals", morph = "approval")]
pub struct Approval {
    /// The key.
    pub id: i64,
    /// The actor's morph type: whose authority the decision counts as.
    pub actor_type: String,
    /// The actor's key.
    pub actor_id: HostKey,
    /// The approvable's morph type.
    pub approvable_type: String,
    /// The approvable's key.
    pub approvable_id: HostKey,
    /// Its status.
    #[default]
    pub status: ApprovalStatus,
    /// Its reason.
    pub reason: Option<String>,
    /// The round's morph type (`approval_request`).
    pub approval_request_type: Option<String>,
    /// The round it counts towards.
    pub approval_request_id: Option<i64>,
    /// The slot key (`''`, `r{request}`, `r{request}:s{stage}`), kept in step on every write.
    #[default]
    pub decision_scope: String,
    /// True while it is the actor's live decision in its slot, `None` otherwise.
    pub live: Option<bool>,
    /// When it was decided (or withdrawn, or lapsed).
    pub decided_at: Option<Timestamp>,
    /// When it stops counting.
    pub expires_at: Option<Timestamp>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
    /// Trashed.
    pub deleted_at: Option<Timestamp>,
    /// Who physically decided (a delegate), when not the actor: morph type.
    pub decided_by_type: Option<String>,
    /// Who physically decided: key.
    pub decided_by_id: Option<HostKey>,
    /// The weight it carries towards a quorum/weighted threshold.
    #[default]
    pub weight: i64,
    /// The stage it counts towards.
    pub approval_request_stage_id: Option<i64>,
    /// The subject's fingerprint when it was decided.
    pub subject_fingerprint: Option<String>,
}

impl Approval {
    /// Rows not trashed.
    #[must_use]
    pub fn kept() -> Condition {
        Self::deleted_at.is_null()
    }

    /// Live decisions: pending, approved or rejected, not withdrawn, superseded, lapsed or trashed.
    #[must_use]
    pub fn live_decisions() -> Condition {
        Self::live.eq(Some(true))
    }

    /// Decisions in force at `at`: no expiry, or one not passed yet.
    #[must_use]
    pub fn in_force_at(at: Timestamp) -> Condition {
        Self::expires_at.is_null() | Self::expires_at.gt(Some(at))
    }

    /// Decisions in force now.
    #[must_use]
    pub fn in_force() -> Condition {
        Self::in_force_at(time::now())
    }

    /// Decisions with an expiry at or before `at`.
    #[must_use]
    pub fn expiring_before(at: Timestamp) -> Condition {
        Self::expires_at.is_not_null() & Self::expires_at.le(Some(at))
    }

    /// Decisions with this status.
    #[must_use]
    pub fn with_status(status: ApprovalStatus) -> Condition {
        Self::status.eq(status)
    }

    /// Decisions whose actor is `actor`.
    #[must_use]
    pub fn by_actor(actor: &ModelRef) -> Condition {
        key_of(actor).map_or_else(
            |_| db::any(Vec::<Condition>::new()),
            |id| Self::actor_type.eq(actor.kind.as_str()) & Self::actor_id.eq(id),
        )
    }

    /// Decisions a delegate made: `decided_by` is `model`.
    #[must_use]
    pub fn decided_by(model: &ModelRef) -> Condition {
        key_of(model).map_or_else(
            |_| db::any(Vec::<Condition>::new()),
            |id| Self::decided_by_type.eq(Some(model.kind.clone())) & Self::decided_by_id.eq(Some(id)),
        )
    }

    /// Decisions on `approvable`.
    #[must_use]
    pub fn on(approvable: &ModelRef) -> Condition {
        key_of(approvable).map_or_else(
            |_| db::any(Vec::<Condition>::new()),
            |id| Self::approvable_type.eq(approvable.kind.as_str()) & Self::approvable_id.eq(id),
        )
    }

    /// The actor.
    #[must_use]
    pub fn actor(&self) -> ModelRef {
        reference(&self.actor_type, self.actor_id)
    }

    /// The approvable.
    #[must_use]
    pub fn approvable(&self) -> ModelRef {
        reference(&self.approvable_type, self.approvable_id)
    }

    /// The delegate who physically decided, when it wasn't the actor.
    #[must_use]
    pub fn decider(&self) -> Option<ModelRef> {
        match (&self.decided_by_type, self.decided_by_id) {
            (Some(kind), Some(id)) => Some(reference(kind, id)),
            _ => None,
        }
    }

    /// Whether a delegate made it on the actor's behalf.
    #[must_use]
    pub fn was_delegated(&self) -> bool {
        self.decider().is_some()
    }

    /// Whether it is trashed.
    #[must_use]
    pub fn trashed(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// Whether it is still in force at `at`.
    #[must_use]
    pub fn is_in_force_at(&self, at: Timestamp) -> bool {
        self.expires_at.is_none_or(|expires| expires > at)
    }

    /// Whether it is still in force now.
    #[must_use]
    pub fn is_in_force(&self) -> bool {
        self.is_in_force_at(time::now())
    }

    fn check(&self, to: ApprovalStatus) -> Result<(), ApprovalsError> {
        if self.status.can_transition_to(to) {
            Ok(())
        } else {
            Err(ApprovalsError::InvalidStatusTransition { from: self.status, to })
        }
    }

    /// Approves it, valid until `expires_at` (for good when `None`). Only a pending decision (an
    /// ask) can be approved; the approval records its own reason (`None` clears the ask's).
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::InvalidStatusTransition`], or a database error.
    pub async fn approve(
        &mut self,
        reason: Option<String>,
        expires_at: Option<Timestamp>,
    ) -> Result<(), ApprovalsError> {
        self.check(ApprovalStatus::Approved)?;
        update!(self {
            status: ApprovalStatus::Approved,
            reason: reason,
            decided_at: Some(time::now()),
            expires_at: expires_at.map(time::second),
        })
        .await?;
        Ok(())
    }

    /// Rejects it. A rejection stands until withdrawn or superseded, so an ask's reply-by
    /// deadline is dropped.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::InvalidStatusTransition`], or a database error.
    pub async fn reject(&mut self, reason: Option<String>) -> Result<(), ApprovalsError> {
        self.check(ApprovalStatus::Rejected)?;
        update!(self {
            status: ApprovalStatus::Rejected,
            reason: reason,
            decided_at: Some(time::now()),
            expires_at: None,
        })
        .await?;
        Ok(())
    }

    /// Withdraws it (a withdrawal, a superseded decision, or an ask retired with its round).
    /// `None` keeps the decision's reason.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::InvalidStatusTransition`], or a database error.
    pub async fn cancel(&mut self, reason: Option<String>) -> Result<(), ApprovalsError> {
        self.check(ApprovalStatus::Cancelled)?;
        let reason = reason.or_else(|| self.reason.clone());
        update!(self {
            status: ApprovalStatus::Cancelled,
            reason: reason,
            decided_at: Some(time::now()),
        })
        .await?;
        Ok(())
    }

    /// Lapses it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::InvalidStatusTransition`], or a database error.
    pub async fn mark_expired(&mut self) -> Result<(), ApprovalsError> {
        self.check(ApprovalStatus::Expired)?;
        update!(self {
            status: ApprovalStatus::Expired,
            decided_at: Some(time::now()),
        })
        .await?;
        Ok(())
    }

    /// Lapses it only while it is still `from` and live, with one conditional update: a decision
    /// a concurrent writer changed or lapsed since it was read is left alone. Whether it did.
    pub(crate) async fn claim_expired(&mut self, from: ApprovalStatus) -> Result<bool, ApprovalsError> {
        self.check(ApprovalStatus::Expired)?;
        let claimed = update!(Approval::query()
            .filter(Approval::id.eq(self.id))
            .filter(Approval::kept())
            .filter(Approval::status.eq(from)) {
            status: ApprovalStatus::Expired,
            decided_at: Some(time::now()),
        })
        .await?;
        if claimed == 1 {
            self.refresh().await?;
        }
        Ok(claimed == 1)
    }

    /// Soft-deletes it, freeing its slot.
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

    /// Restores a trashed decision (live again when its status is).
    ///
    /// # Errors
    ///
    /// A database error, such as the unique slot index when the actor holds another live
    /// decision in the slot by now.
    pub async fn restore(&mut self) -> Result<(), ApprovalsError> {
        update!(self { deleted_at: None }).await?;
        Ok(())
    }

    fn slot(status: ApprovalStatus, trashed: bool) -> Option<bool> {
        (status.is_live() && !trashed).then_some(true)
    }
}

// `Hooks` declares its methods async. Whoever writes the row (the actions, a factory, host
// code), the slot key and the live flag follow it, so the unique index always sees the truth.
#[allow(clippy::unused_async_trait_impl)]
impl laravel::model::Hooks for Approval {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        let request = draft.get(Self::approval_request_id).copied().flatten();
        let stage = draft.get(Self::approval_request_stage_id).copied().flatten();
        // An unset status takes the column default (approved) on insert.
        let status = draft.get(Self::status).copied().unwrap_or(ApprovalStatus::Approved);
        let trashed = draft.get(Self::deleted_at).is_some_and(Option::is_some);
        draft.set(Self::decision_scope, scope::key(request, stage));
        draft.set(Self::live, Self::slot(status, trashed));
        Ok(())
    }

    async fn updating(&mut self, _changes: &Changes<Self>) -> laravel::Result<()> {
        self.decision_scope = scope::key(self.approval_request_id, self.approval_request_stage_id);
        self.live = Self::slot(self.status, self.trashed());
        Ok(())
    }
}

/// Builds decisions: a standalone approval by a random actor.
#[factory(Approval)]
pub struct ApprovalFactory;

impl ApprovalFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Approval> {
        create!(Approval {
            actor_type: "user",
            actor_id: keys::random(fake),
            approvable_type: "post",
            approvable_id: keys::random(fake),
            status: ApprovalStatus::Approved,
            decided_at: Some(time::now()),
            weight: 1,
        })
    }
}
