//! Host model keys: the morph columns are integers (`APPROVALS_KEY_TYPE=bigint`).

use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

use crate::error::ApprovalsError;

/// The integer key of `reference`: an integer, or a string in its canonical spelling (`"5"`).
///
/// # Errors
///
/// [`ApprovalsError::UnsupportedKey`] for a key that isn't a canonical integer: `"05"`, `"+5"`,
/// `"5 "` and a UUID are refused, so one row never answers to many keys.
pub fn key_of(reference: &ModelRef) -> Result<i64, ApprovalsError> {
    reference
        .int_key()
        .ok_or_else(|| ApprovalsError::UnsupportedKey(reference.clone()))
}

/// `id` as the text every identity check compares: a canonical integer string (`"5"`) in its
/// integer form, anything else as it is (`"05"` stays `"05"`, which [`key_of`] refuses).
#[must_use]
pub fn canonical(id: &RefKey) -> String {
    id.as_int().map_or_else(|| id.to_string(), |id| id.to_string())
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
