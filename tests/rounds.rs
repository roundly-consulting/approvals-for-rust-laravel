//! Flat and staged rounds: the four rules, weights, stages and `ApprovalRoundOpened`.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::events::{
    ApprovalRequestResolved, ApprovalRoundOpened, ApprovalStageCleared, ApprovalStageOpened,
};
use approvals_for_rust_laravel::models::{Approval, ApprovalRequest};
use approvals_for_rust_laravel::{
    ApprovalRule, ApprovalStatus, ApprovalsError, Approve, GivesApprovals, OpenRequest, OpenStagedRequest,
    ReplaceFlatApprovers, ReplaceStageApprovers, RequiresApproval, StageDefinition, approvals,
};
use common::{post, r, user, weighted};
use laravel::db;
use laravel::event;
use laravel::testing::prelude::*;

async fn status(subject: &common::Post) -> laravel::Result<ApprovalStatus> {
    Ok(subject.current_approval_status().await?)
}

#[laravel::test(app = common::create)]
async fn a_unanimous_round_resolves_after_everyone_approves(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (ada, bob, release) = (user("ada").await?, user("bob").await?, post().await?);
    release
        .request_approval(vec![r(&ada), r(&bob)], ApprovalRule::Unanimous, None)
        .await?;
    assert!(release.is_pending_approval().await?);

    ada.approve(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Pending);
    bob.approve(&r(&release), None).await?;
    assert!(release.is_approved().await?);
    events.assert_dispatched_times::<ApprovalRequestResolved>(1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_unanimous_round_rejects_on_the_first_rejection(_app: Application) -> laravel::Result<()> {
    let (ada, bob, release) = (user("ada").await?, user("bob").await?, post().await?);
    release
        .request_approval(vec![r(&ada), r(&bob)], ApprovalRule::Unanimous, None)
        .await?;
    ada.reject(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Rejected);

    // A decision on a decided round is refused.
    let error = bob.approve(&r(&release), None).await.expect_err("closed");
    assert!(matches!(
        error,
        ApprovalsError::ClosedRequest {
            status: ApprovalStatus::Rejected,
            ..
        }
    ));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_quorum_round_resolves_or_turns_unreachable(_app: Application) -> laravel::Result<()> {
    let (a, b, c) = (user("a").await?, user("b").await?, user("c").await?);
    let release = post().await?;
    release
        .request_approval(vec![r(&a), r(&b), r(&c)], ApprovalRule::Quorum, Some(2))
        .await?;
    a.approve(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Pending);
    b.approve(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Approved);

    let other = post().await?;
    other
        .request_approval(vec![r(&a), r(&b), r(&c)], ApprovalRule::Quorum, Some(2))
        .await?;
    a.reject(&r(&other), None).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Pending);
    b.reject(&r(&other), None).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Rejected);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_any_round_needs_one_approval_and_every_rejection(_app: Application) -> laravel::Result<()> {
    let (a, b) = (user("a").await?, user("b").await?);
    let release = post().await?;
    release
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Any, None)
        .await?;
    b.approve(&r(&release), None).await?;
    assert!(release.is_approved().await?);

    let other = post().await?;
    other
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Any, None)
        .await?;
    a.reject(&r(&other), None).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Pending);
    b.reject(&r(&other), None).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Rejected);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn rounds_are_listed_and_progress_reported(_app: Application) -> laravel::Result<()> {
    let (a, b) = (user("a").await?, user("b").await?);
    let release = post().await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Pending);
    assert!(release.approval_progress().await?.is_none());
    release
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Unanimous, None)
        .await?;
    a.approve(&r(&release), None).await?;
    let progress = release.approval_progress().await?.expect("a round");
    assert_eq!(
        (progress.approved, progress.required, progress.percentage()),
        (1, 2, 50)
    );
    release.request_approval(vec![r(&a)], ApprovalRule::Any, None).await?;
    assert_eq!(release.approval_requests().await?.len(), 2);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_weighted_round_counts_weight(_app: Application) -> laravel::Result<()> {
    let (director, analyst, intern) = (
        weighted("d", 3).await?,
        weighted("a", 1).await?,
        weighted("i", 1).await?,
    );
    let release = post().await?;
    release
        .request_approval(vec![r(&director), r(&analyst)], ApprovalRule::Weighted, Some(3))
        .await?;
    analyst.approve(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Pending);
    director.approve(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Approved);

    let other = post().await?;
    other
        .request_approval(
            vec![r(&director), r(&analyst), r(&intern)],
            ApprovalRule::Weighted,
            Some(4),
        )
        .await?;
    analyst.approve(&r(&other), None).await?;
    director.reject(&r(&other), None).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Rejected);

    // Unanimous counts heads.
    let third = post().await?;
    third
        .request_approval(vec![r(&director), r(&analyst)], ApprovalRule::Unanimous, None)
        .await?;
    director.approve(&r(&third), None).await?;
    assert_eq!(
        third.approval_progress().await?.map(|progress| progress.percentage()),
        Some(50)
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn unreachable_thresholds_are_refused_and_write_nothing(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (a, b) = (user("a").await?, user("b").await?);
    let release = post().await?;
    let error = release
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Quorum, Some(3))
        .await
        .expect_err("unreachable");
    assert!(error.to_string().contains("threshold of 3"), "{error}");
    let error = release
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Weighted, Some(5))
        .await
        .expect_err("unreachable");
    assert!(error.to_string().contains("threshold of 5"), "{error}");
    let api = approvals().await?;
    let error = api
        .open_request(OpenRequest::new(r(&release)).from([r(&a)]).quorum(0))
        .await
        .expect_err("below one");
    assert!(error.to_string().contains("at least 1"), "{error}");
    assert!(
        api.open_staged_request(OpenStagedRequest::new(
            r(&release),
            [StageDefinition::new([r(&a)]).quorum(2)]
        ))
        .await
        .is_err()
    );
    assert!(
        api.open_request(OpenRequest::new(r(&release)).quorum(3).requiring(2))
            .await
            .is_err()
    );
    assert!(
        api.open_request(OpenRequest::new(r(&release)).excluding([r(&a)]).from([r(&a)]))
            .await
            .is_err()
    );
    assert_eq!(ApprovalRequest::query().count().await?, 0);
    events.assert_not_dispatched::<ApprovalRoundOpened>();
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_unnamed_weighted_round_waits_for_every_slot(_app: Application) -> laravel::Result<()> {
    let api = approvals().await?;
    let release = post().await?;
    api.open_request(OpenRequest::new(r(&release)).weighted(3).requiring(2))
        .await?;
    let (a, b) = (user("a").await?, user("b").await?);
    api.approve(Approve::new(r(&release), r(&a)).weight(1)).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Pending);
    api.approve(Approve::new(r(&release), r(&b)).weight(1)).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Rejected);

    let other = post().await?;
    api.open_request(OpenRequest::new(r(&other)).weighted(3).requiring(2))
        .await?;
    api.approve(Approve::new(r(&other), r(&a)).weight(1)).await?;
    api.approve(Approve::new(r(&other), r(&b)).weight(2)).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Approved);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_staged_round_opens_stage_by_stage(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (eng1, eng2, product) = (user("e1").await?, user("e2").await?, user("p").await?);
    let release = post().await?;
    release
        .request_staged_approval(
            vec![
                StageDefinition::new([r(&eng1), r(&eng2)]).named("engineering"),
                StageDefinition::new([r(&product)]).any().named("product"),
            ],
            true,
            None,
        )
        .await?;
    assert_eq!(release.current_stage().await?.map(|stage| stage.position), Some(1));

    // A later stage's approver isn't named in the open stage.
    let error = product.approve(&r(&release), None).await.expect_err("not open yet");
    assert!(matches!(error, ApprovalsError::NotAnApprover { .. }), "{error}");

    eng1.approve(&r(&release), None).await?;
    assert_eq!(release.current_stage().await?.map(|stage| stage.position), Some(1));
    eng2.approve(&r(&release), None).await?;
    let stage = release.current_stage().await?.expect("stage two");
    assert_eq!((stage.position, stage.name.as_deref()), (2, Some("product")));
    events.assert_dispatched_times::<ApprovalStageCleared>(1);
    events.assert_dispatched_times::<ApprovalStageOpened>(2);

    let progress = release.approval_progress().await?.expect("progress");
    assert_eq!(
        (progress.total_stages, progress.cleared_stages, progress.current_stage),
        (2, 1, Some(2))
    );

    let decision = product.approve(&r(&release), None).await?;
    assert_eq!(decision.approval_request_stage_id, Some(stage.id));
    assert!(release.is_approved().await?);
    assert!(release.current_stage().await?.is_none());
    events.assert_dispatched_times::<ApprovalRoundOpened>(1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_rejected_stage_rejects_the_round_unless_told_to_continue(_app: Application) -> laravel::Result<()> {
    let (eng, product) = (user("e").await?, user("p").await?);
    let release = post().await?;
    let stages = || {
        vec![
            StageDefinition::new([r(&eng)]).any(),
            StageDefinition::new([r(&product)]).any(),
        ]
    };
    release.request_staged_approval(stages(), true, None).await?;
    eng.reject(&r(&release), None).await?;
    assert_eq!(status(&release).await?, ApprovalStatus::Rejected);
    assert!(release.current_stage().await?.is_none());

    let other = post().await?;
    other.request_staged_approval(stages(), false, None).await?;
    eng.reject(&r(&other), None).await?;
    assert_eq!(other.current_stage().await?.map(|stage| stage.position), Some(2));
    product.approve(&r(&other), None).await?;
    assert_eq!(status(&other).await?, ApprovalStatus::Approved);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_settled_stage_keeps_its_decisions(_app: Application) -> laravel::Result<()> {
    let (eng, product) = (user("e").await?, user("p").await?);
    let release = post().await?;
    release
        .request_staged_approval(
            vec![
                StageDefinition::new([r(&eng)]).any(),
                StageDefinition::new([r(&product), r(&eng)]),
            ],
            true,
            None,
        )
        .await?;
    eng.approve(&r(&release), None).await?;
    // eng is named in stage two too: its withdrawal takes the open stage's decision only.
    assert!(eng.cancel_approval(&r(&release), None).await?.is_none());
    eng.approve(&r(&release), None).await?;
    assert!(eng.cancel_approval(&r(&release), None).await?.is_some());
    assert_eq!(
        Approval::query()
            .filter(Approval::status.eq(ApprovalStatus::Approved))
            .count()
            .await?,
        1
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_round_opened_event_carries_the_round_and_its_approvers(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (a, b, c) = (user("a").await?, user("b").await?, user("c").await?);
    let release = post().await?;
    let round = approvals()
        .await?
        .open_request(
            OpenRequest::new(r(&release))
                .from([r(&a), r(&b), r(&c), r(&a)])
                .quorum(2),
        )
        .await?;
    events.assert_dispatched_times::<ApprovalRoundOpened>(1);
    events.assert_dispatched_where::<ApprovalRoundOpened>(|opened| {
        opened.round.id == round.id
            && opened.subject() == Some(r(&release))
            && opened.stage.is_none()
            && opened.approvers == vec![r(&a), r(&b), r(&c)]
    });

    let staged = post().await?;
    approvals()
        .await?
        .open_staged_request(OpenStagedRequest::new(
            r(&staged),
            [
                StageDefinition::new([r(&a)]).any().named("one"),
                StageDefinition::new([r(&b)]).any().named("two"),
            ],
        ))
        .await?;
    events.assert_dispatched_where::<ApprovalRoundOpened>(|opened| {
        opened.stage.as_ref().and_then(|stage| stage.name.as_deref()) == Some("one") && opened.approvers == vec![r(&a)]
    });

    // Advancing a stage and replacing approvers open no round.
    a.approve(&r(&staged), None).await?;
    approvals()
        .await?
        .replace_flat_approvers(ReplaceFlatApprovers::new(r(&release), [r(&c), r(&b)]))
        .await?;
    approvals()
        .await?
        .replace_stage_approvers(ReplaceStageApprovers::new(r(&staged), "two", [r(&c)]))
        .await?;
    events.assert_dispatched_times::<ApprovalRoundOpened>(2);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_round_opened_event_waits_for_the_commit(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let a = user("a").await?;
    let (first, second) = (post().await?, post().await?);
    db::transaction(async |_tx| {
        approvals()
            .await?
            .open_request(OpenRequest::new(r(&first)).from([r(&a)]))
            .await?;
        approvals()
            .await?
            .open_staged_request(OpenStagedRequest::new(r(&second), [StageDefinition::new([r(&a)])]))
            .await?;
        events.assert_not_dispatched::<ApprovalRoundOpened>();
        Ok::<_, laravel::Error>(())
    })
    .await?;
    events.assert_dispatched_times::<ApprovalRoundOpened>(2);

    let third = post().await?;
    let rolled_back: laravel::Result<()> = db::transaction(async |_tx| {
        approvals()
            .await?
            .open_staged_request(OpenStagedRequest::new(r(&third), [StageDefinition::new([r(&a)])]))
            .await?;
        Err(laravel::Error::msg("rolled back"))
    })
    .await;
    assert!(rolled_back.is_err());
    events.assert_dispatched_times::<ApprovalRoundOpened>(2);
    assert_eq!(
        ApprovalRequest::query()
            .filter(ApprovalRequest::of(&r(&third)))
            .count()
            .await?,
        0
    );
    Ok(())
}
