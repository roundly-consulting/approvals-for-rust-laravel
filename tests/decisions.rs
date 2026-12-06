//! Standalone decisions: approve, reject, ask, cancel, toggle, the slot and the events.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::events::{
    ApprovalApproved, ApprovalCancelled, ApprovalExpired, ApprovalRejected, ApprovalRequested, ApprovalStatusChanged,
    ApprovalToggled,
};
use approvals_for_rust_laravel::models::Approval;
use approvals_for_rust_laravel::{
    ApprovalStatus, ApprovalsError, Approve, Ask, Cancel, GivesApprovals, HasApprovals, Reject, approvals,
};
use common::{post, r, user};
use laravel::event;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

#[laravel::test(app = common::create)]
async fn an_actor_approves_and_rejects_a_model(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (ada, post) = (user("ada").await?, post().await?);

    let approval = ada.approve(&r(&post), Some("looks good".into())).await?;
    assert_eq!(approval.status, ApprovalStatus::Approved);
    assert_eq!(approval.reason.as_deref(), Some("looks good"));
    assert_eq!(approval.decision_scope, "");
    assert_eq!(approval.live, Some(true));
    assert_eq!(approval.weight, 1);
    assert!(approval.decided_at.is_some());
    assert!(ada.has_approved(&r(&post)).await?);
    assert!(post.has_been_approved_by(&r(&ada)).await?);
    assert!(post.is_approved_by(&r(&ada)).await?);
    assert_eq!(post.approval_count().await?, 1);
    events.assert_dispatched_times::<ApprovalApproved>(1);

    // Approving again in the same slot is a no-op.
    let again = ada.approve(&r(&post), None).await?;
    assert_eq!(again.id, approval.id);
    events.assert_dispatched_times::<ApprovalApproved>(1);

    // Rejecting supersedes the approval: only the latest decision counts.
    let rejection = ada.reject(&r(&post), Some("changed my mind".into())).await?;
    assert_ne!(rejection.id, approval.id);
    assert!(ada.has_rejected(&r(&post)).await?);
    assert!(!ada.has_approved(&r(&post)).await?);
    assert!(post.has_been_rejected_by(&r(&ada)).await?);
    let old = Approval::query().find(approval.id).await?.expect("the old decision");
    assert_eq!(old.status, ApprovalStatus::Cancelled);
    assert_eq!(old.live, None);
    events.assert_dispatched::<ApprovalRejected>();
    events.assert_dispatched_where::<ApprovalStatusChanged>(|changed| {
        changed.subject.id() == approval.id
            && changed.from == ApprovalStatus::Approved
            && changed.to == ApprovalStatus::Cancelled
    });
    events.assert_dispatched_where::<ApprovalStatusChanged>(|changed| {
        changed.subject.id() == rejection.id
            && changed.to == ApprovalStatus::Rejected
            && changed.actor.as_ref() == Some(&r(&ada))
    });

    assert_eq!(ada.given_approvals().await?.len(), 2);
    assert_eq!(post.approvals().await?.len(), 2);
    assert_eq!(
        ada.approval_for(&r(&post)).await?.map(|latest| latest.id),
        Some(rejection.id)
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_ask_is_a_pending_decision_the_actor_then_answers(_app: Application) -> laravel::Result<()> {
    let events = event::fake().only::<ApprovalRequested>();
    let (ada, post) = (user("ada").await?, post().await?);
    let api = approvals().await?;

    let ask = api
        .ask(Ask::new(r(&post), r(&ada)).because("please review").expires_in(3600))
        .await?;
    assert_eq!(ask.status, ApprovalStatus::Pending);
    assert!(ask.decided_at.is_none());
    assert!(ask.expires_at.is_some());
    assert!(api.has_pending(&r(&post)).await?);
    assert_eq!(post.pending_approvals().await?.len(), 1);
    events.assert_dispatched_times::<ApprovalRequested>(1);

    // Asking again keeps the live ask.
    let again = api.ask(Ask::new(r(&post), r(&ada))).await?;
    assert_eq!(again.id, ask.id);
    events.assert_dispatched_times::<ApprovalRequested>(1);

    // Approving decides the ask in place.
    let approval = api.approve(Approve::new(r(&post), r(&ada))).await?;
    assert_eq!(approval.id, ask.id);
    assert_eq!(approval.status, ApprovalStatus::Approved);
    assert_eq!(approval.reason, None);
    assert_eq!(approval.expires_at, None);
    assert!(!api.has_pending(&r(&post)).await?);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_ask_rejected_drops_its_reply_by_deadline(_app: Application) -> laravel::Result<()> {
    let (ada, post) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    api.ask(Ask::new(r(&post), r(&ada)).expires_in(60)).await?;
    let rejection = api
        .reject(Reject::new(r(&post), r(&ada)).because("no").weight(4))
        .await?;
    assert_eq!(rejection.status, ApprovalStatus::Rejected);
    assert_eq!(rejection.expires_at, None);
    assert_eq!(rejection.weight, 4);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn cancelling_withdraws_the_live_decision(_app: Application) -> laravel::Result<()> {
    let events = event::fake().only::<ApprovalCancelled>();
    let (ada, post) = (user("ada").await?, post().await?);
    assert!(ada.cancel_approval(&r(&post), None).await?.is_none());

    ada.approve(&r(&post), Some("ok".into())).await?;
    let withdrawn = ada.cancel_approval(&r(&post), None).await?.expect("withdrawn");
    assert_eq!(withdrawn.status, ApprovalStatus::Cancelled);
    assert_eq!(withdrawn.reason.as_deref(), Some("ok"));
    events.assert_dispatched_times::<ApprovalCancelled>(1);

    ada.approve(&r(&post), None).await?;
    let withdrawn = approvals()
        .await?
        .cancel(Cancel::new(r(&post), r(&ada)).because("oops"))
        .await?
        .expect("withdrawn");
    assert_eq!(withdrawn.reason.as_deref(), Some("oops"));
    assert!(!ada.has_approved(&r(&post)).await?);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn toggling_flips_the_approval(_app: Application) -> laravel::Result<()> {
    let events = event::fake().only::<ApprovalToggled>();
    let (ada, post) = (user("ada").await?, post().await?);

    assert!(ada.toggle_approval(&r(&post)).await?);
    assert!(ada.has_approved(&r(&post)).await?);
    assert!(!ada.toggle_approval(&r(&post)).await?);
    assert!(!ada.has_approved(&r(&post)).await?);
    // Toggling off trashes the approval.
    assert!(post.approvals().await?.is_empty());
    assert!(ada.toggle_approval(&r(&post)).await?);
    events.assert_dispatched_times::<ApprovalToggled>(3);
    events.assert_dispatched_where::<ApprovalToggled>(|toggled| !toggled.has_been_approved && toggled.actor == r(&ada));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_actor_weight_is_stored_on_the_decision(_app: Application) -> laravel::Result<()> {
    let (heavy, post) = (common::weighted("heavy", 3).await?, post().await?);
    let negative = common::weighted("negative", -2).await?;
    assert_eq!(heavy.approve(&r(&post), None).await?.weight, 3);
    assert_eq!(negative.approve(&r(&post), None).await?.weight, 0);
    let overridden = approvals()
        .await?
        .approve(Approve::new(r(&post), r(&heavy)).weight(-5))
        .await?;
    assert_eq!(overridden.weight, 3, "an unchanged decision stays as it is");
    Ok(())
}

fn create_expiring() -> Application {
    common::create_with(&[("APPROVALS_EXPIRY_DEFAULT", "60")])
}

#[laravel::test(app = create_expiring)]
async fn the_default_lifetime_expires_approvals(app: Application) -> laravel::Result<()> {
    let events = event::fake().only::<ApprovalExpired>();
    let (ada, post) = (user("ada").await?, post().await?);
    let approval = ada.approve(&r(&post), None).await?;
    assert!(approval.expires_at.is_some());
    assert!(ada.has_approved(&r(&post)).await?);

    app.travel(2.minutes());
    assert!(
        !ada.has_approved(&r(&post)).await?,
        "it stops counting once past its expiry"
    );

    // Approving again lapses the old decision and records a new one.
    let renewed = ada.approve(&r(&post), None).await?;
    assert_ne!(renewed.id, approval.id);
    let lapsed = Approval::query().find(approval.id).await?.expect("the old decision");
    assert_eq!(lapsed.status, ApprovalStatus::Expired);
    events.assert_dispatched_times::<ApprovalExpired>(1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_expiry_sweep_lapses_overdue_decisions(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (ada, post) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    api.approve(Approve::new(r(&post), r(&ada)).expires_in(60)).await?;
    let ghost = create!(Approval {
        actor_type: "ghost",
        actor_id: 9,
        approvable_type: "post",
        approvable_id: post.id,
        status: ApprovalStatus::Approved,
        decided_at: Some(Timestamp::now()),
        expires_at: Some(Timestamp::now() + 30.seconds()),
    })
    .await?;
    assert_eq!(api.expire(approvals_for_rust_laravel::Sweep::now()).await?, 0);

    app.travel(2.minutes());
    assert_eq!(
        api.expire(approvals_for_rust_laravel::Sweep::now().of_type("team"))
            .await?,
        0
    );
    assert_eq!(
        api.expire(approvals_for_rust_laravel::Sweep::now().of_type("post"))
            .await?,
        2
    );
    events.assert_dispatched_times::<ApprovalExpired>(2);
    // A ghost actor (a type no provider registered) still counts as existing.
    events.assert_dispatched_where::<ApprovalStatusChanged>(|changed| {
        changed.subject.id() == ghost.id && changed.actor.is_some()
    });
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_trashed_decision_frees_its_slot_and_restores(_app: Application) -> laravel::Result<()> {
    let (ada, post) = (user("ada").await?, post().await?);
    let mut first = ada.approve(&r(&post), None).await?;
    first.trash().await?;
    assert_eq!(first.live, None);
    assert!(first.trashed());
    let second = ada.approve(&r(&post), None).await?;
    assert_ne!(first.id, second.id);

    // Restoring the first would give the actor two live decisions in one slot.
    let error = first.restore().await.expect_err("the slot is taken");
    assert!(matches!(error, ApprovalsError::Framework(_)));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn invalid_transitions_are_refused(_app: Application) -> laravel::Result<()> {
    let (ada, post) = (user("ada").await?, post().await?);
    let mut rejection = ada.reject(&r(&post), None).await?;
    let error = rejection
        .approve(None, None)
        .await
        .expect_err("rejected can't be approved");
    assert_eq!(
        error.to_string(),
        "Cannot transition an approval from [rejected] to [approved]."
    );
    let error = rejection.mark_expired().await.expect_err("a rejection doesn't expire");
    assert!(matches!(error, ApprovalsError::InvalidStatusTransition { .. }));
    rejection.cancel(None).await?;
    assert!(rejection.cancel(None).await.is_err());
    Ok(())
}
