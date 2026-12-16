//! # Approvals for Laravel Rust
//!
//! Approval workflows for your models: one-off approvals and rejections, multi-approver rounds
//! under the any, unanimous, quorum and weighted rules, staged pipelines, workflow presets,
//! delegation (optionally limited to a team or tenant), subject fingerprints, expiry, threshold
//! re-checks and single-use confirmations. The Rust twin of `approvals-for-laravel`: same
//! tables, same rules, same messages.
//!
//! The public API comes in three layers that run the same code:
//!
//! - [`approvals()`]: the facade stand-in, resolving the [`ApprovalsApi`] contract from the
//!   container (a test can swap in [`ApprovalsFake`]);
//! - [`ApprovalsManager`]: the contract's implementation, for dependency injection;
//! - [`actions`]: the use cases themselves.
//!
//! ```ignore
//! use approvals_for_rust_laravel::{ApprovalsServiceProvider, GivesApprovals, OpenRequest, approvals};
//!
//! providers.add(ApprovalsServiceProvider::new().approver::<User>().approvable::<Post>());
//!
//! approvals().await?.open_request(OpenRequest::new(ModelRef::of(&post)).from([ModelRef::of(&ada)])).await?;
//! ada.approve(&ModelRef::of(&post), None).await?;
//! ```

pub mod actions;
/// The `approvals:*` console commands.
pub mod commands;
mod config;
mod contract;
pub mod data;
mod enums;
mod error;
pub mod events;
mod fake;
mod helper;
mod manager;
pub mod models;
mod provider;
pub mod support;
mod traits;

pub use config::{Ability, ApprovalsConfig, Flag, Lifetime, Workflows};
pub use contract::ApprovalsApi;
pub use data::{
    ApprovalProgress, Approve, Ask, Cancel, Close, DecisionTally, Delegate, NamedApprover, OpenRequest,
    OpenStagedRequest, OpenWorkflowRequest, Recheck, Reject, ReplaceFlatApprovers, ReplaceStageApprovers,
    RequestConfirmation, StageDefinition, SubjectRounds, Sweep, ThresholdVerdict, WorkflowPreset, WorkflowStagePreset,
};
pub use enums::{
    ApprovalOperation, ApprovalRule, ApprovalStatus, ConfirmationRefusal, ConfirmationStatus, FingerprintMode,
};
pub use error::ApprovalsError;
pub use fake::{ApprovalsFake, OperationContext, OperationResult, RecordedOperation};
pub use helper::approvals;
pub use manager::ApprovalsManager;
pub use models::{Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};
pub use provider::ApprovalsServiceProvider;
pub use support::contracts::{DecisionGate, ResolvesDelegationScope, ResolvesExcludedApprovers};
pub use support::keys::{HostKey, host_key_type};
pub use traits::{GivesApprovals, HasApprovals, RequiresApproval};

// Hosts pass their models as `ModelRef`s, implement the contracts (`async_trait`) and read the
// enums' labels (`Helpers`) without adding the toolkit or the enums crate themselves.
pub use enums_for_rust_laravel::Helpers;
pub use package_toolkit_for_rust_laravel::async_trait;
/// The host-model soft-delete hook every [`GivesApprovals`] approver implements.
pub use package_toolkit_for_rust_laravel::database::SoftDeletable;
pub use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

/// The translation namespace: `approvals::confirmations.refused.used`.
pub const NAMESPACE: &str = "approvals";
