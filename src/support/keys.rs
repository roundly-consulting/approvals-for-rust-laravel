//! Host model keys (the PHP twin's `approvals.key_type`): the type of every host morph id column
//! (actor, approvable, subject, decided by, delegator, delegate, scope, person), chosen at build
//! time because a model's field types can't follow runtime config.
//!
//! The default build stores integers (`APPROVALS_KEY_TYPE=bigint`). The `uuid-keys` feature
//! stores UUIDs (`uuid`), the `ulid-keys` feature ULIDs (`ulid`); `APPROVALS_KEY_TYPE` must name
//! the build's type or the boot stops. The round a decision counts towards
//! (`approval_request_id`) is the package's own integer key in every build, as the PHP twin's
//! `0007` migration settles it.

use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

use crate::error::ApprovalsError;

#[cfg(all(feature = "ulid-keys", feature = "uuid-keys"))]
compile_error!("enable one of the `ulid-keys` and `uuid-keys` features, not both");

/// A host model's key as the morph id columns store it: an integer, or a ULID / UUID with the
/// `ulid-keys` / `uuid-keys` feature (`APPROVALS_KEY_TYPE`).
#[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
pub type HostKey = i64;
/// A host model's key as the morph id columns store it (the `ulid-keys` feature): the toolkit's
/// `LowerUlid`, bound and stored lower case as PHP's `HasUlids` writes it.
#[cfg(feature = "ulid-keys")]
pub type HostKey = package_toolkit_for_rust_laravel::ulid::LowerUlid;
/// A host model's key as the morph id columns store it (the `uuid-keys` feature).
#[cfg(feature = "uuid-keys")]
pub type HostKey = laravel::str::Uuid;

/// The host key type this build stores (`bigint`, `ulid` or `uuid`): what `APPROVALS_KEY_TYPE`
/// must say.
#[must_use]
pub const fn host_key_type() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ulid"
    } else if cfg!(feature = "uuid-keys") {
        "uuid"
    } else {
        "bigint"
    }
}

/// The key type in an error message: `integer`, `ULID` or `UUID`.
#[must_use]
pub(crate) const fn described() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ULID"
    } else if cfg!(feature = "uuid-keys") {
        "UUID"
    } else {
        "integer"
    }
}

/// `key` as this build's host key, only in a canonical spelling, so one row never answers to
/// many keys: an integer as `5` or `"5"` (never `"05"`, `"+5"`, `"5 "`); a UUID in its lowercase
/// hyphenated form; a ULID in its 26 characters, all lower case (as PHP's `HasUlids` and this
/// build store it) or all upper case (as `Ulid` prints it), never mixed.
#[must_use]
pub fn parse(key: &RefKey) -> Option<HostKey> {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        key.as_int()
    }
    #[cfg(feature = "uuid-keys")]
    {
        match key {
            RefKey::String(id) => id.parse::<HostKey>().ok().filter(|uuid| uuid.to_string() == *id),
            RefKey::Int(_) => None,
        }
    }
    #[cfg(feature = "ulid-keys")]
    {
        match key {
            RefKey::String(id) if *id == id.to_ascii_uppercase() || *id == id.to_ascii_lowercase() => id
                .parse::<HostKey>()
                .ok()
                .filter(|ulid| ulid.to_string().eq_ignore_ascii_case(id)),
            _ => None,
        }
    }
}

/// The key of `reference` as this build stores it ([`HostKey`]).
///
/// # Errors
///
/// [`ApprovalsError::UnsupportedKey`] for a key this build doesn't store, or a non-canonical
/// spelling of one (see [`parse`]).
pub fn key_of(reference: &ModelRef) -> Result<HostKey, ApprovalsError> {
    parse(&reference.id).ok_or_else(|| ApprovalsError::UnsupportedKey(reference.clone()))
}

/// `id` as the text every identity check compares: a key this build stores in its stored form
/// (`"5"` for `5` and `"5"`, a ULID in lower case), anything else as it is (`"05"` stays
/// `"05"`, which [`key_of`] refuses).
#[must_use]
pub fn canonical(id: &RefKey) -> String {
    parse(id).map_or_else(|| id.to_string(), |id| id.to_string())
}

/// Whether `left` and `right` are the same key (see [`canonical`]).
#[must_use]
pub fn same(left: &RefKey, right: &RefKey) -> bool {
    canonical(left) == canonical(right)
}

/// Whether the stored key `stored` is the key `id`.
#[must_use]
pub fn is_stored(stored: HostKey, id: &RefKey) -> bool {
    stored.to_string() == canonical(id)
}

/// The reference of the stored `kind` and `id`.
#[must_use]
pub fn reference(kind: &str, id: HostKey) -> ModelRef {
    ModelRef::new(kind.to_owned(), id)
}

/// A random key for a factory row.
pub(crate) fn random(fake: &mut laravel::model::Faker) -> HostKey {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        fake.number(1_i64..=1_000_000)
    }
    #[cfg(feature = "ulid-keys")]
    {
        let _ = fake;
        HostKey::generate()
    }
    #[cfg(feature = "uuid-keys")]
    {
        let _ = fake;
        laravel::str::uuid7()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    #[test]
    fn integer_keys_are_canonical() {
        assert_eq!(parse(&RefKey::Int(7)), Some(7));
        assert_eq!(parse(&RefKey::String("7".into())), Some(7));
        for spelling in ["05", "+5", " 5", "-5", "abc", "9223372036854775808"] {
            assert_eq!(parse(&RefKey::String(spelling.into())), None, "{spelling}");
        }
        assert_eq!((host_key_type(), described()), ("bigint", "integer"));
        assert!(same(&RefKey::Int(5), &RefKey::String("5".into())));
        assert!(!same(&RefKey::Int(5), &RefKey::String("05".into())));
    }

    #[cfg(feature = "uuid-keys")]
    #[test]
    fn uuid_keys_are_canonical() {
        let spelled = "0193b6a2-6f1e-7c3a-9d2b-4c5e6f708192";
        let parsed = parse(&RefKey::String(spelled.into()));
        assert_eq!(parsed.map(|id| id.to_string()).as_deref(), Some(spelled));
        assert_eq!(parse(&RefKey::String(spelled.to_uppercase())), None);
        assert_eq!(parse(&RefKey::String(spelled.replace('-', ""))), None);
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!((host_key_type(), described()), ("uuid", "UUID"));
        assert!(!same(
            &RefKey::String(spelled.into()),
            &RefKey::String(spelled.to_uppercase())
        ));
    }

    #[cfg(feature = "ulid-keys")]
    #[test]
    fn ulid_keys_are_canonical() {
        let spelled = "01HZY3M5Q8V2N4K6R9T0W1X2Y3";
        let parsed = parse(&RefKey::String(spelled.into()));
        // Stored and printed lower case, as PHP's `HasUlids` writes it: the same key.
        assert_eq!(parsed.map(|id| id.to_string()), Some(spelled.to_lowercase()));
        assert_eq!(parse(&RefKey::String(spelled.to_lowercase())), parsed);
        assert!(same(
            &RefKey::String(spelled.into()),
            &RefKey::String(spelled.to_lowercase())
        ));
        assert_eq!(parse(&RefKey::String("01HZY3M5Q8V2N4K6R9T0W1x2y3".into())), None);
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!((host_key_type(), described()), ("ulid", "ULID"));
    }
}
