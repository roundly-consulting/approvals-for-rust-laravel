//! Decisions racing a resolution: the 2026-12-15 chat review. A decision must never land in a
//! stage that settled while it was being written, nor a round close on a decision withdrawn
//! meanwhile.

#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use approvals_for_rust_laravel::models::ApprovalRequest;
use approvals_for_rust_laravel::{
    ApprovalStatus, Approve, RequiresApproval, ResolvesExcludedApprovers, StageDefinition, approvals,
};
use common::{post, r, user};
use laravel::testing::prelude::*;
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

/// On its first call within a round, has `other` approve `subject` first: the call comes from
/// inside the actor's decision, after its stage was chosen and before its write.
struct ApprovesFirst {
    subject: ModelRef,
    other: ModelRef,
    done: AtomicBool,
}

#[async_trait]
impl ResolvesExcludedApprovers for ApprovesFirst {
    async fn excluded_approvers(
        &self,
        _approvable: &ModelRef,
        request: Option<&ApprovalRequest>,
    ) -> laravel::Result<Vec<ModelRef>> {
        if request.is_some() && !self.done.swap(true, Ordering::SeqCst) {
            approvals()
                .await?
                .approve(Approve::new(self.subject.clone(), self.other.clone()))
                .await?;
        }
        Ok(Vec::new())
    }
}

#[laravel::test(app = common::create)]
async fn a_decision_never_lands_in_a_stage_that_settled_meanwhile(app: Application) -> laravel::Result<()> {
    let (a, b, c) = (user("a").await?, user("b").await?, user("c").await?);
    let release = post().await?;
    release
        .request_staged_approval(
            vec![
                StageDefinition::new([r(&a), r(&b)]).any(),
                StageDefinition::new([r(&a), r(&c)]),
            ],
            true,
            None,
        )
        .await?;
    app.swap_as(Arc::new(ApprovesFirst {
        subject: r(&release),
        other: r(&b),
        done: AtomicBool::new(false),
    }) as Arc<dyn ResolvesExcludedApprovers>);

    // B's approval settles stage one and opens stage two while A's decision is under way.
    let decision = approvals().await?.approve(Approve::new(r(&release), r(&a))).await?;
    let second = release.current_stage().await?.expect("stage two is open");
    assert_eq!(second.position, 2);
    assert_eq!(
        decision.approval_request_stage_id,
        Some(second.id),
        "A's decision counts in the stage now open"
    );
    approvals().await?.approve(Approve::new(r(&release), r(&c))).await?;
    assert_eq!(release.current_approval_status().await?, ApprovalStatus::Approved);
    Ok(())
}

/// What re-approves in the middle of a sweep: `(subject, actor)`, taken by the first expiry.
static REAPPROVE: std::sync::Mutex<Option<(ModelRef, ModelRef)>> = std::sync::Mutex::new(None);
/// The decisions each `ApprovalExpired` named, in order.
static EXPIRED: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());

fn create_with_reapproval() -> Application {
    common::configure()
        .with_events(|events, _| {
            events.listen(
                async |event: laravel::event::Event<approvals_for_rust_laravel::events::ApprovalExpired>| {
                    EXPIRED
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(event.approval.id);
                    let next = REAPPROVE
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take();
                    if let Some((subject, actor)) = next {
                        approvals().await?.approve(Approve::new(subject, actor)).await?;
                    }
                    Ok::<(), laravel::Error>(())
                },
            );
        })
        .create()
}

#[laravel::test(app = create_with_reapproval)]
async fn the_sweep_skips_a_decision_lapsed_meanwhile(app: Application) -> laravel::Result<()> {
    use laravel::time::ToSpan as _;
    let (ada, bob, release) = (user("ada").await?, user("bob").await?, post().await?);
    let api = approvals().await?;
    api.approve(Approve::new(r(&release), r(&ada)).expires_in(60)).await?;
    let bobs = api.approve(Approve::new(r(&release), r(&bob)).expires_in(60)).await?;
    app.travel(2.minutes());
    // Expiring ada's decision has bob approve again, which lapses bob's overdue one first.
    *REAPPROVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((r(&release), r(&bob)));
    let swept = api.expire(approvals_for_rust_laravel::Sweep::now()).await?;
    let expired = EXPIRED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(
        expired.iter().filter(|id| **id == bobs.id).count(),
        1,
        "bob's decision lapsed once: {expired:?}"
    );
    assert_eq!(swept, 1, "the sweep lapsed ada's decision only");
    Ok(())
}

/// Each `ApprovalStatusChanged` of a decision: `(id, from, to)`.
static CHANGES: std::sync::Mutex<Vec<(i64, ApprovalStatus, ApprovalStatus)>> = std::sync::Mutex::new(Vec::new());

fn create_with_status_log() -> Application {
    common::configure()
        .with_events(|events, _| {
            events.listen(
                async |event: laravel::event::Event<approvals_for_rust_laravel::events::ApprovalStatusChanged>| {
                    if let approvals_for_rust_laravel::events::StatusSubject::Approval(approval) = &event.subject {
                        CHANGES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((
                            approval.id,
                            event.from,
                            event.to,
                        ));
                    }
                    Ok::<(), laravel::Error>(())
                },
            );
        })
        .create()
}

/// A toggle racing a rejection by the same actor: the approval leaves `Approved` once, by
/// whichever wrote first, never once per writer.
#[laravel::test(app = create_with_status_log)]
async fn a_toggle_never_withdraws_a_decision_superseded_meanwhile(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let (ada, release) = (user("ada").await?, post().await?);
    let api = approvals().await?;
    let approved = api.approve(Approve::new(r(&release), r(&ada))).await?;
    let (toggled, rejected) = tokio::join!(
        api.toggle(Approve::new(r(&release), r(&ada))),
        api.reject(approvals_for_rust_laravel::Reject::new(r(&release), r(&ada)))
    );
    toggled?;
    rejected?;
    let left = CHANGES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|(id, from, _)| *id == approved.id && *from == ApprovalStatus::Approved)
        .count();
    assert_eq!(left, 1, "the approval left Approved once");
    Ok(())
}
