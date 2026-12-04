//! Host model keys: the morph columns are integers (`APPROVALS_KEY_TYPE=bigint`).

use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

use crate::error::ApprovalsError;

/// The integer key of `reference` (a numeric string counts).
///
/// # Errors
///
/// [`ApprovalsError::UnsupportedKey`] for a key that isn't an integer.
pub fn key_of(reference: &ModelRef) -> Result<i64, ApprovalsError> {
    match &reference.id {
        RefKey::Int(id) => Ok(*id),
        RefKey::String(id) => id
            .trim_end()
            .parse::<i64>()
            .map_err(|_| ApprovalsError::UnsupportedKey(reference.clone())),
    }
}

/// The reference of the stored `kind` and `id`.
#[must_use]
pub fn reference(kind: &str, id: i64) -> ModelRef {
    ModelRef::new(kind.to_owned(), id)
}
