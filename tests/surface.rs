//! The smaller surface: factories, model helpers, enums, settings, keys, and the fake's reads and
//! failure messages.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use approvals_for_rust_laravel::events::{ApprovalRoundOpened, ApprovalStatusChanged, StatusSubject};
use approvals_for_rust_laravel::models::{
    Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage,
};
use approvals_for_rust_laravel::{
    ApprovalOperation, ApprovalRule, ApprovalStatus, ApprovalsApi, ApprovalsConfig, ApprovalsError, ApprovalsFake,
    ApprovalsServiceProvider, ConfirmationRefusal, ConfirmationStatus, FingerprintMode, Flag, GivesApprovals, Lifetime,
    OpenRequest, OpenStagedRequest, OpenWorkflowRequest, RequestConfirmation, StageDefinition, Workflows, approvals,
};
use common::{post, r, team, user};
use laravel::event;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::json;

fn panics(check: impl FnOnce()) -> String {
    catch_unwind(AssertUnwindSafe(check))
        .err()
        .and_then(|payload| {
            payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        })
        .unwrap_or_default()
}

#[laravel::test(app = common::create)]
async fn every_model_has_a_factory(_app: Application) -> laravel::Result<()> {
    let approval = Approval::factory().create().await?;
    assert_eq!(
        (approval.status, approval.live, approval.decision_scope.as_str()),
        (ApprovalStatus::Approved, Some(true), "")
    );
    let request = ApprovalRequest::factory().create().await?;
    assert_eq!(request.status, ApprovalStatus::Pending);
    let stage = ApprovalRequestStage::factory().create().await?;
    assert!(stage.is_open());
    let delegation = ApprovalDelegation::factory().create().await?;
    assert!(delegation.is_active());
    let confirmation = ApprovalConfirmation::factory().create().await?;
    assert!(confirmation.is_pending() && !confirmation.is_overdue());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_models_answer_without_a_query(_app: Application) -> laravel::Result<()> {
    let (boss, deputy, reviewer) = (user("boss").await?, user("deputy").await?, user("r").await?);
    let scope = team("t").await?;
    let api = approvals().await?;
    let mut delegation = boss
        .delegate_approvals_to(&r(&deputy), None, None, Some(&r(&scope)))
        .await?;
    assert_eq!((delegation.delegator(), delegation.delegate()), (r(&boss), r(&deputy)));
    assert!(delegation.counts_within(Some(&r(&scope))));
    assert!(!delegation.counts_within(None));
    assert_eq!(
        ApprovalDelegation::query()
            .filter(ApprovalDelegation::to_delegate(&r(&deputy)) & ApprovalDelegation::within(Some(&r(&scope))))
            .count()
            .await?,
        1
    );
    let error = delegation
        .revoke(Some(Timestamp::now() + 1.hours()))
        .await
        .expect_err("future");
    assert!(matches!(error, ApprovalsError::FutureRevocation { .. }));
    assert!(error.to_string().contains("+00:00"), "{error}");
    delegation.revoke(None).await?;
    assert!(!delegation.is_active());
    delegation.trash().await?;
    assert!(api.delegations_of(&r(&boss)).await?.is_empty());

    let release = post().await?;
    let round = api
        .open_staged_request(OpenStagedRequest::new(
            r(&release),
            [StageDefinition::new([r(&reviewer)]).named("review")],
        ))
        .await?;
    let mut stage = api.current_stage(&r(&release)).await?.expect("open");
    assert!(stage.has_named_approver(&r(&reviewer)) && !stage.has_named_approver(&r(&boss)));
    assert_eq!(stage.named_approvers().len(), 1);
    assert_eq!(stage.decisions().count().await?, 0);
    assert_eq!(round.decisions().count().await?, 0);
    assert!(round.belongs_to(&r(&release)));
    assert_eq!(round.reported_status(), ApprovalStatus::Pending);
    stage.trash().await?;

    let confirmation = api
        .request_confirmation(RequestConfirmation::new(r(&release), r(&reviewer), "h"))
        .await?;
    assert_eq!(
        (confirmation.subject(), confirmation.person()),
        (r(&release), r(&reviewer))
    );
    assert!(confirmation.matches_payload("h") && !confirmation.matches_payload("H"));
    assert_eq!(
        ApprovalConfirmation::query()
            .filter(ApprovalConfirmation::for_subject(&r(&release)))
            .count()
            .await?,
        1
    );

    let decision = reviewer.approve(&r(&post().await?), None).await?;
    assert_eq!(decision.actor(), r(&reviewer));
    assert!(decision.is_in_force() && !decision.was_delegated() && decision.decider().is_none());
    assert_eq!(
        Approval::query()
            .filter(
                Approval::by_actor(&r(&reviewer)) & Approval::with_status(ApprovalStatus::Approved) & Approval::kept()
            )
            .count()
            .await?,
        1
    );
    assert_eq!(
        Approval::query()
            .filter(Approval::decided_by(&r(&deputy)))
            .count()
            .await?,
        0
    );
    // A key that isn't an integer matches nothing.
    assert_eq!(
        Approval::query()
            .filter(Approval::on(&ModelRef::new("post", "x")))
            .count()
            .await?,
        0
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn keys_must_be_integers(_app: Application) -> laravel::Result<()> {
    let api = approvals().await?;
    let error = api
        .open_request(OpenRequest::new(ModelRef::new("post", "abc")).any())
        .await
        .expect_err("not an integer key");
    assert!(matches!(error, ApprovalsError::UnsupportedKey(_)), "{error:?}");
    // A numeric string key is read as its integer.
    let release = post().await?;
    let opened = api
        .open_request(OpenRequest::new(ModelRef::new("post", release.id.to_string())).any())
        .await?;
    assert!(opened.belongs_to(&r(&release)));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn status_events_name_their_subject(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (a, release) = (user("a").await?, post().await?);
    release_round(&release, &a).await?;
    a.approve(&r(&release), None).await?;
    let changed = events.dispatched::<ApprovalStatusChanged>();
    let round = changed
        .iter()
        .find_map(|event| event.subject.request().cloned())
        .expect("a round");
    let decision = changed
        .iter()
        .find_map(|event| event.subject.approval().cloned())
        .expect("a decision");
    assert_eq!(StatusSubject::Request(round.clone()).id(), round.id);
    assert!(StatusSubject::Approval(decision.clone()).request().is_none());
    assert!(StatusSubject::Request(round).approval().is_none());
    let opened = events.dispatched::<ApprovalRoundOpened>();
    assert_eq!(opened.first().and_then(|event| event.subject()), Some(r(&release)));
    Ok(())
}

async fn release_round(release: &common::Post, approver: &common::User) -> laravel::Result<ApprovalRequest> {
    Ok(approvals()
        .await?
        .open_request(OpenRequest::new(r(release)).from([r(approver)]).any())
        .await?)
}

#[test]
fn the_enums_read_and_write_their_stored_values() {
    assert_eq!(ApprovalStatus::Expired.to_string(), "expired");
    assert_eq!(ApprovalRule::Weighted.to_string(), "weighted");
    assert!(ApprovalRule::Quorum.is_weighted() && !ApprovalRule::Any.is_weighted());
    assert_eq!(ApprovalRule::from_value("nonsense"), None);
    assert_eq!(ConfirmationStatus::Declined.as_str(), "declined");
    assert!(ConfirmationStatus::Expired.is_final() && !ConfirmationStatus::Pending.is_final());
    assert_eq!(ConfirmationRefusal::Expired.code(), "expired");
    assert_eq!(FingerprintMode::Void.to_string(), "void");
    assert_eq!(FingerprintMode::from("refuse"), FingerprintMode::Refuse);
    assert!("sometimes".parse::<FingerprintMode>().is_err());
    assert_ne!(
        panics(|| {
            let _ = FingerprintMode::from("sometimes");
        }),
        ""
    );
    assert!(!ApprovalStatus::Approved.can_transition_to(ApprovalStatus::Pending));
}

#[test]
fn the_settings_print_and_parse() {
    assert_eq!(Flag::from("on").to_string(), "true");
    assert_ne!(
        panics(|| {
            let _ = Flag::from("perhaps");
        }),
        ""
    );
    assert_eq!(Lifetime::from("60").to_string(), "60");
    assert_eq!(Lifetime::from(" ").to_string(), "");
    assert_ne!(
        panics(|| {
            let _ = Lifetime::from("soon");
        }),
        ""
    );
    let mut workflows = Workflows::from(r#"{"b": {"rule": "any"}}"#);
    workflows.configure("a", json!({"rule": "unanimous"}));
    assert_eq!(workflows.names(), vec!["a".to_owned(), "b".to_owned()]);
    assert_eq!(workflows.to_string(), "a, b");
    assert_eq!(Workflows::from("[]").names(), Vec::<String>::new());
    assert_ne!(
        panics(|| {
            let _ = Workflows::from("{");
        }),
        ""
    );
    assert!(format!("{:?}", ApprovalsServiceProvider::new().approver::<common::User>()).contains("models: 1"));
}

#[laravel::test(app = common::create)]
async fn the_current_settings_are_read_back(_app: Application) -> laravel::Result<()> {
    approvals().await?;
    let config = ApprovalsConfig::current();
    assert!(config.run_migrations);
    assert_eq!(config.confirmation_expiry, Lifetime(Some(900)));
    assert!(config.validate().is_ok());
    Ok(())
}

fn create_with_spellings() -> Application {
    common::create_with(&[(
        "APPROVALS_WORKFLOWS",
        r#"{
            "yes": {"stages": [{"rule": "any", "required_approvers": 1, "name": ""}], "reject_on_stage_rejection": "no"},
            "one": {"stages": [{"rule": "any", "required_approvers": 1}], "reject_on_stage_rejection": 1},
            "float": {"stages": [{"rule": "any", "required_approvers": 1}], "reject_on_stage_rejection": 0.0},
            "bad": {"stages": [{"rule": "any", "required_approvers": 1}], "reject_on_stage_rejection": "maybe"},
            "name": {"stages": [{"rule": "any", "required_approvers": 1, "name": 5}]},
            "expiry": {"rule": "any", "expiry": 0},
            "blank": {"rule": "", "quorum": "", "required_approvers": "", "expiry": ""}
        }"#,
    )])
}

#[laravel::test(app = create_with_spellings)]
async fn preset_values_follow_the_php_rules(_app: Application) -> laravel::Result<()> {
    let api = approvals().await?;
    assert!(!api.preset("yes")?.reject_on_stage_rejection);
    assert!(api.preset("one")?.reject_on_stage_rejection);
    assert!(!api.preset("float")?.reject_on_stage_rejection);
    for name in ["bad", "name", "expiry"] {
        let error = api.preset(name).expect_err(name);
        assert!(
            matches!(error, ApprovalsError::InvalidWorkflow { .. }),
            "{name}: {error}"
        );
    }
    let blank = api.preset("blank")?;
    assert_eq!(
        (blank.rule, blank.quorum, blank.expiry),
        (ApprovalRule::Unanimous, None, None)
    );
    Ok(())
}

#[laravel::test(app = create_with_spellings)]
async fn the_fake_forwards_every_read(app: Application) -> laravel::Result<()> {
    let fake = Arc::new(ApprovalsFake::default());
    app.swap_as(fake.clone() as Arc<dyn ApprovalsApi>);
    let (a, b) = (user("a").await?, user("b").await?);
    let release = post().await?;
    let api = approvals().await?;
    api.open_staged_request(OpenStagedRequest::new(r(&release), [StageDefinition::new([r(&a)])]))
        .await?;
    let preset = post().await?;
    api.open_workflow_request(OpenWorkflowRequest::new(r(&preset), "one").group([r(&b)]))
        .await?;
    fake.assert_opened(&r(&preset), Some("one"));
    a.approve(&r(&release), None).await?;
    assert!(api.is_approved_by(&r(&release), &r(&a)).await?);
    assert!(!api.is_rejected_by(&r(&release), &r(&a)).await?);
    assert!(!api.has_pending(&r(&release)).await?);
    assert_eq!(api.approval_count(&r(&release)).await?, 1);
    assert!(api.pending_approvals(&r(&release)).await?.is_empty());
    assert_eq!(api.approvals_of(&r(&release)).await?.len(), 1);
    assert_eq!(api.approvals_by(&r(&a)).await?.len(), 1);
    assert!(api.approval_for(&r(&a), &r(&release)).await?.is_some());
    assert_eq!(api.status(&r(&release)).await?, ApprovalStatus::Approved);
    assert!(!api.subject_changed(&r(&release)).await?);
    assert!(api.progress(&r(&release)).await?.is_some());
    assert!(api.current_stage(&r(&preset)).await?.is_some());
    assert_eq!(api.requests_of(&r(&release)).await?.len(), 1);
    assert!(api.active_delegations(&r(&a), None, None).await?.is_empty());
    assert!(api.delegations_of(&r(&a)).await?.is_empty());
    assert!(api.delegation_for(&r(&b), None, None).await?.is_none());
    assert!(api.pending_confirmations_for(&r(&a)).await?.is_empty());
    assert!(api.confirmations_for(&r(&release)).await?.is_empty());
    assert!(api.preset("one").is_ok());
    assert_eq!(fake.recorded().len(), 3);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_explains_each_failed_assertion(_app: Application) -> laravel::Result<()> {
    let fake = ApprovalsFake::default();
    let (a, release) = (r(&user("a").await?), r(&post().await?));
    for (check, message) in [
        (
            Box::new(|| fake.assert_approved(&release, Some(&a))) as Box<dyn FnOnce()>,
            "to be approved by the given actor",
        ),
        (
            Box::new(|| fake.assert_opened(&release, Some("payout"))),
            "from the [payout] workflow",
        ),
        (
            Box::new(|| fake.assert_round_opened_where(|_, _| true)),
            "matching the callback",
        ),
        (Box::new(|| fake.assert_delegated(&a, None)), "delegat"),
        (Box::new(|| fake.assert_revoked(&a, Some(&a))), "revok"),
        (Box::new(|| fake.assert_expired(Some(2), Some("post"))), "expir"),
        (
            Box::new(|| fake.assert_closed(&release, Some(ApprovalStatus::Expired))),
            "expired",
        ),
        (
            Box::new(|| fake.assert_approvers_replaced(&release, Some("one"))),
            "replaced",
        ),
        (Box::new(|| fake.assert_voided(&release)), "voided"),
        (
            Box::new(|| fake.assert_rechecked(&release, Some(ApprovalStatus::Rejected))),
            "[rejected]",
        ),
        (
            Box::new(|| fake.assert_confirmation_requested(&release, None)),
            "confirm",
        ),
        (Box::new(|| fake.assert_confirmed(&release, None)), "confirm"),
        (Box::new(|| fake.assert_declined(&release, None)), "declin"),
        (Box::new(|| fake.assert_confirmations_expired(Some(1))), "expir"),
    ] {
        let failure = panics(check);
        assert!(failure.to_lowercase().contains(&message.to_lowercase()), "{failure}");
    }
    assert!(fake.recorded_of(ApprovalOperation::Approve).is_empty());
    Ok(())
}
