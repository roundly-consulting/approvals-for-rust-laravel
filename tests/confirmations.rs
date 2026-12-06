//! Single-use confirmations of one exact action.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::events::{
    ApprovalConfirmationConfirmed, ApprovalConfirmationDeclined, ApprovalConfirmationExpired,
    ApprovalConfirmationRequested,
};
use approvals_for_rust_laravel::models::ApprovalConfirmation;
use approvals_for_rust_laravel::{
    ApprovalsError, ConfirmationRefusal, ConfirmationStatus, RequestConfirmation, Sweep, approvals,
};
use common::{post, r, user};
use laravel::event;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::locale;

const HASH: &str = "sha256:5f2b0c3e9a1d4e7f8b6c2a0d9e3f1b7c";

fn refusal(result: Result<ApprovalConfirmation, ApprovalsError>) -> Option<ConfirmationRefusal> {
    result.err().and_then(|error| error.refusal())
}

#[laravel::test(app = common::create)]
async fn a_confirmation_is_requested_and_confirmed_once(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH).single_use())
        .await?;
    assert_eq!(confirmation.status, ConfirmationStatus::Pending);
    assert_eq!(confirmation.payload_hash, HASH);
    assert!(confirmation.expires_at.is_some(), "the 900-second default");
    assert!(confirmation.is_addressed_to(&r(&person)) && confirmation.is_for(&r(&subject)));
    events.assert_dispatched::<ApprovalConfirmationRequested>();
    assert_eq!(api.pending_confirmations_for(&r(&person)).await?.len(), 1);

    let stale = confirmation.clone();
    let confirmed = api.confirm(&confirmation, &r(&person), HASH).await?;
    assert_eq!(confirmed.status, ConfirmationStatus::Confirmed);
    assert!(confirmed.resolved_at.is_some() && !confirmed.is_pending());
    events.assert_dispatched_where::<ApprovalConfirmationConfirmed>(|event| {
        event.confirmation.id == confirmation.id && event.person == r(&person)
    });
    let error = api.confirm(&stale, &r(&person), HASH).await.expect_err("used");
    assert_eq!(error.refusal(), Some(ConfirmationRefusal::Used));
    assert_eq!(error.to_string(), "This confirmation has already been used.");
    assert!(api.pending_confirmations_for(&r(&person)).await?.is_empty());
    assert_eq!(api.confirmations_for(&r(&subject)).await?.len(), 1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_hash_must_match_exactly(_app: Application) -> laravel::Result<()> {
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH))
        .await?;
    let upper = HASH.to_uppercase();
    let padded = format!("{HASH} ");
    for given in [&HASH[..HASH.len() - 1], upper.as_str(), padded.as_str(), ""] {
        let error = api.confirm(&confirmation, &r(&person), given).await.expect_err(given);
        assert_eq!(error.refusal(), Some(ConfirmationRefusal::Mismatch));
        assert_eq!(error.to_string(), "This confirmation was given for a different action.");
    }
    assert!(api.confirm(&confirmation, &r(&person), HASH).await.is_ok());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn only_the_named_person_answers(_app: Application) -> laravel::Result<()> {
    let (person, stranger, subject) = (user("ada").await?, user("eve").await?, post().await?);
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH))
        .await?;
    // not_the_person comes before every other refusal.
    assert_eq!(
        refusal(api.confirm(&confirmation, &r(&stranger), "wrong").await),
        Some(ConfirmationRefusal::NotThePerson)
    );
    assert_eq!(
        refusal(api.decline(&confirmation, &r(&stranger), None).await),
        Some(ConfirmationRefusal::NotThePerson)
    );
    assert_eq!(
        refusal(api.confirm(&confirmation, &r(&subject), HASH).await),
        Some(ConfirmationRefusal::NotThePerson)
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_decline_uses_the_confirmation_up(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH))
        .await?;
    let declined = api.decline(&confirmation, &r(&person), Some("not me".into())).await?;
    assert_eq!(declined.status, ConfirmationStatus::Declined);
    assert_eq!(declined.reason.as_deref(), Some("not me"));
    events.assert_dispatched_times::<ApprovalConfirmationDeclined>(1);
    assert_eq!(
        refusal(api.confirm(&confirmation, &r(&person), HASH).await),
        Some(ConfirmationRefusal::Declined)
    );
    assert_eq!(
        refusal(api.decline(&confirmation, &r(&person), None).await),
        Some(ConfirmationRefusal::Declined)
    );

    let plain = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH))
        .await?;
    assert_eq!(api.decline(&plain, &r(&person), None).await?.reason, None);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_expired_confirmation_lapses_once(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH).expires_in(60))
        .await?;
    app.travel(59.seconds());
    assert!(!confirmation.is_expired());
    app.travel(1.seconds());
    assert!(confirmation.is_expired());
    assert_eq!(confirmation.effective_status(), ConfirmationStatus::Expired);
    assert_eq!(confirmation.status, ConfirmationStatus::Pending);
    for _ in 0..2 {
        assert_eq!(
            refusal(api.confirm(&confirmation, &r(&person), HASH).await),
            Some(ConfirmationRefusal::Expired)
        );
    }
    events.assert_dispatched_times::<ApprovalConfirmationExpired>(1);
    assert_eq!(api.expire_confirmations(Sweep::now()).await?, 0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_sweep_lapses_overdue_confirmations(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    for _ in 0..2 {
        api.request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH).expires_in(60))
            .await?;
    }
    let lasting = api
        .request_confirmation(
            RequestConfirmation::new(r(&subject), r(&person), HASH).expiring_at(Timestamp::now() + 1.hours()),
        )
        .await?;
    assert_eq!(api.expire_confirmations(Sweep::now()).await?, 0);
    app.travel(2.minutes());
    assert_eq!(api.expire_confirmations(Sweep::now().of_type("team")).await?, 0);
    assert_eq!(api.expire_confirmations(Sweep::now().of_type("post")).await?, 2);
    assert_eq!(api.expire_confirmations(Sweep::now()).await?, 0);
    assert_eq!(
        api.expire_confirmations(Sweep::now().at(Timestamp::now() + 2.hours()))
            .await?,
        1
    );
    events.assert_dispatched_times::<ApprovalConfirmationExpired>(3);
    let lapsed = ApprovalConfirmation::query().find(lasting.id).await?.expect("the row");
    assert_eq!(lapsed.status, ConfirmationStatus::Expired);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn malformed_confirmations_are_refused(_app: Application) -> laravel::Result<()> {
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let long = "a".repeat(256);
    for (input, message) in [
        (
            RequestConfirmation::new(r(&subject), r(&person), "  "),
            "non-blank string",
        ),
        (
            RequestConfirmation::new(r(&subject), r(&person), long.as_str()),
            "at most 255",
        ),
        (
            RequestConfirmation::new(r(&subject), r(&person), HASH).expiring_at(Timestamp::now() - 1.seconds()),
            "must be in the future",
        ),
        (
            RequestConfirmation::new(r(&subject), r(&person), HASH).expires_in(0),
            "must be in the future",
        ),
    ] {
        let error = api.request_confirmation(input).await.expect_err(message);
        assert!(error.to_string().contains(message), "{error}");
    }
    assert!(
        api.request_confirmation(RequestConfirmation::new(r(&subject), r(&person), "a".repeat(255)))
            .await
            .is_ok()
    );
    assert_eq!(ApprovalConfirmation::query().count().await?, 1);
    Ok(())
}

fn create_without_expiry() -> Application {
    common::create_with(&[("APPROVALS_CONFIRMATION_EXPIRY", "  ")])
}

#[laravel::test(app = create_without_expiry)]
async fn an_unset_expiry_never_lapses(_app: Application) -> laravel::Result<()> {
    let (person, subject) = (user("ada").await?, post().await?);
    let confirmation = approvals()
        .await?
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH))
        .await?;
    assert!(confirmation.expires_at.is_none());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_refusals_speak_slovak(_app: Application) -> laravel::Result<()> {
    let (person, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&person), HASH))
        .await?;
    locale::set("sk");
    let error = api
        .confirm(&confirmation, &r(&person), "wrong")
        .await
        .expect_err("mismatch");
    assert_eq!(error.to_string(), "Toto potvrdenie bolo udelené pre inú akciu.");
    assert_eq!(error.refusal().map(ConfirmationRefusal::code), Some("mismatch"));
    assert_eq!(
        ConfirmationRefusal::NotThePerson.message(),
        "Na toto potvrdenie môže odpovedať iba osoba, ktorej bolo určené."
    );
    locale::set("en");
    Ok(())
}
