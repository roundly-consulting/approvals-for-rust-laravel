//! Delegations: decisions on behalf of a delegator, time windows, revocation and scopes.

// Integer host keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use approvals_for_rust_laravel::events::{ApprovalDelegated, ApprovalDelegationRevoked};
use approvals_for_rust_laravel::models::ApprovalDelegation;
use approvals_for_rust_laravel::{
    ApprovalStatus, ApprovalsError, Delegate, GivesApprovals, OpenRequest, OpenStagedRequest, Recheck,
    RequiresApproval, StageDefinition, approvals,
};
use common::{post, r, team, user};
use laravel::event;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

#[laravel::test(app = common::create)]
async fn a_delegate_decides_on_behalf_of_the_delegator(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (boss, deputy, release) = (user("boss").await?, user("deputy").await?, post().await?);
    let delegation = boss.delegate_approvals_to(&r(&deputy), None, None, None).await?;
    assert!(delegation.is_active());
    assert!(!delegation.is_scoped());
    events.assert_dispatched::<ApprovalDelegated>();

    let approval = deputy.approve(&r(&release), None).await?;
    assert_eq!(approval.actor(), r(&boss));
    assert_eq!(approval.decider(), Some(r(&deputy)));
    assert!(approval.was_delegated());
    assert!(boss.has_approved(&r(&release)).await?);
    assert_eq!(boss.approval_delegations().await?.len(), 1);

    // It counts toward a round as the delegator.
    let other = post().await?;
    other
        .request_approval(
            vec![r(&boss)],
            approvals_for_rust_laravel::ApprovalRule::Unanimous,
            None,
        )
        .await?;
    deputy.approve(&r(&other), None).await?;
    assert!(other.is_approved().await?);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_time_window_bounds_the_delegation(app: Application) -> laravel::Result<()> {
    let (boss, deputy) = (user("boss").await?, user("deputy").await?);
    let now = Timestamp::now();
    boss.delegate_approvals_to(&r(&deputy), Some(now + 1.hours()), Some(now + 2.hours()), None)
        .await?;
    let first = post().await?;
    assert_eq!(
        deputy.approve(&r(&first), None).await?.actor(),
        r(&deputy),
        "not started yet"
    );

    app.travel(90.minutes());
    let second = post().await?;
    assert_eq!(deputy.approve(&r(&second), None).await?.actor(), r(&boss));

    app.travel(1.hours());
    let third = post().await?;
    assert_eq!(deputy.approve(&r(&third), None).await?.actor(), r(&deputy), "ended");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn revoking_ends_active_and_scheduled_delegations(_app: Application) -> laravel::Result<()> {
    let events = event::fake();
    let (boss, deputy, other) = (user("boss").await?, user("deputy").await?, user("other").await?);
    boss.delegate_approvals_to(&r(&deputy), None, None, None).await?;
    boss.delegate_approvals_to(&r(&other), Some(Timestamp::now() + 1.hours()), None, None)
        .await?;
    // An already-ended one is left alone.
    create!(ApprovalDelegation {
        delegator_type: "user",
        delegator_id: boss.id,
        delegate_type: "user",
        delegate_id: other.id,
        ends_at: Some(Timestamp::now() - 1.hours()),
    })
    .await?;
    assert_eq!(boss.revoke_approval_delegation(Some(&r(&deputy))).await?, 1);
    assert_eq!(boss.revoke_approval_delegation(None).await?, 1);
    assert_eq!(boss.revoke_approval_delegation(None).await?, 0);
    events.assert_dispatched_times::<ApprovalDelegationRevoked>(2);
    let release = post().await?;
    assert_eq!(deputy.approve(&r(&release), None).await?.actor(), r(&deputy));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn bad_delegations_are_refused(_app: Application) -> laravel::Result<()> {
    let (boss, deputy) = (user("boss").await?, user("deputy").await?);
    let error = boss
        .delegate_approvals_to(&r(&boss), None, None, None)
        .await
        .expect_err("self");
    assert!(matches!(error, ApprovalsError::SelfDelegation));
    let now = Timestamp::now();
    let error = boss
        .delegate_approvals_to(&r(&deputy), Some(now + 2.hours()), Some(now + 1.hours()), None)
        .await
        .expect_err("ends before it starts");
    assert!(matches!(error, ApprovalsError::DelegationEndsBeforeStart { .. }));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn delegations_are_read_back_through_the_api(_app: Application) -> laravel::Result<()> {
    let (boss, deputy) = (user("boss").await?, user("deputy").await?);
    let (team_a, team_b) = (team("a").await?, team("b").await?);
    let api = approvals().await?;
    let scoped = api
        .delegate(Delegate::new(r(&boss), r(&deputy)).within(r(&team_a)))
        .await?;
    assert_eq!(scoped.scope(), Some(r(&team_a)));
    assert!(scoped.is_scoped());
    let unscoped = api.delegate(Delegate::new(r(&boss), r(&deputy)).lasting(3600)).await?;
    assert_eq!(api.active_delegations(&r(&boss), None, None).await?.len(), 2);
    assert_eq!(
        api.active_delegations(&r(&boss), None, Some(&r(&team_a))).await?.len(),
        2
    );
    assert_eq!(
        api.active_delegations(&r(&boss), None, Some(&r(&team_b))).await?.len(),
        1
    );
    let found = api.delegation_for(&r(&deputy), None, Some(&r(&team_b))).await?;
    assert_eq!(found.map(|delegation| delegation.id), Some(unscoped.id));
    assert_eq!(api.delegations_of(&r(&boss)).await?.len(), 2);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_scoped_delegation_counts_only_in_its_scope(app: Application) -> laravel::Result<()> {
    let placement = common::bind_placement(&app);
    let (boss, deputy) = (user("boss").await?, user("deputy").await?);
    let (team_a, team_b) = (team("a").await?, team("b").await?);
    approvals()
        .await?
        .delegate(Delegate::new(r(&boss), r(&deputy)).within(r(&team_a)))
        .await?;

    let here = post().await?;
    placement.place(&r(&here), &r(&team_a));
    here.request_approval(
        vec![r(&boss)],
        approvals_for_rust_laravel::ApprovalRule::Unanimous,
        None,
    )
    .await?;
    let approval = deputy.approve(&r(&here), None).await?;
    assert_eq!((approval.actor(), approval.decider()), (r(&boss), Some(r(&deputy))));
    assert_eq!(here.current_approval_status().await?, ApprovalStatus::Approved);

    let elsewhere = post().await?;
    placement.place(&r(&elsewhere), &r(&team_b));
    elsewhere
        .request_approval(
            vec![r(&boss)],
            approvals_for_rust_laravel::ApprovalRule::Unanimous,
            None,
        )
        .await?;
    assert!(matches!(
        deputy.approve(&r(&elsewhere), None).await,
        Err(ApprovalsError::NotAnApprover { .. })
    ));
    assert!(deputy.reject(&r(&elsewhere), None).await.is_err());

    let nowhere = post().await?;
    nowhere
        .request_approval(
            vec![r(&boss)],
            approvals_for_rust_laravel::ApprovalRule::Unanimous,
            None,
        )
        .await?;
    assert!(deputy.approve(&r(&nowhere), None).await.is_err());

    let staged = post().await?;
    placement.place(&r(&staged), &r(&team_b));
    approvals()
        .await?
        .open_staged_request(OpenStagedRequest::new(r(&staged), [StageDefinition::new([r(&boss)])]))
        .await?;
    assert!(deputy.approve(&r(&staged), None).await.is_err());

    // On a round without names the deputy decides as itself.
    let open = post().await?;
    placement.place(&r(&open), &r(&team_b));
    approvals()
        .await?
        .open_request(OpenRequest::new(r(&open)).quorum(1))
        .await?;
    let own = deputy.approve(&r(&open), None).await?;
    assert_eq!(own.actor(), r(&deputy));
    assert!(!own.was_delegated());
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_unscoped_delegation_counts_in_every_scope(app: Application) -> laravel::Result<()> {
    let placement = common::bind_placement(&app);
    let (boss, deputy) = (user("boss").await?, user("deputy").await?);
    boss.delegate_approvals_to(&r(&deputy), None, None, None).await?;
    for team in [Some(team("a").await?), Some(team("b").await?), None] {
        let release = post().await?;
        if let Some(team) = &team {
            placement.place(&r(&release), &r(team));
        }
        release
            .request_approval(
                vec![r(&boss)],
                approvals_for_rust_laravel::ApprovalRule::Unanimous,
                None,
            )
            .await?;
        assert_eq!(deputy.approve(&r(&release), None).await?.actor(), r(&boss));
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn without_a_resolver_scopes_change_nothing(_app: Application) -> laravel::Result<()> {
    let (boss, deputy) = (user("boss").await?, user("deputy").await?);
    let team_a = team("a").await?;
    boss.delegate_approvals_to(&r(&deputy), None, None, Some(&r(&team_a)))
        .await?;
    let release = post().await?;
    release
        .request_approval(
            vec![r(&boss)],
            approvals_for_rust_laravel::ApprovalRule::Unanimous,
            None,
        )
        .await?;
    assert_eq!(deputy.approve(&r(&release), None).await?.actor(), r(&boss));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_delegate_withdraws_only_within_its_scope(app: Application) -> laravel::Result<()> {
    let placement = common::bind_placement(&app);
    let (boss, deputy, other) = (user("boss").await?, user("deputy").await?, user("other").await?);
    let (team_a, team_b) = (team("a").await?, team("b").await?);
    boss.delegate_approvals_to(&r(&deputy), None, None, Some(&r(&team_a)))
        .await?;
    let release = post().await?;
    placement.place(&r(&release), &r(&team_a));
    release
        .request_approval(
            vec![r(&boss), r(&other)],
            approvals_for_rust_laravel::ApprovalRule::Unanimous,
            None,
        )
        .await?;
    deputy.approve(&r(&release), None).await?;

    placement.place(&r(&release), &r(&team_b));
    assert!(deputy.cancel_approval(&r(&release), None).await?.is_none());
    placement.place(&r(&release), &r(&team_a));
    let withdrawn = deputy.cancel_approval(&r(&release), None).await?.expect("withdrawn");
    assert_eq!(withdrawn.status, ApprovalStatus::Cancelled);
    Ok(())
}

#[laravel::test(app = common::create_gated)]
async fn the_recheck_ignores_out_of_scope_delegates(app: Application) -> laravel::Result<()> {
    let placement = common::bind_placement(&app);
    let (blocked, deputy) = (user("blocked").await?, user("deputy").await?);
    common::block(&app, vec![r(&blocked)]);
    let (team_a, team_b) = (team("a").await?, team("b").await?);
    blocked
        .delegate_approvals_to(&r(&deputy), None, None, Some(&r(&team_a)))
        .await?;
    let (elsewhere, here) = (post().await?, post().await?);
    placement.place(&r(&elsewhere), &r(&team_b));
    placement.place(&r(&here), &r(&team_a));
    for subject in [&elsewhere, &here] {
        subject
            .request_approval(
                vec![r(&blocked)],
                approvals_for_rust_laravel::ApprovalRule::Unanimous,
                None,
            )
            .await?;
    }
    let api = approvals().await?;
    let verdict = api
        .recheck_threshold(Recheck::new(r(&elsewhere)))
        .await?
        .expect("a round");
    assert!(!verdict.reachable);
    let verdict = api.recheck_threshold(Recheck::new(r(&here))).await?.expect("a round");
    assert!(verdict.reachable);
    Ok(())
}
