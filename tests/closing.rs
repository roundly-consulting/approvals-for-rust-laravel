//! Ending rounds: close, expiry, threshold re-checks, fingerprints and replaced approvers.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::events::{
    ApprovalApproversReplaced, ApprovalCancelled, ApprovalRequestResolved, ApprovalRequestVoided, ApprovalStageOpened,
    ApprovalThresholdUnreachable,
};
use approvals_for_rust_laravel::models::{Approval, ApprovalRequest};
use approvals_for_rust_laravel::{
    ApprovalRule, ApprovalStatus, ApprovalsError, Ask, Close, GivesApprovals, HasApprovals, OpenRequest,
    OpenStagedRequest, Recheck, ReplaceFlatApprovers, ReplaceStageApprovers, RequiresApproval, StageDefinition,
    SubjectRounds, Sweep, approvals,
};
use common::{Post, User, post, r, user, versioned};
use laravel::event;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

async fn round(id: i64) -> laravel::Result<ApprovalRequest> {
    Ok(ApprovalRequest::query().find(id).await?.expect("the round"))
}

async fn approval(id: i64) -> laravel::Result<Approval> {
    Ok(Approval::query().find(id).await?.expect("the decision"))
}

async fn remove(mut user: User) -> laravel::Result<()> {
    update!(user {
        deleted_at: Some(Timestamp::now())
    })
    .await?;
    Ok(())
}

async fn bump(mut post: Post, version: &str) -> laravel::Result<()> {
    update!(post {
        version: Some(version.to_owned())
    })
    .await?;
    Ok(())
}

