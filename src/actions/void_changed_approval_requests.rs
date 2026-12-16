use crate::actions::shared;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;
use crate::events::ApprovalRequestVoided;
use crate::models::ApprovalRequest;
use crate::support::fingerprint;
use crate::support::registry::host_models;

/// Voids (cancels) a subject's open rounds that opened with a fingerprint other than the
/// subject's current one. Returns how many it voided.
#[derive(Debug, Clone, Copy, Default)]
pub struct VoidChangedApprovalRequests;

impl VoidChangedApprovalRequests {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::ForeignSubject`] for a pinned round of another subject, a fingerprint
    /// that is too long, or a database error.
    pub async fn execute(&self, input: data::SubjectRounds) -> Result<u64, ApprovalsError> {
        let pinned = match input.request {
            Some(id) => Some(shared::pinned(id, &input.subject).await?),
            None => None,
        };
        let models = host_models().await;
        let Some(current) = fingerprint::current(&models, &input.subject).await? else {
            return Ok(0);
        };
        let rounds = match pinned {
            Some(round) => vec![round],
            None => shared::open_requests(&input.subject).await?,
        };
        let mut voided = 0;
        for round in rounds {
            if Box::pin(void_if_changed(round, &current)).await? {
                voided += 1;
            }
        }
        Ok(voided)
    }
}

async fn void_if_changed(mut round: ApprovalRequest, current: &str) -> Result<bool, ApprovalsError> {
    round.refresh().await?;
    if round.lapse_if_overdue().await? {
        return Ok(false);
    }
    let voided = Box::pin(shared::transaction(async || {
        let locked = ApprovalRequest::query()
            .filter(ApprovalRequest::id.eq(round.id))
            .lock_for_update()
            .first()
            .await?;
        let Some(mut locked) = locked else {
            return Ok(None);
        };
        if locked.status != ApprovalStatus::Pending || !fingerprint::changed(&locked, Some(current)) {
            return Ok(None);
        }
        let opened_with = locked.subject_fingerprint.clone();
        Ok(if locked.claim_final(ApprovalStatus::Cancelled).await? {
            opened_with.map(|opened_with| (locked, opened_with))
        } else {
            None
        })
    }))
    .await?;
    let Some((voided, opened_with)) = voided else {
        return Ok(false);
    };
    voided.announce_final().await?;
    ApprovalRequestVoided {
        request: voided,
        opened_with,
        current: current.to_owned(),
    }
    .dispatch()
    .await?;
    Ok(true)
}
