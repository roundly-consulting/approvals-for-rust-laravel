//! What the decision actions share (the PHP `ResolvesApproval`, `AuthorizesDecisions` and
//! `ReplacesApprovers` concerns): authorizing, finding the round and slot a decision lands in,
//! guarding the subject version, and writing into a slot.

use laravel::db;
use laravel::model::create;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::VoidChangedApprovalRequests;
use crate::config::ApprovalsConfig;
use crate::data::{NamedApprover, SubjectRounds};
use crate::enums::{ApprovalStatus, FingerprintMode};
use crate::error::ApprovalsError;
use crate::events::{ApprovalExpired, ApprovalStatusChanged, StatusSubject};
use crate::models::{Approval, ApprovalRequest, ApprovalRequestStage};
use crate::support::registry::HostModels;
use crate::support::{contracts, delegations, exclusions, fingerprint, keys, scope, time};

/// Where a decision lands: whose authority it counts as (`actor`), who physically made it when
/// a delegate did (`decided_by`), on what, and in which round and stage.
#[derive(Debug, Clone)]
pub(crate) struct DecisionTarget {
    pub(crate) actor: ModelRef,
    pub(crate) decided_by: Option<ModelRef>,
    pub(crate) approvable: ModelRef,
    pub(crate) request: Option<ApprovalRequest>,
    pub(crate) stage: Option<ApprovalRequestStage>,
}

impl DecisionTarget {
    /// The slot key.
    pub(crate) fn scope(&self) -> String {
        scope::key(
            self.request.as_ref().map(|request| request.id),
            self.stage.as_ref().map(|stage| stage.id),
        )
    }
}

/// The outcome of writing a decision.
#[derive(Debug)]
pub(crate) struct RecordedDecision {
    pub(crate) approval: Approval,
    pub(crate) from: ApprovalStatus,
    pub(crate) changed: bool,
    pub(crate) superseded: Option<(Approval, ApprovalStatus)>,
}

/// A package error as a framework error, unwrapping a framework error the package wrapped (so a
/// unique violation stays recognisable).
pub(crate) fn framework(error: ApprovalsError) -> laravel::Error {
    match error {
        ApprovalsError::Framework(inner) => inner,
        other => laravel::Error::from(other),
    }
}

/// The value a transaction committed. A deferred listener that fails after the commit
/// (`AfterCommitError`) doesn't undo the write, so the caller carries on with the value (and
/// resolves the round, dispatches its events) while the listener's error is reported. Treating it
/// as a failure would drop everything that follows the commit, and a retry would find the write
/// already done.
pub(crate) fn committed<T>(
    outcome: laravel::Result<()>,
    slot: &std::sync::Mutex<Option<T>>,
) -> Result<T, laravel::Error> {
    let take = || slot.lock().ok().and_then(|mut value| value.take());
    match outcome {
        Ok(()) => take().ok_or_else(|| laravel::Error::from(unreachable_round())),
        Err(error) if error.is::<db::AfterCommitError>() => match take() {
            Some(value) => {
                laravel::report(error);
                Ok(value)
            }
            None => Err(error),
        },
        Err(error) => Err(error),
    }
}

/// Keeps `value` for [`committed`].
pub(crate) fn keep<T>(slot: &std::sync::Mutex<Option<T>>, value: T) {
    if let Ok(mut kept) = slot.lock() {
        *kept = Some(value);
    }
}

/// Runs `work` in a transaction.
pub(crate) async fn transaction<T>(work: impl AsyncFnOnce() -> Result<T, ApprovalsError>) -> Result<T, ApprovalsError> {
    let slot = std::sync::Mutex::new(None);
    let outcome = db::transaction(async |_tx| {
        keep(&slot, work().await.map_err(framework)?);
        Ok(())
    })
    .await;
    committed(outcome, &slot).map_err(ApprovalsError::lift)
}