#[laravel::test(app = common::create)]
async fn closing_cancels_the_round_and_retires_its_asks(_app: Application) -> laravel::Result<()> {
    let (a, b) = (user("a").await?, user("b").await?);
    let release = post().await?;
    let api = approvals().await?;
    let opened = release
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Unanimous, None)
        .await?;
    let approved = a.approve(&r(&release), None).await?;
    let ask = api.ask(Ask::new(r(&release), r(&b))).await?;
    let events = event::fake();

    assert_eq!(api.close(Close::new(r(&release))).await?, 1);
    let closed = round(opened.id).await?;
    assert_eq!(closed.status, ApprovalStatus::Cancelled);
    assert!(closed.resolved_at.is_some());
    assert_eq!(approval(ask.id).await?.status, ApprovalStatus::Cancelled);
    assert_eq!(approval(approved.id).await?.status, ApprovalStatus::Approved);
    events.assert_dispatched_times::<ApprovalRequestResolved>(1);
    events.assert_dispatched_where::<ApprovalCancelled>(|cancelled| cancelled.approval.id == ask.id);

    // The retired ask can't be answered; closing again is a no-op.
    assert!(matches!(
        b.approve(&r(&release), None).await,
        Err(ApprovalsError::ClosedRequest { .. })
    ));
    assert_eq!(api.close(Close::new(r(&release))).await?, 0);
    events.assert_dispatched_times::<ApprovalRequestResolved>(1);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn closing_takes_an_outcome_and_a_pin(_app: Application) -> laravel::Result<()> {
    let a = user("a").await?;
    let release = post().await?;
    let api = approvals().await?;
    let first = release.request_approval(vec![r(&a)], ApprovalRule::Any, None).await?;
    let second = release.request_approval(vec![r(&a)], ApprovalRule::Any, None).await?;
    assert_eq!(
        api.close(
            Close::new(r(&release))
                .within_id(first.id)
                .outcome(ApprovalStatus::Expired)
        )
        .await?,
        1
    );
    assert_eq!(round(first.id).await?.status, ApprovalStatus::Expired);
    assert_eq!(round(second.id).await?.status, ApprovalStatus::Pending);

    for outcome in [
        ApprovalStatus::Approved,
        ApprovalStatus::Rejected,
        ApprovalStatus::Pending,
    ] {
        let error = api
            .close(Close::new(r(&release)).outcome(outcome))
            .await
            .expect_err("not a closing outcome");
        assert!(matches!(error, ApprovalsError::NotAClosingOutcome { .. }), "{error}");
    }
    let other = post().await?;
    let error = api
        .close(Close::new(r(&other)).within_id(second.id))
        .await
        .expect_err("foreign");
    assert!(matches!(error, ApprovalsError::ForeignSubject { .. }), "{error}");
    assert_eq!(api.close(Close::new(r(&other))).await?, 0);

    // Every open round closes without a pin.
    let third = release.request_approval(vec![r(&a)], ApprovalRule::Any, None).await?;
    assert_eq!(api.close(Close::new(r(&release))).await?, 2);
    assert_eq!(round(third.id).await?.status, ApprovalStatus::Cancelled);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn closing_keeps_an_outcome_already_reached(_app: Application) -> laravel::Result<()> {
    let a = user("a").await?;
    let release = post().await?;
    let opened = release.request_approval(vec![r(&a)], ApprovalRule::Any, None).await?;
    a.approve(&r(&release), None).await?;
    assert_eq!(approvals().await?.close(Close::new(r(&release))).await?, 0);
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Approved);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_overdue_round_lapses(app: Application) -> laravel::Result<()> {
    let (a, b) = (user("a").await?, user("b").await?);
    let release = post().await?;
    let api = approvals().await?;
    let opened = api
        .open_request(OpenRequest::new(r(&release)).from([r(&a), r(&b)]).expires_in(60))
        .await?;
    a.approve(&r(&release), None).await?;
    let ask = api.ask(Ask::new(r(&release), r(&b))).await?;
    app.travel(2.minutes());
    assert_eq!(release.current_approval_status().await?, ApprovalStatus::Expired);
    // A decision on the overdue round lapses it, as the sweep would.
    let error = b.approve(&r(&release), None).await.expect_err("overdue");
    assert!(error.to_string().contains("is closed (expired)"), "{error}");
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Expired);
    assert_eq!(approval(ask.id).await?.status, ApprovalStatus::Cancelled);
    assert_eq!(api.expire(Sweep::now()).await?, 0);

    let other = post().await?;
    let lapsing = api
        .open_request(OpenRequest::new(r(&other)).from([r(&a)]).expires_in(60))
        .await?;
    app.travel(2.minutes());
    let events = event::fake();
    assert_eq!(api.expire(Sweep::now()).await?, 1);
    assert_eq!(round(lapsing.id).await?.status, ApprovalStatus::Expired);
    events.assert_dispatched_where::<ApprovalRequestResolved>(|resolved| {
        resolved.request.status == ApprovalStatus::Expired
    });
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_staged_round_lapses_as_expired(app: Application) -> laravel::Result<()> {
    let a = user("a").await?;
    let release = post().await?;
    release
        .request_staged_approval(
            vec![StageDefinition::new([r(&a)])],
            true,
            Some(Timestamp::now() + 1.minutes()),
        )
        .await?;
    app.travel(2.minutes());
    assert_eq!(release.current_approval_status().await?, ApprovalStatus::Expired);
    assert!(release.current_stage().await?.is_none());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_recheck_reads_removed_approvers_as_unavailable(_app: Application) -> laravel::Result<()> {
    let (a, gone) = (user("a").await?, user("gone").await?);
    let release = post().await?;
    let api = approvals().await?;
    assert!(api.recheck_threshold(Recheck::new(r(&release))).await?.is_none());
    let opened = release
        .request_approval(vec![r(&a), r(&gone)], ApprovalRule::Unanimous, None)
        .await?;
    let verdict = api
        .recheck_threshold(Recheck::new(r(&release)))
        .await?
        .expect("a round");
    assert!(verdict.reachable && verdict.unavailable.is_empty());

    let ask = api.ask(Ask::new(r(&release), r(&a))).await?;
    let gone_ref = r(&gone);
    remove(gone).await?;
    let events = event::fake();
    let verdict = api
        .recheck_threshold(Recheck::new(r(&release)))
        .await?
        .expect("a round");
    assert!(!verdict.reachable);
    assert_eq!(verdict.unavailable.len(), 1);
    assert!(verdict.unavailable[0].matches(&gone_ref));
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Pending);
    events.assert_not_dispatched::<ApprovalThresholdUnreachable>();

    let verdict = api
        .recheck_threshold(Recheck::new(r(&release)).closing_as(ApprovalStatus::Cancelled))
        .await?
        .expect("a round");
    assert_eq!(verdict.closed_as, Some(ApprovalStatus::Cancelled));
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Cancelled);
    assert_eq!(approval(ask.id).await?.status, ApprovalStatus::Cancelled);
    events.assert_dispatched_where::<ApprovalThresholdUnreachable>(|unreachable| {
        unreachable.verdict.request.id == opened.id && unreachable.verdict.request.status == ApprovalStatus::Cancelled
    });
    events.assert_dispatched_times::<ApprovalRequestResolved>(1);

    let error = api
        .recheck_threshold(Recheck::new(r(&release)).closing_as(ApprovalStatus::Approved))
        .await
        .expect_err("not an unreachable outcome");
    assert!(
        matches!(error, ApprovalsError::NotAnUnreachableOutcome { .. }),
        "{error}"
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_recheck_counts_quorum_and_rejects_on_request(_app: Application) -> laravel::Result<()> {
    let (a, b, gone) = (user("a").await?, user("b").await?, user("gone").await?);
    let release = post().await?;
    let api = approvals().await?;
    release
        .request_approval(vec![r(&a), r(&b), r(&gone)], ApprovalRule::Quorum, Some(2))
        .await?;
    remove(gone).await?;
    assert!(
        api.recheck_threshold(Recheck::new(r(&release)))
            .await?
            .is_some_and(|verdict| verdict.reachable)
    );

    let other = post().await?;
    let lone = user("lone").await?;
    other.request_approval(vec![r(&lone)], ApprovalRule::Any, None).await?;
    remove(lone).await?;
    let verdict = api
        .recheck_threshold(Recheck::new(r(&other)).closing_as(ApprovalStatus::Rejected))
        .await?
        .expect("a round");
    assert_eq!(verdict.closed_as, Some(ApprovalStatus::Rejected));
    assert_eq!(other.current_approval_status().await?, ApprovalStatus::Rejected);

    // A round without names is always reachable.
    let unnamed = post().await?;
    api.open_request(OpenRequest::new(r(&unnamed)).any()).await?;
    assert!(
        api.recheck_threshold(Recheck::new(r(&unnamed)))
            .await?
            .is_some_and(|verdict| verdict.reachable)
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_recheck_names_a_stage_that_can_no_longer_clear(_app: Application) -> laravel::Result<()> {
    let (a, gone) = (user("a").await?, user("gone").await?);
    let release = post().await?;
    release
        .request_staged_approval(
            vec![
                StageDefinition::new([r(&a)]).named("one"),
                StageDefinition::new([r(&gone)]).named("two"),
            ],
            true,
            None,
        )
        .await?;
    remove(gone).await?;
    let verdict = approvals()
        .await?
        .recheck_threshold(Recheck::new(r(&release)))
        .await?
        .expect("a round");
    assert!(!verdict.reachable);
    assert_eq!(verdict.stage.and_then(|stage| stage.name), Some("two".to_owned()));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn fingerprints_are_stamped_and_changes_reported(_app: Application) -> laravel::Result<()> {
    let (a, b) = (user("a").await?, user("b").await?);
    let invoice = versioned("amount:100").await?;
    let api = approvals().await?;
    assert!(!api.subject_changed(&r(&invoice)).await?);
    let opened = invoice
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Unanimous, None)
        .await?;
    assert_eq!(opened.subject_fingerprint.as_deref(), Some("amount:100"));
    let decision = a.approve(&r(&invoice), None).await?;
    assert_eq!(decision.subject_fingerprint.as_deref(), Some("amount:100"));
    let ask = api.ask(Ask::new(r(&invoice), r(&b))).await?;
    assert!(!api.subject_changed(&r(&invoice)).await?);

    let plain = post().await?;
    assert!(plain.approval_fingerprint().is_none());
    assert!(a.approve(&r(&plain), None).await?.subject_fingerprint.is_none());

    bump(invoice.clone(), "amount:999").await?;
    assert!(api.subject_changed(&r(&invoice)).await?);
    let events = event::fake();
    assert_eq!(api.void_if_changed(SubjectRounds::new(r(&invoice))).await?, 1);
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Cancelled);
    assert_eq!(approval(ask.id).await?.status, ApprovalStatus::Cancelled);
    events.assert_dispatched_where::<ApprovalRequestVoided>(|voided| {
        voided.request.id == opened.id && voided.opened_with == "amount:100" && voided.current == "amount:999"
    });
    assert!(matches!(
        b.approve(&r(&invoice), None).await,
        Err(ApprovalsError::ClosedRequest { .. })
    ));
    assert_eq!(api.void_if_changed(SubjectRounds::new(r(&invoice))).await?, 0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_changed_subject_takes_decisions_by_default(_app: Application) -> laravel::Result<()> {
    let reviewer = user("r").await?;
    let invoice = versioned("amount:100").await?;
    invoice
        .request_approval(vec![r(&reviewer)], ApprovalRule::Any, None)
        .await?;
    bump(invoice.clone(), "amount:5").await?;
    assert_eq!(
        reviewer
            .approve(&r(&invoice), None)
            .await?
            .subject_fingerprint
            .as_deref(),
        Some("amount:5")
    );
    assert!(invoice.is_approved().await?);
    Ok(())
}

fn create_refusing() -> Application {
    common::create_with(&[("APPROVALS_FINGERPRINT_ON_CHANGE", "refuse")])
}

#[laravel::test(app = create_refusing)]
async fn a_changed_subject_refuses_decisions_under_refuse(_app: Application) -> laravel::Result<()> {
    let reviewer = user("r").await?;
    let invoice = versioned("amount:100").await?;
    let opened = invoice
        .request_approval(vec![r(&reviewer)], ApprovalRule::Any, None)
        .await?;
    bump(invoice.clone(), "amount:5").await?;
    for result in [
        reviewer.approve(&r(&invoice), None).await.map(|_| ()),
        reviewer.reject(&r(&invoice), None).await.map(|_| ()),
        approvals()
            .await?
            .ask(Ask::new(r(&invoice), r(&reviewer)))
            .await
            .map(|_| ()),
        reviewer.toggle_approval(&r(&invoice)).await.map(|_| ()),
    ] {
        let error = result.expect_err("changed");
        assert!(
            matches!(&error, ApprovalsError::ChangedSubject { voided: false, .. }),
            "{error}"
        );
        assert!(error.to_string().contains("Void it with"), "{error}");
    }
    assert_eq!(Approval::query().count().await?, 0);
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Pending);

    // Standalone decisions are taken.
    let other = versioned("v1").await?;
    assert!(reviewer.approve(&r(&other), None).await.is_ok());
    Ok(())
}

fn create_voiding() -> Application {
    common::create_with(&[("APPROVALS_FINGERPRINT_ON_CHANGE", "void")])
}

#[laravel::test(app = create_voiding)]
async fn a_changed_subject_voids_the_round_under_void(_app: Application) -> laravel::Result<()> {
    let reviewer = user("r").await?;
    let invoice = versioned("amount:100").await?;
    let opened = invoice
        .request_approval(vec![r(&reviewer)], ApprovalRule::Any, None)
        .await?;
    bump(invoice.clone(), "amount:5").await?;
    let events = event::fake();
    let error = reviewer.approve(&r(&invoice), None).await.expect_err("voided");
    assert!(error.to_string().contains("the round was voided"), "{error}");
    assert_eq!(Approval::query().count().await?, 0);
    assert_eq!(round(opened.id).await?.status, ApprovalStatus::Cancelled);
    events.assert_dispatched_times::<ApprovalRequestVoided>(1);
    Ok(())
}

fn create_bad_fingerprint_mode() -> Application {
    common::configure()
        .with_env("APPROVALS_FINGERPRINT_ON_CHANGE", "sometimes")
        .create()
}

#[test]
#[should_panic(expected = "APPROVALS_FINGERPRINT_ON_CHANGE")]
fn an_unknown_fingerprint_mode_is_refused() {
    let _app = create_bad_fingerprint_mode();
}

#[laravel::test(app = common::create)]
async fn a_long_fingerprint_is_refused(_app: Application) -> laravel::Result<()> {
    let invoice = versioned(&"x".repeat(256)).await?;
    let error = invoice
        .request_approval(vec![r(&user("r").await?)], ApprovalRule::Any, None)
        .await
        .expect_err("too long");
    assert!(
        matches!(error, ApprovalsError::FingerprintTooLong { max: 255, .. }),
        "{error}"
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn flat_approvers_are_replaced(_app: Application) -> laravel::Result<()> {
    let (a, b, m, heavy) = (
        user("a").await?,
        user("b").await?,
        user("m").await?,
        common::weighted("h", 4).await?,
    );
    let release = post().await?;
    let api = approvals().await?;
    let opened = release
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Unanimous, None)
        .await?;
    a.approve(&r(&release), None).await?;
    let ask = api.ask(Ask::new(r(&release), r(&b))).await?;
    let events = event::fake();

    let replaced = api
        .replace_flat_approvers(ReplaceFlatApprovers::new(r(&release), [r(&m), r(&heavy), r(&m)]))
        .await?;
    assert_eq!(replaced.id, opened.id);
    let named = replaced.named_approvers();
    assert_eq!(named.len(), 3, "the decided approver stays, each new one once");
    assert!(named.iter().any(|approver| approver.matches(&r(&a))));
    assert_eq!(
        named
            .iter()
            .find(|approver| approver.matches(&r(&heavy)))
            .map(|approver| approver.weight),
        Some(4)
    );
    assert_eq!(approval(ask.id).await?.status, ApprovalStatus::Cancelled);
    events.assert_dispatched_where::<ApprovalApproversReplaced>(|event| {
        event.stage.is_none() && event.added.len() == 2 && event.removed.len() == 1
    });
    assert!(matches!(
        b.approve(&r(&release), None).await,
        Err(ApprovalsError::NotAnApprover { .. })
    ));

    for (approvers, check) in [(vec![], "NoReplacementApprovers"), (vec![r(&a)], "AlreadyDecidedRound")] {
        let error = api
            .replace_flat_approvers(ReplaceFlatApprovers::new(r(&release), approvers))
            .await
            .expect_err(check);
        assert!(format!("{error:?}").starts_with(check), "{error:?}");
    }
    // Two of three needed, one approved: with a quorum of one the decisions in settle it.
    let settling = post().await?;
    let mut quorum = settling
        .request_approval(vec![r(&a), r(&b)], ApprovalRule::Quorum, Some(2))
        .await?;
    a.approve(&r(&settling), None).await?;
    update!(quorum { quorum: Some(1) }).await?;
    let error = api
        .replace_flat_approvers(ReplaceFlatApprovers::new(r(&settling), [r(&m)]))
        .await
        .expect_err("would settle");
    assert!(error.to_string().contains("would settle approval request"), "{error}");

    let staged = post().await?;
    staged
        .request_staged_approval(vec![StageDefinition::new([r(&a)])], true, None)
        .await?;
    let error = api
        .replace_flat_approvers(ReplaceFlatApprovers::new(r(&staged), [r(&b)]))
        .await
        .expect_err("staged");
    assert!(matches!(error, ApprovalsError::Staged { .. }), "{error:?}");
    let nothing = post().await?;
    let error = api
        .replace_flat_approvers(ReplaceFlatApprovers::new(r(&nothing), [r(&b)]))
        .await
        .expect_err("no round");
    assert!(matches!(error, ApprovalsError::NoRound { .. }), "{error:?}");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn stage_approvers_are_replaced(_app: Application) -> laravel::Result<()> {
    let (e1, e2, p, m) = (user("e1").await?, user("e2").await?, user("p").await?, user("m").await?);
    let release = post().await?;
    let api = approvals().await?;
    release
        .request_staged_approval(
            vec![
                StageDefinition::new([r(&e1), r(&e2)]).named("engineering"),
                StageDefinition::new([r(&p)]).named("product"),
            ],
            true,
            None,
        )
        .await?;
    e1.approve(&r(&release), None).await?;
    let events = event::fake();
    api.replace_stage_approvers(ReplaceStageApprovers::new(r(&release), "engineering", [r(&m)]))
        .await?;
    events.assert_dispatched_times::<ApprovalStageOpened>(1);
    events.assert_dispatched_times::<ApprovalApproversReplaced>(1);
    events.assert_not_dispatched::<ApprovalRequestResolved>();
    assert!(e2.approve(&r(&release), None).await.is_err());
    m.approve(&r(&release), None).await?;
    assert_eq!(
        release.current_stage().await?.and_then(|stage| stage.name),
        Some("product".to_owned())
    );

    for (stage, check) in [("missing", "UnknownStage"), ("engineering", "StageNotOpen")] {
        let error = api
            .replace_stage_approvers(ReplaceStageApprovers::new(r(&release), stage, [r(&m)]))
            .await
            .expect_err(check);
        assert!(format!("{error:?}").starts_with(check), "{error:?}");
    }
    let error = api
        .replace_stage_approvers(ReplaceStageApprovers::new(r(&release), "engineering", [r(&m)]))
        .await
        .expect_err("settled");
    assert!(error.to_string().contains("has already settled (approved)"), "{error}");
    let error = api
        .replace_stage_approvers(ReplaceStageApprovers::new(r(&release), "product", []))
        .await
        .expect_err("empty");
    assert!(matches!(error, ApprovalsError::NoReplacementApprovers), "{error:?}");

    let flat = post().await?;
    flat.request_approval(vec![r(&p)], ApprovalRule::Any, None).await?;
    let error = api
        .replace_stage_approvers(ReplaceStageApprovers::new(r(&flat), "one", [r(&m)]))
        .await
        .expect_err("flat");
    assert!(matches!(error, ApprovalsError::NotStaged { .. }), "{error:?}");

    let later = post().await?;
    api.open_staged_request(OpenStagedRequest::new(
        r(&later),
        [
            StageDefinition::new([r(&p)]).named("one"),
            StageDefinition::new([r(&p)]).named("two"),
        ],
    ))
    .await?;
    let error = api
        .replace_stage_approvers(ReplaceStageApprovers::new(r(&later), "two", [r(&m)]))
        .await
        .expect_err("not open yet");
    assert!(matches!(error, ApprovalsError::StageNotOpen { .. }), "{error:?}");
    Ok(())
}
