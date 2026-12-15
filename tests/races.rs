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
