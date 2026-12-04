//! The package's events, with the PHP twin's names and payloads. Host models travel as
//! `{type, id}` references ([`ModelRef`]), never as class names.
//!
//! Every event but [`ApprovalRoundOpened`] runs its listeners at dispatch, inside the writing
//! transaction, as the PHP twin's plain `Dispatchable` events do. [`ApprovalRoundOpened`] waits
//! for the commit, as its PHP twin implements `ShouldDispatchAfterCommit`.

use laravel::event::Event;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::{NamedApprover, ThresholdVerdict};
use crate::enums::ApprovalStatus;
use crate::models::{Approval, ApprovalConfirmation, ApprovalDelegation, ApprovalRequest, ApprovalRequestStage};

/// A decision was approved.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalApproved {
    /// The approval.
    pub approval: Approval,
}

/// A decision was rejected.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalRejected {
    /// The approval.
    pub approval: Approval,
}

/// A decision was withdrawn, superseded, or retired with its round.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalCancelled {
    /// The approval.
    pub approval: Approval,
}

/// A decision lapsed past its expiry.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalExpired {
    /// The approval.
    pub approval: Approval,
}

/// An actor was asked for a decision (a pending decision was recorded).
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalRequested {
    /// The approval.
    pub approval: Approval,
}

/// A round closed: approved, rejected, cancelled or expired.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalRequestResolved {
    /// The request.
    pub request: ApprovalRequest,
}

/// A stage of a staged round was approved.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalStageCleared {
    /// The stage.
    pub stage: ApprovalRequestStage,
}

/// A stage of a staged round opened for decisions (or was handed to other approvers).
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalStageOpened {
    /// The stage.
    pub stage: ApprovalRequestStage,
}

/// An approver handed its authority to a delegate.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalDelegated {
    /// The delegation.
    pub delegation: ApprovalDelegation,
}

/// A delegation was revoked.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalDelegationRevoked {
    /// The delegation.
    pub delegation: ApprovalDelegation,
}

/// A person was asked to confirm an action.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalConfirmationRequested {
    /// The confirmation.
    pub confirmation: ApprovalConfirmation,
}

/// A confirmation lapsed unanswered.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalConfirmationExpired {
    /// The confirmation.
    pub confirmation: ApprovalConfirmation,
}

/// What an [`ApprovalStatusChanged`] is about: one decision, or a whole round.
#[derive(Debug, Clone)]
pub enum StatusSubject {
    /// A decision.
    Approval(Approval),
    /// A round.
    Request(ApprovalRequest),
}

impl StatusSubject {
    /// The decision, when it is one.
    #[must_use]
    pub const fn approval(&self) -> Option<&Approval> {
        match self {
            Self::Approval(approval) => Some(approval),
            Self::Request(_) => None,
        }
    }

    /// The round, when it is one.
    #[must_use]
    pub const fn request(&self) -> Option<&ApprovalRequest> {
        match self {
            Self::Request(request) => Some(request),
            Self::Approval(_) => None,
        }
    }

    /// Its key.
    #[must_use]
    pub const fn id(&self) -> i64 {
        match self {
            Self::Approval(approval) => approval.id,
            Self::Request(request) => request.id,
        }
    }
}

/// A decision or a round moved from one status to another.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalStatusChanged {
    /// The decision or round.
    pub subject: StatusSubject,
    /// The status it left.
    pub from: ApprovalStatus,
    /// The status it entered.
    pub to: ApprovalStatus,
    /// Who moved it (`None` for the system: a round closing, an ask retired with it).
    pub actor: Option<ModelRef>,
}

/// An actor toggled its approval of an entity on or off.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalToggled {
    /// Who toggled.
    pub actor: ModelRef,
    /// What was toggled.
    pub entity: ModelRef,
    /// Whether it is approved now.
    pub has_been_approved: bool,
}

/// A person confirmed the action a confirmation was about.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalConfirmationConfirmed {
    /// The confirmation.
    pub confirmation: ApprovalConfirmation,
    /// Who confirmed.
    pub person: ModelRef,
}

/// A person declined the action a confirmation was about.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalConfirmationDeclined {
    /// The confirmation.
    pub confirmation: ApprovalConfirmation,
    /// Who declined.
    pub person: ModelRef,
}

/// A round opened: flat, staged, or from a workflow preset. Waits for the commit.
#[derive(Debug, Clone, Event)]
pub struct ApprovalRoundOpened {
    /// The round.
    pub round: ApprovalRequest,
    /// The approvers asked first: the round's (flat) or the first stage's (staged), once each.
    pub approvers: Vec<ModelRef>,
    /// The first stage, on a staged round.
    pub stage: Option<ApprovalRequestStage>,
}

impl ApprovalRoundOpened {
    /// The round's subject.
    #[must_use]
    pub fn subject(&self) -> Option<ModelRef> {
        self.round.subject()
    }
}

/// A round was voided because its subject changed after it opened.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalRequestVoided {
    /// The round (cancelled).
    pub request: ApprovalRequest,
    /// The fingerprint it opened with.
    pub opened_with: String,
    /// The subject's fingerprint now.
    pub current: String,
}

/// A round's (or stage's) pending approvers were replaced.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalApproversReplaced {
    /// The round.
    pub request: ApprovalRequest,
    /// The stage, on a staged round.
    pub stage: Option<ApprovalRequestStage>,
    /// The approvers named now who weren't before.
    pub added: Vec<NamedApprover>,
    /// The approvers named before who aren't now.
    pub removed: Vec<NamedApprover>,
}

/// A re-check found a round that can no longer reach its threshold.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct ApprovalThresholdUnreachable {
    /// The verdict.
    pub verdict: ThresholdVerdict,
}
