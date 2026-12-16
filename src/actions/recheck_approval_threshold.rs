use laravel::db::Builder;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::shared;
use crate::data::{self, NamedApprover, ThresholdVerdict};
use crate::enums::{ApprovalRule, ApprovalStatus};
use crate::error::ApprovalsError;
use crate::events::ApprovalThresholdUnreachable;
use crate::models::{Approval, ApprovalRequest, ApprovalRequestStage};
use crate::support::registry::{HostModels, host_models};
use crate::support::{contracts, delegations, exclusions};

/// Re-checks whether a subject's open round can still reach its threshold with the approvers
/// who can still decide (they exist, aren't excluded, and pass the gate themselves or through
/// an active delegate), and optionally closes an unreachable one as cancelled or rejected.
/// `None` when there is no open round.
#[derive(Debug, Clone, Copy, Default)]
pub struct RecheckApprovalThreshold;

impl RecheckApprovalThreshold {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::NotAnUnreachableOutcome`] for a closing outcome other than cancelled or
    /// rejected, [`ApprovalsError::ForeignSubject`] for a pinned round of another subject, or a
    /// database error.
    pub async fn execute(&self, input: data::Recheck) -> Result<Option<ThresholdVerdict>, ApprovalsError> {
        if let Some(outcome) = input.close_as
            && !matches!(outcome, ApprovalStatus::Cancelled | ApprovalStatus::Rejected)
        {
            return Err(ApprovalsError::NotAnUnreachableOutcome(outcome));
        }
        let round = match input.request {
            Some(id) => {
                Some(shared::pinned(id, &input.subject).await?).filter(|round| round.status == ApprovalStatus::Pending)
            }
            None => shared::latest_open_request(&input.subject).await?,
        };
        let Some(mut round) = round else {
            return Ok(None);
        };
        if round.lapse_if_overdue().await? {
            return Ok(None);
        }
        let models = host_models().await;
        let verdict = Box::pin(shared::transaction(async || {
            let locked = ApprovalRequest::query()
                .filter(ApprovalRequest::id.eq(round.id))
                .lock_for_update()
                .first()
                .await?;
            let Some(mut locked) = locked.filter(|locked| locked.status == ApprovalStatus::Pending) else {
                return Ok(None);
            };
            let mut verdict = judge(&models, &locked, &input.subject).await?;
            if let Some(outcome) = input.close_as
                && !verdict.reachable
                && locked.claim_final(outcome).await?
            {
                verdict.request = locked;
                verdict.closed_as = Some(outcome);
            }
            Ok(Some(verdict))
        }))
        .await?;
        if let Some(verdict) = &verdict
            && verdict.closed_as.is_some()
        {
            verdict.request.announce_final().await?;
            ApprovalThresholdUnreachable {
                verdict: verdict.clone(),
            }
            .dispatch()
            .await?;
        }
        Ok(verdict)
    }
}

async fn judge(
    models: &HostModels,
    round: &ApprovalRequest,
    subject: &ModelRef,
) -> Result<ThresholdVerdict, ApprovalsError> {
    let excluded = exclusions::excluded_for(subject, Some(round)).await?;
    let mut unavailable = Vec::new();
    let check = Check {
        models,
        subject,
        excluded: &excluded,
        round,
    };
    if !round.staged {
        let reachable = check
            .can_still_approve(
                round.rule,
                round.quorum,
                round.required_approvers.unwrap_or(0),
                &round.named_approvers(),
                round.decisions(),
                &mut unavailable,
            )
            .await?;
        return Ok(ThresholdVerdict {
            request: round.clone(),
            reachable,
            unavailable,
            stage: None,
            closed_as: None,
        });
    }
    let stages = round.stages().await?;
    let cleared = stages.iter().any(|stage| stage.status == ApprovalStatus::Approved);
    let mut first_unreachable: Option<ApprovalRequestStage> = None;
    let mut any_reachable = false;
    for stage in stages {
        if stage.status.is_final() {
            continue;
        }
        let reachable = check
            .can_still_approve(
                stage.rule,
                stage.quorum,
                stage.required_approvers.unwrap_or(0),
                &stage.named_approvers(),
                stage.decisions(),
                &mut unavailable,
            )
            .await?;
        any_reachable = any_reachable || reachable;
        if !reachable && first_unreachable.is_none() {
            first_unreachable = Some(stage);
        }
    }
    let reachable = if round.reject_on_stage_rejection {
        first_unreachable.is_none()
    } else {
        cleared || any_reachable || first_unreachable.is_none()
    };
    Ok(ThresholdVerdict {
        request: round.clone(),
        reachable,
        unavailable,
        stage: if reachable { None } else { first_unreachable },
        closed_as: None,
    })
}

struct Check<'a> {
    models: &'a HostModels,
    subject: &'a ModelRef,
    excluded: &'a [NamedApprover],
    round: &'a ApprovalRequest,
}

impl Check<'_> {
    async fn can_still_approve(
        &self,
        rule: ApprovalRule,
        quorum: Option<i64>,
        required: i64,
        named: &[NamedApprover],
        decisions: Builder<Approval>,
        unavailable: &mut Vec<NamedApprover>,
    ) -> Result<bool, ApprovalsError> {
        // Without names anyone may decide: nothing says the threshold is out of reach.
        if named.is_empty() {
            return Ok(true);
        }
        let decided: Vec<Approval> = decisions
            .filter(Approval::status.is_in([ApprovalStatus::Approved, ApprovalStatus::Rejected]))
            .get()
            .await?
            .into_iter()
            .filter(Approval::is_in_force)
            .collect();
        let approved: Vec<&Approval> = decided
            .iter()
            .filter(|decision| decision.status == ApprovalStatus::Approved)
            .collect();
        let rejected = decided
            .iter()
            .filter(|decision| decision.status == ApprovalStatus::Rejected)
            .count();
        let mut available = Vec::new();
        for approver in named {
            if decided.iter().any(|decision| approver.is_actor_of(decision)) {
                continue;
            }
            if self.can_decide(approver).await? {
                available.push(approver);
            } else {
                unavailable.push(approver.clone());
            }
        }
        let available_weight = available
            .iter()
            .map(|approver| approver.weight)
            .fold(0_i64, i64::saturating_add);
        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        Ok(match rule {
            ApprovalRule::Any => !approved.is_empty() || !available.is_empty(),
            ApprovalRule::Unanimous => {
                rejected == 0 && count(approved.len()).saturating_add(count(available.len())) >= required
            }
            ApprovalRule::Quorum | ApprovalRule::Weighted => {
                approved
                    .iter()
                    .map(|decision| decision.weight)
                    .fold(0_i64, i64::saturating_add)
                    .saturating_add(available_weight)
                    >= quorum.unwrap_or(required)
            }
        })
    }

    /// Whether the approver can still decide: it exists, isn't excluded, and passes the gate
    /// itself or through a delegate who does.
    async fn can_decide(&self, approver: &NamedApprover) -> Result<bool, ApprovalsError> {
        let reference = approver.reference();
        if !self.models.exists(&reference).await? || exclusions::is_excluded(self.excluded, &reference) {
            return Ok(false);
        }
        if contracts::gate_allows(&reference, self.subject).await? {
            return Ok(true);
        }
        for delegation in delegations::from_in_round(&reference, Some(self.round)).await? {
            let delegate = delegation.delegate();
            if self.models.exists(&delegate).await?
                && !exclusions::is_excluded(self.excluded, &delegate)
                && contracts::gate_allows(&delegate, self.subject).await?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
