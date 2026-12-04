//! The subject fingerprint a round opens with, and whether it changed since.

use package_toolkit_for_rust_laravel::reference::ModelRef;
use subtle::ConstantTimeEq;

use crate::error::ApprovalsError;
use crate::models::ApprovalRequest;
use crate::support::registry::HostModels;

/// The longest fingerprint the `subject_fingerprint` columns hold.
pub(crate) const MAX_LENGTH: usize = 255;

/// The fingerprint `subject` provides now (read from a fresh copy), `None` when it provides none.
pub(crate) async fn current(models: &HostModels, subject: &ModelRef) -> Result<Option<String>, ApprovalsError> {
    let fingerprint = models.fingerprint(subject).await?;
    if fingerprint.as_ref().is_some_and(|value| value.len() > MAX_LENGTH) {
        return Err(ApprovalsError::FingerprintTooLong {
            subject: subject.clone(),
            max: MAX_LENGTH,
        });
    }
    Ok(fingerprint)
}

/// Whether `request` opened with a fingerprint that differs from `current` (compared in
/// constant time). A round without one, or a subject that provides none, never changed.
#[must_use]
pub(crate) fn changed(request: &ApprovalRequest, current: Option<&str>) -> bool {
    match (request.opened_with_fingerprint(), current) {
        (Some(opened), Some(current)) => {
            !(opened.len() == current.len() && bool::from(opened.as_bytes().ct_eq(current.as_bytes())))
        }
        _ => false,
    }
}
