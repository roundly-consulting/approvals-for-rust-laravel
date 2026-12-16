use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::answering;
use crate::enums::ConfirmationStatus;
use crate::error::ApprovalsError;
use crate::events::ApprovalConfirmationDeclined;
use crate::models::ApprovalConfirmation;
use crate::support::time;

/// Declines a confirmation: only its person, only once, only before it expires.
#[derive(Debug, Clone, Copy, Default)]
pub struct Decline;

impl Decline {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::ConfirmationRefused`], or a database error.
    pub async fn execute(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        reason: Option<String>,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        let now = time::now();
        let mut confirmation = confirmation.clone();
        confirmation.refresh().await?;
        answering::refuse_unanswerable(&mut confirmation, person, now).await?;
        Box::pin(answering::claim_or_refuse(
            &mut confirmation,
            ConfirmationStatus::Declined,
            reason,
            now,
        ))
        .await?;
        ApprovalConfirmationDeclined {
            confirmation: confirmation.clone(),
            person: person.clone(),
        }
        .dispatch()
        .await?;
        Ok(confirmation)
    }
}