/// Runs `work` in a transaction, again (up to three attempts) when a concurrent writer took the
/// slot first: the unique live-decision index refused the insert.
pub(crate) async fn write_in_slot<T>(
    work: impl AsyncFnOnce() -> Result<T, ApprovalsError> + Clone,
) -> Result<T, ApprovalsError> {
    let mut attempt = 1;
    loop {
        let work = work.clone();
        let slot = std::sync::Mutex::new(None);
        let outcome = db::transaction(async |_tx| {
            keep(&slot, work().await.map_err(framework)?);
            Ok(())
        })
        .await;
        match committed(outcome, &slot) {
            Ok(value) => return Ok(value),
            Err(error) if attempt < 3 && db::is_unique_violation(&error) => attempt += 1,
            Err(error) => return Err(ApprovalsError::lift(error)),
        }
    }
}

/// Refuses an actor the decision gate refuses (only while `APPROVALS_AUTHORIZATION` is on).
pub(crate) async fn authorize(actor: &ModelRef, approvable: &ModelRef) -> Result<(), ApprovalsError> {
    if contracts::gate_enabled() && !contracts::gate_allows(actor, approvable).await? {
        return Err(ApprovalsError::NotAuthorized(actor.clone()));
    }
    Ok(())
}

/// Refuses a round that isn't `approvable`'s.
pub(crate) fn ensure_belongs(request: &ApprovalRequest, approvable: &ModelRef) -> Result<(), ApprovalsError> {
    if request.belongs_to(approvable) {
        Ok(())
    } else {
        Err(ApprovalsError::ForeignSubject {
            request: request.id,
            approvable: approvable.clone(),
        })
    }
}

/// The pinned round `id`, which must belong to `approvable`.
pub(crate) async fn pinned(id: i64, approvable: &ModelRef) -> Result<ApprovalRequest, ApprovalsError> {
    let request = ApprovalRequest::query()
        .filter(ApprovalRequest::kept())
        .find(id)
        .await?
        .ok_or_else(|| ApprovalsError::ForeignSubject {
            request: id,
            approvable: approvable.clone(),
        })?;
    ensure_belongs(&request, approvable)?;
    Ok(request)
}

/// The latest round of `subject`, open or not.
pub(crate) async fn latest_request(subject: &ModelRef) -> Result<Option<ApprovalRequest>, ApprovalsError> {
    Ok(ApprovalRequest::query()
        .filter(ApprovalRequest::of(subject))
        .filter(ApprovalRequest::kept())
        .order_by(ApprovalRequest::id.desc())
        .first()
        .await?)
}

/// The latest open round of `subject`.
pub(crate) async fn latest_open_request(subject: &ModelRef) -> Result<Option<ApprovalRequest>, ApprovalsError> {
    Ok(ApprovalRequest::query()
        .filter(ApprovalRequest::of(subject))
        .filter(ApprovalRequest::kept())
        .filter(ApprovalRequest::open())
        .order_by(ApprovalRequest::id.desc())
        .first()
        .await?)
}

/// The open rounds of `subject`, oldest first.
pub(crate) async fn open_requests(subject: &ModelRef) -> Result<Vec<ApprovalRequest>, ApprovalsError> {
    Ok(ApprovalRequest::query()
        .filter(ApprovalRequest::of(subject))
        .filter(ApprovalRequest::kept())
        .filter(ApprovalRequest::open())
        .order_by(ApprovalRequest::id.asc())
        .get()
        .await?)
}

/// The round a decision on `approvable` lands in: the pinned one (which must still be open), or
/// the latest open one within its expiry. `None` is a standalone decision; a subject whose
/// latest round is closed takes none.
pub(crate) async fn request_for(
    approvable: &ModelRef,
    pinned_id: Option<i64>,
) -> Result<Option<ApprovalRequest>, ApprovalsError> {
    if let Some(id) = pinned_id {
        let mut request = pinned(id, approvable).await?;
        request.lapse_if_overdue().await?;
        if request.status != ApprovalStatus::Pending {
            return Err(ApprovalsError::ClosedRequest {
                request: request.id,
                status: request.status,
            });
        }
        return Ok(Some(request));
    }
    let pending = ApprovalRequest::query()
        .filter(ApprovalRequest::of(approvable))
        .filter(ApprovalRequest::kept())
        .filter(ApprovalRequest::open())
        .order_by(ApprovalRequest::id.desc())
        .get()
        .await?;
    for mut candidate in pending {
        if !candidate.lapse_if_overdue().await? {
            return Ok(Some(candidate));
        }
    }
    if let Some(latest) = latest_request(approvable).await? {
        return Err(ApprovalsError::ClosedRequest {
            request: latest.id,
            status: latest.status,
        });
    }
    Ok(None)
}

