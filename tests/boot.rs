//! Boot checks, the console commands, and what leaves the process.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::{
    ApprovalRule, GivesApprovals, OpenRequest, RequestConfirmation, RequiresApproval, approvals,
};
use common::{post, r, user};
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_test_application_boots() {
    common::configure()
        .create()
        .boot()
        .await
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn an_invalid_setting_stops_the_application() {
    for (key, value) in [
        ("APPROVALS_AUTHORIZATION", "sometimes"),
        ("APPROVALS_FINGERPRINT_ON_CHANGE", "maybe"),
        ("APPROVALS_EXPIRY_DEFAULT", "soon"),
        ("APPROVALS_EXPIRY_DEFAULT", "0"),
        ("APPROVALS_CONFIRMATION_EXPIRY", "-5"),
        ("APPROVALS_WORKFLOWS", "not json"),
        ("APPROVALS_WORKFLOWS", "[1, 2]"),
    ] {
        // An invalid environment panics while the application is built.
        let built = std::panic::catch_unwind(|| common::configure().with_env(key, value).create());
        assert!(built.is_err(), "{key}={value} built");
    }
}

#[laravel::test]
async fn an_unsupported_key_type_stops_the_boot() {
    let error = common::configure()
        .with_env("APPROVALS_KEY_TYPE", "uuid")
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string());
    assert!(error.contains("APPROVALS_KEY_TYPE"), "{error}");
    assert!(error.contains("uuid-keys"), "the error names the feature: {error}");
}

#[laravel::test]
async fn the_key_type_takes_the_php_spellings() {
    // Case-insensitive and trimmed; blank is bigint (the PHP twin's `KeyType::fromConfig`).
    for spelling in [" BigInt ", ""] {
        common::configure()
            .with_env("APPROVALS_KEY_TYPE", spelling)
            .create()
            .boot()
            .await
            .unwrap_or_else(|error| panic!("{spelling:?}: {error}"));
    }
    let error = common::configure()
        .with_env("APPROVALS_KEY_TYPE", "integer")
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string());
    assert!(error.contains("one of [bigint, uuid, ulid]"), "{error}");
}

#[laravel::test]
async fn the_gate_must_be_bound_when_authorization_is_on() {
    let error = common::configure()
        .with_env("APPROVALS_AUTHORIZATION", "true")
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string());
    assert!(error.contains("no DecisionGate is bound"), "{error}");
}

#[laravel::test(app = common::create)]
async fn expire_lapses_overdue_rounds_from_the_console(app: Application) -> laravel::Result<()> {
    let release = post().await?;
    approvals()
        .await?
        .open_request(
            OpenRequest::new(r(&release))
                .from([r(&user("a").await?)])
                .expires_in(60),
        )
        .await?;
    app.command("approvals:expire")
        .await
        .assert_successful()
        .assert_output_contains("Expired 0 approval(s) and request(s).");
    app.travel(2.minutes());
    app.command("approvals:expire")
        .await
        .assert_successful()
        .assert_output_contains("Expired 1 approval(s) and request(s).");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn expire_confirmations_runs_from_the_console(app: Application) -> laravel::Result<()> {
    let (ada, subject) = (user("ada").await?, post().await?);
    approvals()
        .await?
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&ada), "h").expires_in(60))
        .await?;
    app.travel(2.minutes());
    app.command("approvals:expire-confirmations")
        .await
        .assert_successful()
        .assert_output_contains("Expired 1 confirmation(s).");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn stored_rows_carry_morph_aliases_not_class_names(_app: Application) -> laravel::Result<()> {
    let (ada, release) = (user("ada").await?, post().await?);
    let round = release.request_approval(vec![r(&ada)], ApprovalRule::Any, None).await?;
    let decision = ada.approve(&r(&release), None).await?;
    for value in [serde_json::to_value(&round)?, serde_json::to_value(&decision)?] {
        testing_for_rust_laravel::json::assert_no_class_names(&value);
    }
    Ok(())
}
