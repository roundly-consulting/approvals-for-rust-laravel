use laravel::model::update;

use crate::actions::{replacing, shared};
use crate::data::{self, NamedApprover};
use crate::error::ApprovalsError;
use crate::events::ApprovalStageOpened;
use crate::models::{ApprovalRequest, ApprovalRequestStage};
use crate::support::approvers;
use crate::support::registry::host_models;

/// Hands the open stage of a staged round to other pending approvers. The approvers who already
/// decided stay; their decisions stand.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplaceStageApprovers;

impl ReplaceStageApprovers {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: no approvers given, no open (or a closed or overdue) round, a flat
    /// round, an unknown or settled stage, an approver who already decided or is excluded, a
    /// threshold out of reach, a replacement that would settle the stage at once, or a
    /// database error.
    pub async fn execute(&self, input: data::ReplaceStageApprovers) -> Result<ApprovalRequest, ApprovalsError> {
        if input.approvers.is_empty() {
            return Err(ApprovalsError::NoReplacementApprovers);
        }
        let mut round = match input.request {
            Some(id) => shared::pinned(id, &input.subject).await?,
            None => replacing::open_round_of(&input.subject).await?,
        };
        shared::ensure_belongs(&round, &input.subject)?;
        let models = host_models().await;
        let (replaced, retired, before) = shared::transaction(async || {
            let mut locked = replacing::lock_pending_round(&round, &input.subject).await?;
            if !locked.staged {
                return Err(ApprovalsError::NotStaged(locked.id));
            }
            let mut target = open_stage_named(&locked, &input.stage).await?;
            let kept = replacing::decided_approvers(target.decisions(), &target.named_approvers()).await?;
            for approver in &input.approvers {
                if NamedApprover::list_includes(&kept, approver) {
                    return Err(ApprovalsError::AlreadyDecidedStage {
                        approver: approver.clone(),
                        request: locked.id,
                        position: target.position,
                        name: target.name.clone(),
                    });
                }
            }
            let before = target.named_approvers();
            let added = approvers::name(&models, &input.approvers, &input.subject).await?;
            replacing::ensure_none_excluded(&added, &input.subject, &locked).await?;
            let next: Vec<NamedApprover> = kept.into_iter().chain(added).collect();
            let current = target.required_approvers.unwrap_or(0);
            let required = replacing::required_after(&next, current, &before)?;
            approvers::ensure_reachable(target.rule, target.quorum, required, &next)?;
            update!(target {
                approvers: NamedApprover::payload(&next),
                required_approvers: required,
            })
            .await?;
            if locked.stage_outcome(&target).await?.is_some() {
                return Err(ApprovalsError::ReplacementSettlesStage {
                    request: locked.id,
                    position: target.position,
                    name: target.name.clone(),
                });
            }
            let total = (locked.required_approvers.unwrap_or(0) - current + required).max(0);
            update!(locked {
                required_approvers: total
            })
            .await?;
            let retired = replacing::retire_asks_outside(target.decisions(), &next).await?;
            Ok((target, retired, before))
        })
        .await?;
        round.refresh().await?;
        let after = replaced.named_approvers();
        replacing::announce(retired, &round, Some(replaced.clone()), &before, &after).await?;
        ApprovalStageOpened { stage: replaced }.dispatch().await?;
        Ok(round)
    }
}

async fn open_stage_named(round: &ApprovalRequest, name: &str) -> Result<ApprovalRequestStage, ApprovalsError> {
    if let Some(open) = round.current_stage().await?
        && open.name.as_deref() == Some(name)
    {
        return Ok(open);
    }
    let named = round
        .stages()
        .await?
        .into_iter()
        .find(|stage| stage.name.as_deref() == Some(name));
    Err(match named {
        Some(stage) => ApprovalsError::StageNotOpen {
            request: round.id,
            position: stage.position,
            name: stage.name,
            status: stage.status,
        },
        None => ApprovalsError::UnknownStage {
            request: round.id,
            stage: name.to_owned(),
        },
    })
}