/// Works out whose authority `actor`'s decision counts as: itself when it is a named approver
/// (or the round names none), else the named approver that delegated to it. `acts_for_others`
/// is off for an ask: asking someone never routes through a delegation.
pub(crate) async fn decision_target(
    models: &HostModels,
    actor: &ModelRef,
    approvable: &ModelRef,
    pinned_id: Option<i64>,
    acts_for_others: bool,
) -> Result<DecisionTarget, ApprovalsError> {
    keys::key_of(actor)?;
    keys::key_of(approvable)?;
    let request = request_for(approvable, pinned_id).await?;
    let stage = match &request {
        Some(request) if request.staged => request.current_stage().await?,
        _ => None,
    };
    let named = request
        .as_ref()
        .map_or_else(Vec::new, |request| request.approvers_for(stage.as_ref()));
    // An excluded actor decides nothing: not as itself, not as anyone's delegate.
    let excluded = exclusions::excluded_for(approvable, request.as_ref()).await?;
    if exclusions::is_excluded(&excluded, actor) {
        return Err(ApprovalsError::ExcludedActor(actor.clone()));
    }
    let target =
        |actor: ModelRef, decided_by: Option<ModelRef>, request: Option<ApprovalRequest>, stage| DecisionTarget {
            actor,
            decided_by,
            approvable: approvable.clone(),
            request,
            stage,
        };
    if request.is_none() || named.is_empty() {
        let (effective, decided_by) = if acts_for_others {
            effective_actor(models, actor, request.as_ref()).await?
        } else {
            (actor.clone(), None)
        };
        if decided_by.is_some() && exclusions::is_excluded(&excluded, &effective) {
            return Err(ApprovalsError::ExcludedPrincipal {
                actor: actor.clone(),
                principal: effective,
            });
        }
        return Ok(target(effective, decided_by, request, stage));
    }
    if NamedApprover::list_includes(&named, actor) {
        return Ok(target(actor.clone(), None, request, stage));
    }
    let Some(request) = request else {
        return Err(unreachable_round());
    };
    if acts_for_others {
        let mut excluded_principal: Option<ModelRef> = None;
        for delegation in delegations::to_in_round(actor, Some(&request)).await? {
            let delegator = delegation.delegator();
            if !NamedApprover::list_includes(&named, &delegator) || !models.exists(&delegator).await? {
                continue;
            }
            // A delegate standing in for an excluded approver as well as for another one
            // decides for the other.
            if exclusions::is_excluded(&excluded, &delegator) {
                excluded_principal.get_or_insert(delegator);
                continue;
            }
            return Ok(target(delegator, Some(actor.clone()), Some(request), stage));
        }
        if let Some(principal) = excluded_principal {
            return Err(ApprovalsError::ExcludedPrincipal {
                actor: actor.clone(),
                principal,
            });
        }
    }
    Err(not_an_approver(actor.clone(), &request, stage.as_ref()))
}

// `request` is `Some` past the early return above; this keeps the code free of a panic.
fn unreachable_round() -> ApprovalsError {
    ApprovalsError::InvalidConfiguration("An approval round went missing while its decision was resolved.".to_owned())
}

/// The "not a named approver" refusal.
pub(crate) fn not_an_approver(
    actor: ModelRef,
    request: &ApprovalRequest,
    stage: Option<&ApprovalRequestStage>,
) -> ApprovalsError {
    ApprovalsError::NotAnApprover {
        actor,
        request: request.id,
        stage: stage.map(|stage| (stage.position, stage.name.clone())),
    }
}

/// `actor`, or the delegator of the newest delegation to it counting in `request` (with `actor`
/// as the one who decided).
async fn effective_actor(
    models: &HostModels,
    actor: &ModelRef,
    request: Option<&ApprovalRequest>,
) -> Result<(ModelRef, Option<ModelRef>), ApprovalsError> {
    let Some(delegation) = delegations::to_in_round(actor, request).await?.into_iter().next() else {
        return Ok((actor.clone(), None));
    };
    let delegator = delegation.delegator();
    if !models.exists(&delegator).await? {
        return Ok((actor.clone(), None));
    }
    Ok((delegator, Some(actor.clone())))
}

