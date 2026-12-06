//! Fixes from the dual review: canonical keys (others refused), committed writes, far expiries, overflowing sums,
//! the redacted payload hash and the chunked confirmation sweep.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use approvals_for_rust_laravel::models::{Approval, ApprovalConfirmation, PayloadHash};
use approvals_for_rust_laravel::{
    ApprovalStatus, ApprovalsError, Approve, Delegate, OpenRequest, OpenStagedRequest, RequestConfirmation,
    StageDefinition, Sweep, approvals,
};
use common::{post, r, user};
use laravel::event::Event;
use laravel::model::{Created, create};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

fn padded(reference: &ModelRef, text: &str) -> ModelRef {
    ModelRef::new(reference.kind.clone(), text.to_owned())
}

#[laravel::test(app = common::create)]
async fn a_non_canonical_key_is_refused_not_read_as_the_actor(_app: Application) -> laravel::Result<()> {
    let requester = user("requester").await?;
    let release = post().await?;
    let api = approvals().await?;
    api.open_request(OpenRequest::new(r(&release)).excluding([r(&requester)]).any())
        .await?;
    for text in [
        format!("0{}", requester.id),
        format!("+{}", requester.id),
        format!("{} ", requester.id),
        format!(" {}", requester.id),
    ] {
        let error = api
            .approve(Approve::new(r(&release), padded(&r(&requester), &text)))
            .await
            .expect_err("refused");
        assert!(matches!(error, ApprovalsError::UnsupportedKey(_)), "{text:?}: {error}");
    }
    // The canonical string is the actor itself, and still excluded.
    let error = api
        .approve(Approve::new(
            r(&release),
            padded(&r(&requester), &requester.id.to_string()),
        ))
        .await
        .expect_err("excluded");
    assert!(matches!(error, ApprovalsError::ExcludedActor(_)), "{error}");
    assert_eq!(Approval::query().count().await?, 0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_non_canonical_approver_key_is_refused(_app: Application) -> laravel::Result<()> {
    let (ada, bob) = (user("ada").await?, user("bob").await?);
    let release = post().await?;
    let api = approvals().await?;
    let error = api
        .open_request(OpenRequest::new(r(&release)).from([r(&ada), padded(&r(&ada), &format!("0{}", ada.id)), r(&bob)]))
        .await
        .expect_err("refused");
    assert!(matches!(error, ApprovalsError::UnsupportedKey(_)), "{error}");

    // The canonical string names the same approver once.
    let round = api
        .open_request(OpenRequest::new(r(&release)).from([r(&ada), padded(&r(&ada), &ada.id.to_string()), r(&bob)]))
        .await?;
    assert_eq!(round.named_approvers().len(), 2);
    let approval = api
        .approve(Approve::new(r(&release), padded(&r(&ada), &ada.id.to_string())))
        .await?;
    assert_eq!(approval.actor_id, ada.id);
    let pinned = api.approve(Approve::new(r(&release), r(&bob)).within(&round)).await?;
    assert_eq!(pinned.actor_id, bob.id);
    assert_eq!(api.status(&r(&release)).await?, ApprovalStatus::Approved);
    Ok(())
}

fn with_failing_audit() -> Application {
    common::configure()
        .with_events(|events, _config| {
            events.listen(async |_event: Event<Created<Approval>>| -> laravel::Result<()> {
                Err(laravel::Error::msg("the audit sink is down"))
            });
        })
        .create()
}

#[laravel::test(app = with_failing_audit)]
async fn a_committed_decision_resolves_its_round_despite_a_failing_listener(_app: Application) -> laravel::Result<()> {
    let ada = user("ada").await?;
    let release = post().await?;
    let api = approvals().await?;
    api.open_request(OpenRequest::new(r(&release)).from([r(&ada)])).await?;
    let approval = api.approve(Approve::new(r(&release), r(&ada))).await?;
    assert_eq!(approval.status, ApprovalStatus::Approved);
    assert_eq!(api.status(&r(&release)).await?, ApprovalStatus::Approved);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn retrying_a_recorded_decision_resolves_the_round(_app: Application) -> laravel::Result<()> {
    let ada = user("ada").await?;
    let release = post().await?;
    let api = approvals().await?;
    let round = api.open_request(OpenRequest::new(r(&release)).from([r(&ada)])).await?;
    // The decision committed, but the follow-up that resolves the round was lost.
    create!(Approval {
        actor_type: "user",
        actor_id: ada.id,
        approvable_type: "post",
        approvable_id: release.id,
        status: ApprovalStatus::Approved,
        approval_request_type: Some("approval_request".to_owned()),
        approval_request_id: Some(round.id),
        decided_at: Some(Timestamp::now()),
        weight: 1,
    })
    .await?;
    assert_eq!(api.status(&r(&release)).await?, ApprovalStatus::Pending);

    api.approve(Approve::new(r(&release), r(&ada))).await?;
    assert_eq!(api.status(&r(&release)).await?, ApprovalStatus::Approved);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_far_expiry_saturates_instead_of_expiring_now(_app: Application) -> laravel::Result<()> {
    let (ada, boss) = (user("ada").await?, user("boss").await?);
    let release = post().await?;
    let api = approvals().await?;
    let approval = api
        .approve(Approve::new(r(&release), r(&ada)).expires_in(i64::MAX))
        .await?;
    assert!(approval.expires_at.is_some_and(|at| at > Timestamp::now()));
    assert!(api.is_approved_by(&r(&release), &r(&ada)).await?);

    let delegation = api.delegate(Delegate::new(r(&boss), r(&ada)).lasting(i64::MAX)).await?;
    assert!(delegation.ends_at.is_some_and(|at| at > Timestamp::now()));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn huge_required_counts_dont_overflow(_app: Application) -> laravel::Result<()> {
    let release = post().await?;
    let api = approvals().await?;
    let result = api
        .open_staged_request(OpenStagedRequest::new(
            r(&release),
            [
                StageDefinition::new([]).requiring(i64::MAX),
                StageDefinition::new([]).requiring(i64::MAX),
            ],
        ))
        .await;
    // Refused or stored, never a panic.
    let _ = result;
    // The fixture stores weights in an integer column, which PostgreSQL bounds to i32.
    if !common::on_sqlite() {
        return Ok(());
    }
    let heavy = (
        common::weighted("a", i64::MAX).await?,
        common::weighted("b", i64::MAX).await?,
    );
    let weighted = post().await?;
    let round = api
        .open_request(
            OpenRequest::new(r(&weighted))
                .from([r(&heavy.0), r(&heavy.1)])
                .weighted(5),
        )
        .await?;
    assert_eq!(round.status, ApprovalStatus::Pending);
    let progress = api.progress(&r(&weighted)).await?;
    assert!(progress.is_some());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_confirmation_never_prints_its_payload_hash(_app: Application) -> laravel::Result<()> {
    let (person, subject) = (user("ada").await?, post().await?);
    let input = RequestConfirmation::new(r(&subject), r(&person), "sha256:topsecret");
    assert!(!format!("{input:?}").contains("topsecret"));
    let confirmation = approvals().await?.request_confirmation(input).await?;
    assert_eq!(confirmation.payload_hash, "sha256:topsecret");
    assert!(confirmation.matches_payload("sha256:topsecret"));
    assert!(!format!("{confirmation:?}").contains("topsecret"));
    let stored = ApprovalConfirmation::query()
        .find(confirmation.id)
        .await?
        .expect("stored");
    assert!(stored.matches_payload("sha256:topsecret"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_confirmation_sweep_reads_in_chunks(_app: Application) -> laravel::Result<()> {
    let (person, subject) = (user("ada").await?, post().await?);
    let past = Timestamp::now() - laravel::time::SignedDuration::from_secs(60);
    for _ in 0..201 {
        create!(ApprovalConfirmation {
            subject_type: "post",
            subject_id: subject.id,
            person_type: "user",
            person_id: person.id,
            payload_hash: PayloadHash::from("hash"),
            expires_at: Some(past),
        })
        .await?;
    }
    let unbounded = Arc::new(AtomicUsize::new(0));
    let seen = unbounded.clone();
    laravel::db::listen(move |query| {
        let sql = query.sql.to_lowercase();
        if sql.starts_with("select") && sql.contains("approval_confirmations") && !sql.contains("limit") {
            seen.fetch_add(1, Ordering::SeqCst);
        }
    });
    let lapsed = approvals().await?.expire_confirmations(Sweep::now()).await?;
    assert_eq!(lapsed, 201);
    assert_eq!(unbounded.load(Ordering::SeqCst), 0, "read in pages of 200");
    Ok(())
}
