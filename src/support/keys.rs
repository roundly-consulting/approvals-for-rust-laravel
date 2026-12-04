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

/// `id` as the text every identity check compares: a numeric string in its integer form (`"05"`,
/// `"+5"` and `"5 "` are all `"5"`, as [`key_of`] reads them), anything else as it is. Comparing raw
/// text instead would let one actor pass as another to the guards while the database sees the same
/// key.
#[must_use]
pub fn canonical(id: &RefKey) -> String {
    match id {
        RefKey::Int(id) => id.to_string(),
        RefKey::String(text) => text
            .trim_end()
            .parse::<i64>()
            .map_or_else(|_| text.clone(), |id| id.to_string()),
    }
}

/// Whether `left` and `right` are the same key (see [`canonical`]).
#[must_use]
pub fn same(left: &RefKey, right: &RefKey) -> bool {
    canonical(left) == canonical(right)
}

/// Whether the stored integer `stored` is the key `id`.
#[must_use]
pub fn is_stored(stored: i64, id: &RefKey) -> bool {
    stored.to_string() == canonical(id)
}

/// The reference of the stored `kind` and `id`.
#[must_use]
pub fn reference(kind: &str, id: i64) -> ModelRef {
    ModelRef::new(kind.to_owned(), id)
}
