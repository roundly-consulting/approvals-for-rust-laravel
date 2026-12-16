use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::answering;
use crate::enums::{ConfirmationRefusal, ConfirmationStatus};
use crate::error::ApprovalsError;
use crate::events::ApprovalConfirmationConfirmed;
use crate::models::ApprovalConfirmation;
use crate::support::time;

/// Confirms a confirmation: only its person, only with the exact payload hash (compared in
/// constant time), only once, only before it expires.
#[derive(Debug, Clone, Copy, Default)]
pub struct Confirm;

impl Confirm {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::ConfirmationRefused`] (see [`ConfirmationRefusal`]), or a database error.
    pub async fn execute(
        &self,
        confirmation: &ApprovalConfirmation,
        person: &ModelRef,
        hash: &str,
    ) -> Result<ApprovalConfirmation, ApprovalsError> {
        let now = time::now();
        let mut confirmation = confirmation.clone();
        confirmation.refresh().await?;
        answering::refuse_unanswerable(&mut confirmation, person, now).await?;
        if !confirmation.matches_payload(hash) {
            return Err(ApprovalsError::ConfirmationRefused {
                refusal: ConfirmationRefusal::Mismatch,
                confirmation: confirmation.id,
            });
        }
        Box::pin(answering::claim_or_refuse(
            &mut confirmation,
            ConfirmationStatus::Confirmed,
            None,
            now,
        ))
        .await?;
        ApprovalConfirmationConfirmed {
            confirmation: confirmation.clone(),
            person: person.clone(),
        }
        .dispatch()
        .await?;
        Ok(confirmation)
    }
}
