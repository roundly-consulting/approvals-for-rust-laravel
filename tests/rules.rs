//! Who may decide: exclusions, the decision gate, and workflow presets.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::Arc;

use approvals_for_rust_laravel::events::ApprovalApproved;
use approvals_for_rust_laravel::models::{Approval, ApprovalRequest};
use approvals_for_rust_laravel::{
    ApprovalRule, ApprovalStatus, ApprovalsError, Approve, Ask, Cancel, DecisionGate, Delegate, GivesApprovals,
    OpenRequest, OpenStagedRequest, OpenWorkflowRequest, RequiresApproval, StageDefinition, WorkflowPreset,
    WorkflowStagePreset, approvals,
};
use common::{post, r, user};
use laravel::event;
use laravel::testing::prelude::*;

const WORKFLOWS: &str = r#"{
    "payout": {"rule": "quorum", "quorum": 2, "required_approvers": 3, "expiry": 86400},
    "release": {"stages": [
        {"rule": "unanimous", "required_approvers": 2, "name": "engineering"},
        {"rule": "any", "required_approvers": 1, "name": "product"}
    ]},
    "solo": {"stages": [{"rule": "any", "required_approvers": 1}]}
}"#;

fn create_with_workflows() -> Application {
    common::create_with(&[("APPROVALS_WORKFLOWS", WORKFLOWS)])
}

