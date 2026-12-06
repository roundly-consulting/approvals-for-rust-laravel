//! The recording fake: it performs every operation and records the ones that succeed.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::Arc;

use approvals_for_rust_laravel::{
    ApprovalOperation, ApprovalRule, ApprovalStatus, ApprovalsApi, ApprovalsFake, Ask, Close, Delegate, GivesApprovals,
    OpenRequest, Recheck, ReplaceFlatApprovers, RequestConfirmation, RequiresApproval, SubjectRounds, Sweep, approvals,
};
use common::{post, r, team, user, versioned};
use laravel::model::update;
use laravel::testing::prelude::*;

fn swap(app: &Application) -> Arc<ApprovalsFake> {
    let fake = Arc::new(ApprovalsFake::default());
    app.swap_as(fake.clone() as Arc<dyn ApprovalsApi>);
    fake
}

#[laravel::test(app = common::create)]
async fn the_fake_records_every_decision(app: Application) -> laravel::Result<()> {
    let fake = swap(&app);
    fake.assert_nothing_approved();
    fake.assert_nothing_rejected();
    fake.assert_nothing_asked();
    fake.assert_nothing_cancelled();
    fake.assert_nothing_toggled();
    fake.assert_nothing_opened();
    fake.assert_no_rounds_opened();

    let (ada, bob) = (user("ada").await?, user("bob").await?);
    let release = post().await?;
    ada.approve(&r(&release), None).await?;
    fake.assert_approved(&r(&release), None);
    fake.assert_approved(&r(&release), Some(&r(&ada)));
    bob.reject(&r(&release), None).await?;
    fake.assert_rejected(&r(&release), Some(&r(&bob)));
    ada.cancel_approval(&r(&release), None).await?;
    fake.assert_cancelled(&r(&release), Some(&r(&ada)));
    bob.toggle_approval(&r(&release)).await?;
    fake.assert_toggled(&r(&release), Some(&r(&bob)));
    let other = post().await?;
    approvals().await?.ask(Ask::new(r(&other), r(&ada))).await?;
    fake.assert_asked(&r(&other), Some(&r(&ada)));

    let round = other.request_approval(vec![r(&ada)], ApprovalRule::Any, None).await?;
    fake.assert_opened(&r(&other), None);
    fake.assert_round_opened();
    fake.assert_round_opened_where(|opened, _| opened.id == round.id);
    assert_eq!(fake.recorded_of(ApprovalOperation::Open).len(), 1);
    assert!(other.is_pending_approval().await?, "the fake still performs the work");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_records_rounds_and_sweeps(app: Application) -> laravel::Result<()> {
    let fake = swap(&app);
    fake.assert_nothing_closed();
    fake.assert_nothing_replaced();
    fake.assert_nothing_voided();
    fake.assert_nothing_rechecked();
    fake.assert_nothing_expired();
    fake.assert_nothing_delegated();
    fake.assert_nothing_revoked();

    let (a, b, m) = (user("a").await?, user("b").await?, user("m").await?);
    let release = versioned("v1").await?;
    let api = approvals().await?;
    api.open_request(OpenRequest::new(r(&release)).from([r(&a), r(&b)]))
        .await?;
    api.replace_flat_approvers(ReplaceFlatApprovers::new(r(&release), [r(&m), r(&b)]))
        .await?;
    fake.assert_approvers_replaced(&r(&release), None);
    api.recheck_threshold(Recheck::new(r(&release))).await?;
    fake.assert_rechecked(&r(&release), None);
    api.void_if_changed(SubjectRounds::new(r(&release))).await?;
    fake.assert_nothing_voided();
    let mut changed = release.clone();
    update!(changed {
        version: Some("v2".to_owned())
    })
    .await?;
    api.void_if_changed(SubjectRounds::new(r(&release))).await?;
    fake.assert_voided(&r(&release));

    let closing = post().await?;
    api.open_request(OpenRequest::new(r(&closing)).from([r(&a)])).await?;
    api.close(Close::new(r(&closing)).outcome(ApprovalStatus::Expired))
        .await?;
    fake.assert_closed(&r(&closing), Some(ApprovalStatus::Expired));

    // A refused close is not recorded.
    assert!(
        api.close(Close::new(r(&closing)).outcome(ApprovalStatus::Approved))
            .await
            .is_err()
    );
    assert_eq!(fake.recorded_of(ApprovalOperation::Close).len(), 1);

    api.expire(Sweep::now().of_type("post")).await?;
    fake.assert_expired(Some(0), Some("post"));
    fake.assert_expired(None, None);

    let scope = team("t").await?;
    api.delegate(Delegate::new(r(&a), r(&b)).within(r(&scope))).await?;
    fake.assert_delegated(&r(&a), Some(&r(&b)));
    fake.assert_delegated_within(&r(&a), &r(&scope), None);
    api.revoke_delegations(&r(&a), None).await?;
    fake.assert_revoked(&r(&a), None);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_records_confirmations(app: Application) -> laravel::Result<()> {
    let fake = swap(&app);
    fake.assert_no_confirmations_requested();
    fake.assert_nothing_confirmed();
    fake.assert_nothing_declined();
    fake.assert_no_confirmations_expired();
    let (ada, subject) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let first = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&ada), "h"))
        .await?;
    fake.assert_confirmation_requested(&r(&subject), Some(&r(&ada)));
    assert!(api.confirm(&first, &r(&ada), "wrong").await.is_err());
    fake.assert_nothing_confirmed();
    api.confirm(&first, &r(&ada), "h").await?;
    fake.assert_confirmed(&r(&subject), Some(&r(&ada)));
    let second = api
        .request_confirmation(RequestConfirmation::new(r(&subject), r(&ada), "h"))
        .await?;
    api.decline(&second, &r(&ada), None).await?;
    fake.assert_declined(&r(&subject), None);
    api.expire_confirmations(Sweep::now()).await?;
    fake.assert_confirmations_expired(Some(0));
    Ok(())
}

#[laravel::test(app = common::create)]
#[should_panic(expected = "Expected an approval round to be opened, but none was.")]
async fn a_missing_round_fails_the_assertion(app: Application) {
    let fake = swap(&app);
    let _ = approvals().await;
    fake.assert_round_opened();
}

#[laravel::test(app = common::create)]
#[should_panic(expected = "Expected no approval request to be opened, but 1 were recorded.")]
async fn the_none_assertions_count_what_was_recorded(app: Application) {
    let fake = swap(&app);
    let opened: laravel::Result<()> = async {
        let release = post().await?;
        release
            .request_approval(vec![r(&user("a").await?)], ApprovalRule::Any, None)
            .await?;
        Ok(())
    }
    .await;
    assert!(opened.is_ok());
    fake.assert_nothing_opened();
}