/// The actor's live decision in the target's slot.
pub(crate) async fn live_in(target: &DecisionTarget) -> Result<Option<Approval>, ApprovalsError> {
    Ok(Approval::query()
        .filter(Approval::by_actor(&target.actor))
        .filter(Approval::on(&target.approvable))
        .filter(Approval::decision_scope.eq(target.scope()))
        .filter(Approval::live_decisions())
        .filter(Approval::kept())
        .order_by(Approval::id.desc())
        .first()
        .await?)
}

/// Lapses the actor's live decision in the slot when it is past its expiry, so a new one can
/// take its place: expired when it can expire, cancelled otherwise.
pub(crate) async fn lapse_overdue_decision(target: &DecisionTarget) -> Result<(), ApprovalsError> {
    let Some(mut live) = live_in(target).await? else {
        return Ok(());
    };
    if live.is_in_force() {
        return Ok(());
    }
    let from = live.status;
    if !from.can_transition_to(ApprovalStatus::Expired) {
        live.cancel(None).await?;
        status_changed(
            StatusSubject::Approval(live),
            from,
            ApprovalStatus::Cancelled,
            Some(target.actor.clone()),
        )
        .await?;
        return Ok(());
    }
    live.mark_expired().await?;
    ApprovalExpired { approval: live.clone() }.dispatch().await?;
    status_changed(
        StatusSubject::Approval(live),
        from,
        ApprovalStatus::Expired,
        Some(target.actor.clone()),
    )
    .await
}

/// Dispatches `ApprovalStatusChanged`.
pub(crate) async fn status_changed(
    subject: StatusSubject,
    from: ApprovalStatus,
    to: ApprovalStatus,
    actor: Option<ModelRef>,
) -> Result<(), ApprovalsError> {
    ApprovalStatusChanged {
        subject,
        from,
        to,
        actor,
    }
    .dispatch()
    .await?;
    Ok(())
}

/// Refuses a decision on a subject that changed since its round opened (unless the fingerprint
/// mode is `ignore`), voiding the round first in `void` mode.
pub(crate) async fn guard_subject_version(models: &HostModels, target: &DecisionTarget) -> Result<(), ApprovalsError> {
    let Some(request) = &target.request else {
        return Ok(());
    };
    let mode = ApprovalsConfig::current().fingerprint_on_change;
    if mode == FingerprintMode::Ignore {
        return Ok(());
    }
    let current = fingerprint::current(models, &target.approvable).await?;
    if !fingerprint::changed(request, current.as_deref()) {
        return Ok(());
    }
    let voided = mode == FingerprintMode::Void;
    if voided {
        VoidChangedApprovalRequests
            .execute(SubjectRounds::new(target.approvable.clone()).within(request))
            .await?;
    }
    Err(ApprovalsError::ChangedSubject {
        request: request.id,
        voided,
    })
}

/// The subject's current fingerprint, refusing a changed subject (inside the write).
pub(crate) async fn ensure_subject_unchanged(
    models: &HostModels,
    target: &DecisionTarget,
) -> Result<Option<String>, ApprovalsError> {
    let current = fingerprint::current(models, &target.approvable).await?;
    if let Some(request) = &target.request
        && ApprovalsConfig::current().fingerprint_on_change != FingerprintMode::Ignore
        && fingerprint::changed(request, current.as_deref())
    {
        return Err(ApprovalsError::ChangedSubject {
            request: request.id,
            voided: false,
        });
    }
    Ok(current)
}

/// Locks the round and refuses a closed one.
pub(crate) async fn ensure_round_still_open(request: Option<&ApprovalRequest>) -> Result<(), ApprovalsError> {
    let Some(request) = request else {
        return Ok(());
    };
    let stored = ApprovalRequest::query()
        .filter(ApprovalRequest::id.eq(request.id))
        .lock_for_update()
        .first()
        .await?;
    if let Some(stored) = stored
        && stored.status != ApprovalStatus::Pending
    {
        return Err(ApprovalsError::ClosedRequest {
            request: stored.id,
            status: stored.status,
        });
    }
    Ok(())
}

