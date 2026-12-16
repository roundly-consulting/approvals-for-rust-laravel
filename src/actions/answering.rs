//! What confirming and declining share (the PHP `AnswersConfirmations` concern).

use laravel::db;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::shared::{committed, framework, keep};
use crate::enums::{ConfirmationRefusal, ConfirmationStatus};
use crate::error::ApprovalsError;
use crate::models::ApprovalConfirmation;

fn refuse(refusal: ConfirmationRefusal, confirmation: &ApprovalConfirmation) -> ApprovalsError {
    ApprovalsError::ConfirmationRefused {
        refusal,
        confirmation: confirmation.id,
    }
}

/// Refuses a person it isn't addressed to, and a closed confirmation.
pub(crate) async fn refuse_unanswerable(
    confirmation: &mut ApprovalConfirmation,
    person: &ModelRef,
    now: Timestamp,
) -> Result<(), ApprovalsError> {
    if !confirmation.is_addressed_to(person) {
        return Err(refuse(ConfirmationRefusal::NotThePerson, confirmation));
    }
    if let Some(refusal) = closed_refusal(confirmation, now).await? {
        return Err(refuse(refusal, confirmation));
    }
    Ok(())
}

/// Claims the answer, or refuses with why it lost.
pub(crate) async fn claim_or_refuse(
    confirmation: &mut ApprovalConfirmation,
    outcome: ConfirmationStatus,
    reason: Option<String>,
    now: Timestamp,
) -> Result<(), ApprovalsError> {
    let start = confirmation.clone();
    let slot = std::sync::Mutex::new(None);
    let outcome = Box::pin(db::transaction_with_attempts(3, async |_tx| {
        let mut row = start;
        let claimed = row.claim(outcome, reason, Some(now)).await.map_err(framework)?;
        keep(&slot, (claimed, row));
        Ok(())
    }))
    .await;
    let claimed = committed(outcome, &slot).map_err(ApprovalsError::lift)?;
    let (claimed, row) = claimed;
    *confirmation = row;
    if claimed {
        return Ok(());
    }
    // The claim re-read the row: whatever moved it first says why this answer lost. A row the
    // claim did not move can only be closed, so `used` is the safe fallback.
    let refusal = closed_refusal(confirmation, now)
        .await?
        .unwrap_or(ConfirmationRefusal::Used);
    Err(refuse(refusal, confirmation))
}

async fn closed_refusal(
    confirmation: &mut ApprovalConfirmation,
    now: Timestamp,
) -> Result<Option<ConfirmationRefusal>, ApprovalsError> {
    let refusal = match confirmation.status {
        ConfirmationStatus::Confirmed => Some(ConfirmationRefusal::Used),
        ConfirmationStatus::Declined => Some(ConfirmationRefusal::Declined),
        ConfirmationStatus::Expired => Some(ConfirmationRefusal::Expired),
        ConfirmationStatus::Pending => confirmation.is_overdue_at(now).then_some(ConfirmationRefusal::Expired),
    };
    if refusal == Some(ConfirmationRefusal::Expired) {
        confirmation.lapse_if_overdue(Some(now)).await?;
    }
    Ok(refusal)
}
