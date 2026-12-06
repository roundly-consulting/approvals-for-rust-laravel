//! The crate follows the package rules.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::DIR;
use laravel::testing::prelude::*;

#[test]
fn runtime_dependencies_follow_the_policy() {
    testing_for_rust_laravel::deps::assert_runtime_deps_allowed(DIR, &["async-trait"]);
}

#[test]
fn the_manifest_keeps_the_package_rules() {
    testing_for_rust_laravel::manifest::assert_manifest_conforms(DIR);
}

#[test]
fn every_language_has_the_same_lines() {
    testing_for_rust_laravel::lang::assert_locales_match(DIR, &["en", "sk"]);
}

#[test]
fn the_manager_reaches_every_action() {
    testing_for_rust_laravel::api::assert_manager_reaches_every_action(DIR, 20);
}

#[laravel::test(app = common::create)]
async fn the_schema_matches_the_php_twin(_app: Application) -> laravel::Result<()> {
    // The golden is PHP's SQLite schema; the PostgreSQL leg proves the migrations run there.
    if !common::on_sqlite() {
        return Ok(());
    }
    testing_for_rust_laravel::schema::assert_matches_golden(
        DIR,
        "contract/schema.sqlite.json",
        &[
            "approvals",
            "approval_requests",
            "approval_request_stages",
            "approval_delegations",
            "approval_confirmations",
        ],
    )
    .await
}