/// Refuses a write to a stage that settled after the target was resolved (inside the write, after
/// the round lock, which a resolution takes too): the decision would count in a stage that takes
/// no more. The deciding actions work the target out again on [`ApprovalsError::StageNotOpen`].
pub(crate) async fn ensure_stage_still_open(target: &DecisionTarget) -> Result<(), ApprovalsError> {
    let Some(stage) = &target.stage else {
        return Ok(());
    };
    let stored = ApprovalRequestStage::query()
        .find(stage.id)
        .await?
        .unwrap_or_else(|| stage.clone());
    if stored.status != ApprovalStatus::Pending {
        return Err(ApprovalsError::StageNotOpen {
            request: stored.approval_request_id,
            position: stored.position,
            name: stored.name.clone(),
            status: stored.status,
        });
    }
    Ok(())
}

/// Refuses an actor the round (or stage) no longer names: its approvers may have been replaced
/// since the target was resolved.
pub(crate) async fn ensure_still_named(target: &DecisionTarget) -> Result<(), ApprovalsError> {
    let Some(request) = &target.request else {
        return Ok(());
    };
    let (named, stage) = if let Some(stage) = &target.stage {
        let stored = ApprovalRequestStage::query()
            .find(stage.id)
            .await?
            .unwrap_or_else(|| stage.clone());
        (stored.named_approvers(), Some(stored))
    } else if !request.staged {
        let round = ApprovalRequest::query()
            .find(request.id)
            .await?
            .unwrap_or_else(|| request.clone());
        (round.named_approvers(), None)
    } else {
        return Ok(());
    };
    if !named.is_empty() && !NamedApprover::list_includes(&named, &target.actor) {
        let who = target.decided_by.clone().unwrap_or_else(|| target.actor.clone());
        return Err(not_an_approver(who, request, stage.as_ref()));
    }
    Ok(())
}

/// What a decision writes besides its status.
#[derive(Debug, Clone, Default)]
pub(crate) struct DecisionFields {
    pub(crate) reason: Option<String>,
    pub(crate) expires_at: Option<Timestamp>,
    pub(crate) weight: Option<i64>,
}

/// Writes `to` into the target's slot (inside [`write_in_slot`]): an unchanged decision is left
/// alone, a pending one (an ask) is decided in place, any other is superseded by a new row.
pub(crate) async fn write_decision(
    models: &HostModels,
    target: &DecisionTarget,
    to: ApprovalStatus,
    fields: &DecisionFields,
) -> Result<RecordedDecision, ApprovalsError> {
    ensure_round_still_open(target.request.as_ref()).await?;
    ensure_stage_still_open(target).await?;
    ensure_still_named(target).await?;
    let fingerprint = ensure_subject_unchanged(models, target).await?;
    let live = live_in(target).await?;
    if let Some(live) = &live
        && live.status == to
    {
        return Ok(RecordedDecision {
            approval: live.clone(),
            from: to,
            changed: false,
            superseded: None,
        });
    }
    let weight = match fields.weight {
        Some(weight) => weight.max(0),
        None => models.weight(&target.actor, Some(&target.approvable)).await?,
    };
    let expires_at = if to == ApprovalStatus::Approved {
        fields.expires_at.map(time::second)
    } else {
        None
    };
    let (decided_by_type, decided_by_id) = match &target.decided_by {
        Some(decider) => (Some(decider.kind.clone()), Some(keys::key_of(decider)?)),
        None => (None, None),
    };
    if let Some(mut ask) = live.clone().filter(|live| live.status == ApprovalStatus::Pending) {
        let decided_by_type = decided_by_type.or_else(|| ask.decided_by_type.clone());
        let decided_by_id = decided_by_id.or(ask.decided_by_id);
        let fingerprint = fingerprint.or_else(|| ask.subject_fingerprint.clone());
        laravel::model::update!(ask {
            decided_by_type: decided_by_type,
            decided_by_id: decided_by_id,
            weight: weight,
            subject_fingerprint: fingerprint,
        })
        .await?;
        match to {
            ApprovalStatus::Approved => ask.approve(fields.reason.clone(), expires_at).await?,
            _ => ask.reject(fields.reason.clone()).await?,
        }
        return Ok(RecordedDecision {
            approval: ask,
            from: ApprovalStatus::Pending,
            changed: true,
            superseded: None,
        });
    }
    let superseded = match live {
        Some(mut old) => {
            let from = old.status;
            old.cancel(None).await?;
            Some((old, from))
        }
        None => None,
    };
    let approval = create!(Approval {
        actor_type: target.actor.kind.as_str(),
        actor_id: keys::key_of(&target.actor)?,
        approvable_type: target.approvable.kind.as_str(),
        approvable_id: keys::key_of(&target.approvable)?,
        status: to,
        reason: fields.reason.clone(),
        approval_request_type: target.request.as_ref().map(|_| "approval_request".to_owned()),
        approval_request_id: target.request.as_ref().map(|request| request.id),
        approval_request_stage_id: target.stage.as_ref().map(|stage| stage.id),
        decided_at: Some(time::now()),
        expires_at: expires_at,
        decided_by_type: decided_by_type,
        decided_by_id: decided_by_id,
        weight: weight,
        subject_fingerprint: fingerprint,
    })
    .await?;
    Ok(RecordedDecision {
        approval,
        from: ApprovalStatus::Pending,
        changed: true,
        superseded,
    })
}

