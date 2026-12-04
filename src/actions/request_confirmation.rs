use laravel::model::create;

use crate::config::ApprovalsConfig;
use crate::data;
use crate::enums::ConfirmationStatus;
use crate::error::ApprovalsError;
use crate::events::ApprovalConfirmationRequested;
use crate::models::{ApprovalConfirmation, PayloadHash};
use crate::support::{keys, time};

/// Asks one person to confirm one exact action (its payload hash) on a subject, once.
#[derive(Debug, Clone, Copy, Default)]
pub struct RequestConfirmation;

impl RequestConfirmation {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::InvalidConfirmationPayload`] for a blank hash or one longer than 255
    /// characters, [`ApprovalsError::ConfirmationExpiryNotInFuture`], a key that isn't an
    /// integer, or a database error.
    pub async fn execute(&self, input: data::RequestConfirmation) -> Result<ApprovalConfirmation, ApprovalsError> {
        let subject_id = keys::key_of(&input.subject)?;
        let person_id = keys::key_of(&input.person)?;
        if input.payload_hash.trim().is_empty() || input.payload_hash.len() > 255 {
            return Err(ApprovalsError::InvalidConfirmationPayload);
        }
        let now = time::now();
        let expires_at = input.expires_at.map(time::second).or_else(|| {
            ApprovalsConfig::current()
                .confirmation_expiry
                .0
                .map(|seconds| time::plus_seconds(now, seconds))
        });
        if expires_at.is_some_and(|expires_at| expires_at <= now) {
            return Err(ApprovalsError::ConfirmationExpiryNotInFuture);
        }
        let confirmation = create!(ApprovalConfirmation {
            subject_type: input.subject.kind.as_str(),
            subject_id: subject_id,
            person_type: input.person.kind.as_str(),
            person_id: person_id,
            payload_hash: PayloadHash::from(input.payload_hash.as_str()),
            status: ConfirmationStatus::Pending,
            expires_at: expires_at,
        })
        .await?;
        ApprovalConfirmationRequested {
            confirmation: confirmation.clone(),
        }
        .dispatch()
        .await?;
        Ok(confirmation)
    }
}
