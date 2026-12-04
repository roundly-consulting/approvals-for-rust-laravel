use laravel::db::{Builder, Condition};
use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

use crate::data::NamedApprover;
use crate::enums::{ApprovalRule, ApprovalStatus};
use crate::error::ApprovalsError;
use crate::models::Approval;
use crate::support::time;

/// One stage of a staged round (`approval_request_stages`): its own rule, approvers and
/// outcome. Stage N opens once stage N-1 settles. Soft-deleted like the PHP twin's.
#[model(table = "approval_request_stages", morph = "approval_request_stage")]
pub struct ApprovalRequestStage {
    /// The key.
    pub id: i64,
    /// The round.
    pub approval_request_id: i64,
    /// Its position, from 1.
    pub position: i64,
    /// Its name.
    pub name: Option<String>,
    /// How it resolves.
    pub rule: ApprovalRule,
    /// The quorum/weighted threshold.
    pub quorum: Option<i64>,
    /// The approvals it needs.
    pub required_approvers: Option<i64>,
    /// The named approvers, `[{type, id, weight}]`; `None` lets anyone decide.
    pub approvers: Option<Value>,
    /// Its status: pending until it settles.
    #[default]
    pub status: ApprovalStatus,
    /// When it opened for decisions.
    pub opened_at: Option<Timestamp>,
    /// When it settled.
    pub cleared_at: Option<Timestamp>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
    /// Trashed.
    pub deleted_at: Option<Timestamp>,
}

impl ApprovalRequestStage {
    /// Rows not trashed.
    #[must_use]
    pub fn kept() -> Condition {
        Self::deleted_at.is_null()
    }

    /// The decisions recorded in the stage.
    pub fn decisions(&self) -> Builder<Approval> {
        Approval::query()
            .filter(Approval::approval_request_stage_id.eq(Some(self.id)))
            .filter(Approval::kept())
    }

    /// The approvers it names; empty when anyone may decide it.
    #[must_use]
    pub fn named_approvers(&self) -> Vec<NamedApprover> {
        NamedApprover::list_from(self.approvers.as_ref())
    }

    /// Whether it names `model`.
    #[must_use]
    pub fn has_named_approver(&self, model: &ModelRef) -> bool {
        NamedApprover::list_includes(&self.named_approvers(), model)
    }

    /// Whether it is open for decisions.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.status == ApprovalStatus::Pending && self.opened_at.is_some()
    }

    /// Moves it from pending to `outcome` with one conditional update and reads it back: of two
    /// writers settling it at once, exactly one does.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn settle(&mut self, outcome: ApprovalStatus) -> Result<bool, ApprovalsError> {
        let settled = update!(ApprovalRequestStage::query()
            .filter(ApprovalRequestStage::id.eq(self.id))
            .filter(ApprovalRequestStage::status.eq(ApprovalStatus::Pending)) {
            status: outcome,
            cleared_at: Some(time::now()),
        })
        .await?;
        self.refresh().await?;
        Ok(settled == 1)
    }

    /// Stamps `opened_at` once.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn mark_opened(&mut self) -> Result<(), ApprovalsError> {
        if self.opened_at.is_none() {
            update!(self {
                opened_at: Some(time::now())
            })
            .await?;
        }
        Ok(())
    }

    /// Soft-deletes it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn trash(&mut self) -> Result<(), ApprovalsError> {
        update!(self {
            deleted_at: Some(time::now())
        })
        .await?;
        Ok(())
    }
}

/// Builds stages: the open first stage of a round (set `approval_request_id`).
#[factory(ApprovalRequestStage)]
pub struct ApprovalRequestStageFactory;

impl ApprovalRequestStageFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ApprovalRequestStage> {
        create!(ApprovalRequestStage {
            approval_request_id: fake.number(1_i64..=1_000_000),
            position: 1,
            rule: ApprovalRule::Unanimous,
            required_approvers: Some(1),
            status: ApprovalStatus::Pending,
            opened_at: Some(time::now()),
        })
    }
}