#[laravel::test(app = common::create)]
async fn excluded_actors_are_stored_once_and_refused(_app: Application) -> laravel::Result<()> {
    let (a, requester) = (user("a").await?, user("requester").await?);
    let release = post().await?;
    let api = approvals().await?;
    let round = api
        .open_request(
            OpenRequest::new(r(&release))
                .excluding([r(&requester), r(&requester)])
                .any(),
        )
        .await?;
    assert_eq!(round.excluded().len(), 1);
    let plain = api
        .open_request(OpenRequest::new(r(&post().await?)).from([r(&a)]))
        .await?;
    assert!(plain.excluded_approvers.is_none());

    for result in [
        api.approve(Approve::new(r(&release), r(&requester))).await.map(|_| ()),
        api.reject(approvals_for_rust_laravel::Reject::new(r(&release), r(&requester)))
            .await
            .map(|_| ()),
        api.ask(Ask::new(r(&release), r(&requester))).await.map(|_| ()),
    ] {
        let error = result.expect_err("excluded");
        assert!(error.to_string().contains("is excluded from deciding"), "{error}");
    }
    assert!(a.approve(&r(&release), None).await.is_ok());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn exclusions_reach_delegations(_app: Application) -> laravel::Result<()> {
    let (boss, requester, deputy) = (user("boss").await?, user("requester").await?, user("deputy").await?);
    let api = approvals().await?;
    api.delegate(Delegate::new(r(&boss), r(&requester))).await?;
    let release = post().await?;
    api.open_request(
        OpenRequest::new(r(&release))
            .excluding([r(&requester)])
            .from([r(&boss)]),
    )
    .await?;
    let error = requester
        .approve(&r(&release), None)
        .await
        .expect_err("excluded delegate");
    assert!(error.to_string().contains("is excluded from deciding"), "{error}");
    assert_eq!(Approval::query().count().await?, 0);

    // A delegate can't decide for an excluded principal.
    api.delegate(Delegate::new(r(&requester), r(&deputy))).await?;
    let unnamed = post().await?;
    api.open_request(OpenRequest::new(r(&unnamed)).excluding([r(&requester)]).any())
        .await?;
    let error = deputy
        .approve(&r(&unnamed), None)
        .await
        .expect_err("excluded principal");
    assert!(error.to_string().contains("cannot decide on behalf of"), "{error}");

    // …but decides for the named one when it holds both delegations.
    api.delegate(Delegate::new(r(&boss), r(&deputy))).await?;
    let both = post().await?;
    api.open_request(OpenRequest::new(r(&both)).excluding([r(&requester)]).from([r(&boss)]))
        .await?;
    let approval = deputy.approve(&r(&both), None).await?;
    assert_eq!((approval.actor(), approval.decider()), (r(&boss), Some(r(&deputy))));
    Ok(())
}

#[laravel::test(app = create_with_workflows)]
async fn an_excluded_actor_cant_be_named_anywhere(_app: Application) -> laravel::Result<()> {
    let (a, requester) = (user("a").await?, user("requester").await?);
    let release = post().await?;
    let api = approvals().await?;
    let error = api
        .open_request(
            OpenRequest::new(r(&release))
                .excluding([r(&requester)])
                .from([r(&requester)]),
        )
        .await
        .expect_err("named");
    assert!(error.to_string().contains("is excluded from deciding"), "{error}");
    let error = api
        .open_staged_request(
            OpenStagedRequest::new(
                r(&release),
                [StageDefinition::new([r(&a)]), StageDefinition::new([r(&requester)])],
            )
            .excluding([r(&requester)]),
        )
        .await
        .expect_err("named in a stage");
    assert!(error.to_string().contains("is excluded from deciding"), "{error}");
    assert!(release.approval_requests().await?.is_empty());

    let staged = post().await?;
    api.open_staged_request(
        OpenStagedRequest::new(r(&staged), [StageDefinition::new([]).any().requiring(1)]).excluding([r(&requester)]),
    )
    .await?;
    let flat_preset = post().await?;
    api.open_workflow_request(
        OpenWorkflowRequest::new(r(&flat_preset), "payout")
            .group([r(&a), r(&user("b").await?), r(&user("c").await?)])
            .excluding([r(&requester)]),
    )
    .await?;
    let staged_preset = post().await?;
    api.open_workflow_request(
        OpenWorkflowRequest::new(r(&staged_preset), "solo")
            .group([])
            .excluding([r(&requester)]),
    )
    .await?;
    for subject in [&staged, &flat_preset, &staged_preset] {
        let error = requester.approve(&r(subject), None).await.expect_err("excluded");
        assert!(error.to_string().contains("is excluded"), "{error}");
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_resolver_excludes_authors(app: Application) -> laravel::Result<()> {
    let (author, reviewer) = (user("author").await?, user("reviewer").await?);
    let (standalone, in_round) = (post().await?, post().await?);
    let round = approvals()
        .await?
        .open_request(OpenRequest::new(r(&in_round)).from([r(&reviewer)]))
        .await?;
    // An excluded actor still withdraws a decision it holds.
    author.approve(&r(&standalone), None).await?;
    let authors = common::bind_authors(&app);
    assert!(author.cancel_approval(&r(&standalone), None).await?.is_some());

    authors.author(&r(&standalone), &r(&author));
    authors.author(&r(&in_round), &r(&author));
    let events = event::fake();
    assert!(
        author
            .approve(&r(&standalone), None)
            .await
            .expect_err("author")
            .to_string()
            .contains("is excluded")
    );
    assert!(
        author
            .approve(&r(&in_round), None)
            .await
            .expect_err("author")
            .to_string()
            .contains("is excluded")
    );
    assert_eq!(
        reviewer.approve(&r(&in_round), None).await?.status,
        ApprovalStatus::Approved
    );
    events.assert_dispatched_times::<ApprovalApproved>(1);
    assert!(authors.calls().contains(&Some(round.id)));

    // Naming the author is refused when a round opens, asked without a round.
    let invoice = post().await?;
    authors.author(&r(&invoice), &r(&author));
    let before = authors.calls().len();
    let error = invoice
        .request_approval(vec![r(&author), r(&reviewer)], ApprovalRule::Unanimous, None)
        .await
        .expect_err("author named");
    assert!(error.to_string().contains("cannot be named as an approver"), "{error}");
    assert_eq!(authors.calls()[before], None);

    // Approvables it names nobody for are left alone.
    assert!(reviewer.approve(&r(&post().await?), None).await.is_ok());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_resolver_blocks_a_delegate_of_an_excluded_principal(app: Application) -> laravel::Result<()> {
    let authors = common::bind_authors(&app);
    let (author, deputy, other) = (user("author").await?, user("deputy").await?, user("other").await?);
    let invoice = post().await?;
    invoice
        .request_approval(vec![r(&author), r(&other)], ApprovalRule::Unanimous, None)
        .await?;
    authors.author(&r(&invoice), &r(&author));
    author.delegate_approvals_to(&r(&deputy), None, None, None).await?;
    let error = deputy
        .approve(&r(&invoice), None)
        .await
        .expect_err("excluded principal");
    assert!(error.to_string().contains("cannot decide on behalf of"), "{error}");
    assert!(author.approve(&r(&invoice), None).await.is_err());
    assert_eq!(Approval::query().count().await?, 0);
    Ok(())
}

#[laravel::test(app = common::create_gated)]
async fn the_gate_refuses_every_decision_path(app: Application) -> laravel::Result<()> {
    let (blocked, allowed) = (user("blocked").await?, user("allowed").await?);
    common::block(&app, vec![r(&blocked)]);
    let release = post().await?;
    let api = approvals().await?;
    let error = blocked.approve(&r(&release), None).await.expect_err("gated");
    assert!(matches!(error, ApprovalsError::NotAuthorized(_)), "{error}");
    assert!(blocked.reject(&r(&release), None).await.is_err());
    assert!(blocked.toggle_approval(&r(&release)).await.is_err());
    assert!(api.ask(Ask::new(r(&release), r(&blocked))).await.is_err());
    assert!(api.cancel(Cancel::new(r(&release), r(&blocked))).await.is_err());
    assert_eq!(Approval::query().count().await?, 0);
    assert!(allowed.toggle_approval(&r(&release)).await?);
    assert!(allowed.has_approved(&r(&release)).await?);
    Ok(())
}

fn create_with_ability() -> Application {
    common::configure()
        .with_envs([
            ("APPROVALS_AUTHORIZATION", "yes"),
            ("APPROVALS_AUTHORIZATION_ABILITY", "sign-off"),
        ])
        .with_services(|app| {
            app.instance_as(Arc::new(common::Blocking(Vec::new())) as Arc<dyn DecisionGate>);
        })
        .create()
}

#[laravel::test(app = create_with_ability)]
async fn the_gate_hears_the_configured_ability(_app: Application) -> laravel::Result<()> {
    // The fixture gate allows only `decide-approval`.
    let ada = user("ada").await?;
    assert!(ada.approve(&r(&post().await?), None).await.is_err());
    Ok(())
}

#[laravel::test(app = create_with_workflows)]
async fn a_flat_preset_opens_a_round(_app: Application) -> laravel::Result<()> {
    let (a, b, c) = (user("a").await?, user("b").await?, user("c").await?);
    let budget = post().await?;
    let api = approvals().await?;
    let preset = api.preset("payout")?;
    assert_eq!(
        (preset.rule, preset.quorum, preset.expiry),
        (ApprovalRule::Quorum, Some(2), Some(86_400))
    );
    let request = api
        .open_workflow_request(OpenWorkflowRequest::new(r(&budget), "payout").group([r(&a), r(&b), r(&c)]))
        .await?;
    assert_eq!(
        (
            request.rule,
            request.quorum,
            request.required_approvers,
            request.workflow.as_deref()
        ),
        (ApprovalRule::Quorum, Some(2), Some(3), Some("payout"))
    );
    assert!(request.expires_at.is_some());
    a.approve(&r(&budget), None).await?;
    b.approve(&r(&budget), None).await?;
    assert!(budget.is_approved().await?);
    Ok(())
}

#[laravel::test(app = create_with_workflows)]
async fn a_staged_preset_opens_a_round(_app: Application) -> laravel::Result<()> {
    let (eng1, eng2, product) = (user("e1").await?, user("e2").await?, user("p").await?);
    let release = post().await?;
    let api = approvals().await?;
    let request = api
        .open_workflow_request(
            OpenWorkflowRequest::new(r(&release), "release")
                .group([r(&eng1), r(&eng2)])
                .group([r(&product)])
                .expiring_at(laravel::time::Timestamp::now() + 24.hours()),
        )
        .await?;
    assert!(request.staged);
    assert!(request.expires_at.is_some());
    eng1.approve(&r(&release), None).await?;
    eng2.approve(&r(&release), None).await?;
    assert_eq!(
        release.current_stage().await?.and_then(|stage| stage.name),
        Some("product".to_owned())
    );
    product.approve(&r(&release), None).await?;
    assert!(release.is_approved().await?);

    // The wrong number of groups, and an unknown preset, are refused.
    let other = post().await?;
    let error = api
        .open_workflow_request(OpenWorkflowRequest::new(r(&other), "release").group([r(&eng1)]))
        .await
        .expect_err("one group for two stages");
    assert!(
        matches!(
            error,
            ApprovalsError::UnknownWorkflow(_) | ApprovalsError::InvalidWorkflow { .. }
        ),
        "{error}"
    );
    let error = api
        .open_workflow_request(OpenWorkflowRequest::new(r(&other), "missing"))
        .await
        .expect_err("unknown");
    assert!(matches!(error, ApprovalsError::UnknownWorkflow(_)), "{error}");
    assert_eq!(
        ApprovalRequest::query()
            .filter(ApprovalRequest::of(&r(&other)))
            .count()
            .await?,
        0
    );
    Ok(())
}

fn create_with_bad_workflows() -> Application {
    common::create_with(&[(
        "APPROVALS_WORKFLOWS",
        r#"{"broken": {"stages": [{"rule": "any"}]}, "quorum": {"rule": "quorum", "quorum": "two"},
            "rule": {"rule": "nonsense"}, "scalar": "not-an-array", "empty": {"stages": []}}"#,
    )])
}

#[laravel::test(app = create_with_bad_workflows)]
async fn malformed_presets_are_refused(_app: Application) -> laravel::Result<()> {
    let api = approvals().await?;
    for name in ["broken", "quorum", "rule", "scalar", "empty"] {
        let error = api.preset(name).expect_err(name);
        assert!(
            matches!(error, ApprovalsError::InvalidWorkflow { .. }),
            "{name}: {error}"
        );
    }
    Ok(())
}

fn create_with_defined_workflow() -> Application {
    common::configure()
        .with_config(|config, _env| {
            config
                .section_mut::<approvals_for_rust_laravel::ApprovalsConfig>()
                .workflows
                .define(
                    WorkflowPreset::staged("code", [WorkflowStagePreset::new(ApprovalRule::Any, 1).named("review")])
                        .continue_on_rejection(),
                )
                .define(WorkflowPreset::flat("fast").rule(ApprovalRule::Any, None));
        })
        .create()
}

#[laravel::test(app = create_with_defined_workflow)]
async fn presets_defined_in_code_open_rounds(_app: Application) -> laravel::Result<()> {
    let api = approvals().await?;
    let reviewer = user("r").await?;
    let subject = post().await?;
    let round = api
        .open_workflow_request(OpenWorkflowRequest::new(r(&subject), "code").group([r(&reviewer)]))
        .await?;
    assert!(round.staged && !round.reject_on_stage_rejection);
    let fast = post().await?;
    api.open_workflow_request(OpenWorkflowRequest::new(r(&fast), "fast").approver(r(&reviewer)))
        .await?;
    reviewer.approve(&r(&fast), None).await?;
    assert!(fast.is_approved().await?);
    Ok(())
}
