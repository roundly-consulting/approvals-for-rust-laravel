use laravel::model::update;

use crate::actions::{replacing, shared};
use crate::data::{self, NamedApprover};
use crate::error::ApprovalsError;
use crate::models::ApprovalRequest;
use crate::support::approvers;
use crate::support::registry::host_models;

/// Hands a flat round to other pending approvers. The approvers who already decided stay;
/// their decisions stand.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplaceRequestApprovers;

impl ReplaceRequestApprovers {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError`]: no approvers given, no open (or a closed or overdue) round, a staged
    /// round, an approver who already decided or is excluded, a threshold out of reach, a
    /// replacement that would settle the round at once, or a database error.
    pub async fn execute(&self, input: data::ReplaceFlatApprovers) -> Result<ApprovalRequest, ApprovalsError> {
        if input.approvers.is_empty() {
            return Err(ApprovalsError::NoReplacementApprovers);
        }
        let mut round = match input.request {
            Some(id) => shared::pinned(id, &input.subject).await?,
            None => replacing::open_round_of(&input.subject).await?,
        };
        shared::ensure_belongs(&round, &input.subject)?;
        let models = host_models().await;
        let (after, retired, before) = shared::transaction(async || {
            let mut locked = replacing::lock_pending_round(&round, &input.subject).await?;
            if locked.staged {
                return Err(ApprovalsError::Staged(locked.id));
            }
            let before = locked.named_approvers();
            let kept = replacing::decided_approvers(locked.decisions(), &before).await?;
            for approver in &input.approvers {
                if NamedApprover::list_includes(&kept, approver) {
                    return Err(ApprovalsError::AlreadyDecidedRound {
                        approver: approver.clone(),
                        request: locked.id,
                    });
                }
            }
            let added = approvers::name(&models, &input.approvers, &input.subject).await?;
            replacing::ensure_none_excluded(&added, &input.subject, &locked).await?;
            let next: Vec<NamedApprover> = kept.into_iter().chain(added).collect();
            let current = locked.required_approvers.unwrap_or(0);
            let required = replacing::required_after(&next, current, &before)?;
            approvers::ensure_reachable(locked.rule, locked.quorum, required, &next)?;
            update!(locked {
                approvers: NamedApprover::payload(&next),
                required_approvers: required,
            })
            .await?;
            if locked.flat_outcome().await?.is_some() {
                return Err(ApprovalsError::ReplacementSettlesRound(locked.id));
            }
            let retired = replacing::retire_asks_outside(locked.decisions(), &next).await?;
            Ok((next, retired, before))
        })
        .await?;
        round.refresh().await?;
        replacing::announce(retired, &round, None, &before, &after).await?;
        Ok(round)
    }
}
