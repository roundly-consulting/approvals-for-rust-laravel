use crate::actions::shared;
use crate::data;
use crate::enums::ApprovalStatus;
use crate::error::ApprovalsError;

/// Closes a subject's open rounds from outside (or only the pinned one), as cancelled or
/// expired. Returns how many it closed.
#[derive(Debug, Clone, Copy, Default)]
pub struct CloseApprovalRequest;

impl CloseApprovalRequest {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::NotAClosingOutcome`] for an outcome other than cancelled or expired,
    /// [`ApprovalsError::ForeignSubject`] for a pinned round of another subject, or a database
    /// error.
    pub async fn execute(&self, input: data::Close) -> Result<u64, ApprovalsError> {
        if !matches!(input.outcome, ApprovalStatus::Cancelled | ApprovalStatus::Expired) {
            return Err(ApprovalsError::NotAClosingOutcome(input.outcome));
        }
        if let Some(id) = input.request {
            let mut request = shared::pinned(id, &input.subject).await?;
            return Ok(u64::from(request.close(input.outcome).await?));
        }
        let mut closed = 0;
        for mut round in shared::open_requests(&input.subject).await? {
            if round.close(input.outcome).await? {
                closed += 1;
            }
        }
        Ok(closed)
    }
}