/// The decision `actor` (or a delegate acting as `actor`) already holds in a round that closed
/// meanwhile: deciding again the same way is a no-op, not an error. Anything else re-raises.
pub(crate) async fn held_in_closed_round(
    closed: ApprovalsError,
    actor: &ModelRef,
    approvable: &ModelRef,
    status: ApprovalStatus,
) -> Result<Approval, ApprovalsError> {
    let ApprovalsError::ClosedRequest { request, .. } = &closed else {
        return Err(closed);
    };
    for side in [Approval::by_actor(actor), Approval::decided_by(actor)] {
        let held = Approval::query()
            .filter(Approval::approval_request_id.eq(Some(*request)))
            .filter(Approval::on(approvable))
            .filter(side)
            .filter(Approval::status.eq(status))
            .filter(Approval::live_decisions())
            .filter(Approval::in_force())
            .filter(Approval::kept())
            .order_by(Approval::id.desc())
            .first()
            .await?;
        if let Some(held) = held {
            return Ok(held);
        }
    }
    Err(closed)
}

/// The live, in-force decision `actor` may withdraw on `approvable` in `request` (on a staged
/// round, only in its open stage): its own, or one it made as a delegate for a delegator whose
/// delegation to it still counts.
pub(crate) async fn withdrawable_by(
    actor: &ModelRef,
    approvable: &ModelRef,
    request: Option<&ApprovalRequest>,
) -> Result<Option<Approval>, ApprovalsError> {
    let stage = match request {
        Some(request) if request.staged => request.current_stage().await?,
        _ => None,
    };
    let base = || {
        let query = Approval::query()
            .filter(Approval::on(approvable))
            .filter(Approval::live_decisions())
            .filter(Approval::in_force())
            .filter(Approval::kept());
        match request {
            Some(request) => {
                let query = query.filter(Approval::approval_request_id.eq(Some(request.id)));
                if request.staged {
                    // No open stage means nothing in the request can be withdrawn.
                    match &stage {
                        Some(stage) => query.filter(Approval::approval_request_stage_id.eq(Some(stage.id))),
                        None => query.filter(Approval::approval_request_stage_id.is_null()),
                    }
                } else {
                    query
                }
            }
            None => query,
        }
    };
    if let Some(own) = base()
        .filter(Approval::by_actor(actor))
        .order_by(Approval::id.desc())
        .first()
        .await?
    {
        return Ok(Some(own));
    }
    let delegations = delegations::to_in_round(actor, request).await?;
    if delegations.is_empty() {
        return Ok(None);
    }
    let principals = db::any(delegations.iter().map(|delegation| {
        Approval::actor_type.eq(delegation.delegator_type.as_str()) & Approval::actor_id.eq(delegation.delegator_id)
    }));
    Ok(base()
        .filter(Approval::decided_by(actor))
        .filter(principals)
        .order_by(Approval::id.desc())
        .first()
        .await?)
}
