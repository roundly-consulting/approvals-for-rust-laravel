use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::StageDefinition;
use crate::enums::{ApprovalRule, ApprovalStatus};
use crate::models::ApprovalRequest;
use crate::support::time;

macro_rules! within {
    () => {
        /// Pins it to this round instead of the approvable's latest open one. The round must
        /// belong to the approvable.
        #[must_use]
        pub fn within(mut self, request: &ApprovalRequest) -> Self {
            self.request = Some(request.id);
            self
        }

        /// Pins it to the round keyed `request`.
        #[must_use]
        pub fn within_id(mut self, request: i64) -> Self {
            self.request = Some(request);
            self
        }
    };
}

macro_rules! because {
    () => {
        /// The reason.
        #[must_use]
        pub fn because(mut self, reason: impl Into<String>) -> Self {
            self.reason = Some(reason.into());
            self
        }
    };
}

macro_rules! expiring {
    () => {
        /// Expires at `at`.
        #[must_use]
        pub fn expiring_at(mut self, at: Timestamp) -> Self {
            self.expires_at = Some(at);
            self
        }

        /// Expires `seconds` from now.
        #[must_use]
        pub fn expires_in(mut self, seconds: i64) -> Self {
            self.expires_at = Some(time::plus_seconds(time::now(), seconds));
            self
        }
    };
}

/// One actor approving one approvable (also what toggling on records).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approve {
    /// What is decided on.
    pub approvable: ModelRef,
    /// Who decides.
    pub actor: ModelRef,
    /// The round it is pinned to.
    pub request: Option<i64>,
    /// The decision's reason.
    pub reason: Option<String>,
    /// A weight overriding the actor's own.
    pub weight: Option<i64>,
    /// When the approval stops counting (`APPROVALS_EXPIRY_DEFAULT` when `None`).
    pub expires_at: Option<Timestamp>,
}

impl Approve {
    /// `actor` approves `approvable`.
    #[must_use]
    pub fn new(approvable: ModelRef, actor: ModelRef) -> Self {
        Self {
            approvable,
            actor,
            request: None,
            reason: None,
            weight: None,
            expires_at: None,
        }
    }

    within!();
    because!();
    expiring!();

    /// Overrides the weight the decision carries towards a quorum/weighted threshold.
    #[must_use]
    pub fn weight(mut self, weight: i64) -> Self {
        self.weight = Some(weight);
        self
    }
}

/// One actor rejecting one approvable. A rejection stands until it is withdrawn or superseded,
/// so it has no expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reject {
    /// What is decided on.
    pub approvable: ModelRef,
    /// Who decides.
    pub actor: ModelRef,
    /// The round it is pinned to.
    pub request: Option<i64>,
    /// The decision's reason.
    pub reason: Option<String>,
    /// A weight overriding the actor's own.
    pub weight: Option<i64>,
}

impl Reject {
    /// `actor` rejects `approvable`.
    #[must_use]
    pub fn new(approvable: ModelRef, actor: ModelRef) -> Self {
        Self {
            approvable,
            actor,
            request: None,
            reason: None,
            weight: None,
        }
    }

    within!();
    because!();

    /// Overrides the weight the decision carries.
    #[must_use]
    pub fn weight(mut self, weight: i64) -> Self {
        self.weight = Some(weight);
        self
    }
}

/// Asking one actor for a decision: a pending decision, counting towards no threshold, so it has
/// no weight. Its expiry is the reply-by deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// What is decided on.
    pub approvable: ModelRef,
    /// Who is asked.
    pub actor: ModelRef,
    /// The round it is pinned to.
    pub request: Option<i64>,
    /// The ask's reason.
    pub reason: Option<String>,
    /// The reply-by deadline.
    pub expires_at: Option<Timestamp>,
}

impl Ask {
    /// Asks `actor` to decide on `approvable`.
    #[must_use]
    pub fn new(approvable: ModelRef, actor: ModelRef) -> Self {
        Self {
            approvable,
            actor,
            request: None,
            reason: None,
            expires_at: None,
        }
    }

    within!();
    because!();
    expiring!();
}

/// Withdrawing an actor's live decision. It records no decision, so it has no weight or expiry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cancel {
    /// What was decided on.
    pub approvable: ModelRef,
    /// Who withdraws.
    pub actor: ModelRef,
    /// The round it is pinned to.
    pub request: Option<i64>,
    /// The withdrawal's reason (`None` keeps the decision's).
    pub reason: Option<String>,
}

impl Cancel {
    /// `actor` withdraws its decision on `approvable`.
    #[must_use]
    pub fn new(approvable: ModelRef, actor: ModelRef) -> Self {
        Self {
            approvable,
            actor,
            request: None,
            reason: None,
        }
    }

    within!();
    because!();
}

/// Opening a flat round on a subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    /// The subject.
    pub subject: ModelRef,
    /// The named approvers: only they (or their delegates) may decide. None lets anyone decide.
    pub approvers: Vec<ModelRef>,
    /// How it resolves.
    pub rule: ApprovalRule,
    /// The quorum/weighted threshold.
    pub quorum: Option<i64>,
    /// The approvals it needs; one per named approver when `None`.
    pub required_approvers: Option<i64>,
    /// The round's deadline.
    pub expires_at: Option<Timestamp>,
    /// Actors who may not decide it (the requester, say).
    pub excluded: Vec<ModelRef>,
    pub(crate) workflow: Option<String>,
}

impl OpenRequest {
    /// A unanimous round on `subject`, open to anyone until approvers are named.
    #[must_use]
    pub fn new(subject: ModelRef) -> Self {
        Self {
            subject,
            approvers: Vec::new(),
            rule: ApprovalRule::Unanimous,
            quorum: None,
            required_approvers: None,
            expires_at: None,
            excluded: Vec::new(),
            workflow: None,
        }
    }

    /// The named approvers.
    #[must_use]
    pub fn from(mut self, approvers: impl IntoIterator<Item = ModelRef>) -> Self {
        self.approvers = approvers.into_iter().collect();
        self
    }

    /// Sets the rule (and its threshold).
    #[must_use]
    pub fn rule(mut self, rule: ApprovalRule, quorum: Option<i64>) -> Self {
        self.rule = rule;
        self.quorum = quorum;
        self
    }

    /// Resolves on the first approval.
    #[must_use]
    pub fn any(self) -> Self {
        self.rule(ApprovalRule::Any, None)
    }

    /// Resolves once `quorum` approvals are in.
    #[must_use]
    pub fn quorum(self, quorum: i64) -> Self {
        self.rule(ApprovalRule::Quorum, Some(quorum))
    }

    /// Resolves once the summed approver weight reaches `threshold`.
    #[must_use]
    pub fn weighted(self, threshold: i64) -> Self {
        self.rule(ApprovalRule::Weighted, Some(threshold))
    }

    /// Sets how many approvals it needs.
    #[must_use]
    pub fn requiring(mut self, required: i64) -> Self {
        self.required_approvers = Some(required);
        self
    }

    /// Excludes these actors from deciding it.
    #[must_use]
    pub fn excluding(mut self, actors: impl IntoIterator<Item = ModelRef>) -> Self {
        self.excluded = actors.into_iter().collect();
        self
    }

    expiring!();
}

/// Opening a staged round: stage N opens once stage N-1 settles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenStagedRequest {
    /// The subject.
    pub subject: ModelRef,
    /// The stages, in order.
    pub stages: Vec<StageDefinition>,
    /// Whether a rejected stage rejects the round (the default).
    pub reject_on_stage_rejection: bool,
    /// The round's deadline, shared by every stage.
    pub expires_at: Option<Timestamp>,
    /// Actors who may not decide it.
    pub excluded: Vec<ModelRef>,
    pub(crate) workflow: Option<String>,
}

impl OpenStagedRequest {
    /// A staged round on `subject`.
    #[must_use]
    pub fn new(subject: ModelRef, stages: impl IntoIterator<Item = StageDefinition>) -> Self {
        Self {
            subject,
            stages: stages.into_iter().collect(),
            reject_on_stage_rejection: true,
            expires_at: None,
            excluded: Vec::new(),
            workflow: None,
        }
    }

    /// Keeps the round going when a stage is rejected.
    #[must_use]
    pub fn continue_on_rejection(mut self) -> Self {
        self.reject_on_stage_rejection = false;
        self
    }

    /// Excludes these actors from deciding it.
    #[must_use]
    pub fn excluding(mut self, actors: impl IntoIterator<Item = ModelRef>) -> Self {
        self.excluded = actors.into_iter().collect();
        self
    }

    expiring!();
}

/// Opening a round from a named workflow preset. A flat preset takes every approver given; a
/// staged one takes one group per stage, in stage order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWorkflowRequest {
    /// The subject.
    pub subject: ModelRef,
    /// The preset's name.
    pub workflow: String,
    /// The approver groups (a single approver is a group of one).
    pub approvers: Vec<Vec<ModelRef>>,
    /// The round's deadline, replacing the preset's own `expiry`.
    pub expires_at: Option<Timestamp>,
    /// Actors who may not decide it.
    pub excluded: Vec<ModelRef>,
}

impl OpenWorkflowRequest {
    /// A round on `subject` from the preset `workflow`.
    #[must_use]
    pub fn new(subject: ModelRef, workflow: impl Into<String>) -> Self {
        Self {
            subject,
            workflow: workflow.into(),
            approvers: Vec::new(),
            expires_at: None,
            excluded: Vec::new(),
        }
    }

    /// Adds an approver: a group of one (the next stage's, on a staged preset).
    #[must_use]
    pub fn approver(mut self, approver: ModelRef) -> Self {
        self.approvers.push(vec![approver]);
        self
    }

    /// Adds a group of approvers (one stage's, on a staged preset).
    #[must_use]
    pub fn group(mut self, approvers: impl IntoIterator<Item = ModelRef>) -> Self {
        self.approvers.push(approvers.into_iter().collect());
        self
    }

    /// Excludes these actors from deciding it.
    #[must_use]
    pub fn excluding(mut self, actors: impl IntoIterator<Item = ModelRef>) -> Self {
        self.excluded = actors.into_iter().collect();
        self
    }

    expiring!();
}

/// Closing a subject's open round(s) from outside, as cancelled (the default) or expired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Close {
    /// The subject.
    pub subject: ModelRef,
    /// `Cancelled` or `Expired`.
    pub outcome: ApprovalStatus,
    /// Only this round, when given.
    pub request: Option<i64>,
}

impl Close {
    /// Closes `subject`'s open rounds as cancelled.
    #[must_use]
    pub fn new(subject: ModelRef) -> Self {
        Self {
            subject,
            outcome: ApprovalStatus::Cancelled,
            request: None,
        }
    }

    /// Closes them as `outcome`.
    #[must_use]
    pub fn outcome(mut self, outcome: ApprovalStatus) -> Self {
        self.outcome = outcome;
        self
    }

    within!();
}

/// Handing the open stage `stage` (by name) of a subject's round to other approvers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceStageApprovers {
    /// The subject.
    pub subject: ModelRef,
    /// The stage's name.
    pub stage: String,
    /// The new pending approvers.
    pub approvers: Vec<ModelRef>,
    /// The round, when not the subject's latest open one.
    pub request: Option<i64>,
}

impl ReplaceStageApprovers {
    /// Hands `stage` of `subject`'s open round to `approvers`.
    #[must_use]
    pub fn new(subject: ModelRef, stage: impl Into<String>, approvers: impl IntoIterator<Item = ModelRef>) -> Self {
        Self {
            subject,
            stage: stage.into(),
            approvers: approvers.into_iter().collect(),
            request: None,
        }
    }

    within!();
}

/// Handing a subject's flat round to other approvers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceFlatApprovers {
    /// The subject.
    pub subject: ModelRef,
    /// The new pending approvers.
    pub approvers: Vec<ModelRef>,
    /// The round, when not the subject's latest open one.
    pub request: Option<i64>,
}

impl ReplaceFlatApprovers {
    /// Hands `subject`'s open flat round to `approvers`.
    #[must_use]
    pub fn new(subject: ModelRef, approvers: impl IntoIterator<Item = ModelRef>) -> Self {
        Self {
            subject,
            approvers: approvers.into_iter().collect(),
            request: None,
        }
    }

    within!();
}

/// A subject's open rounds (only one when pinned): what `void_if_changed` looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectRounds {
    /// The subject.
    pub subject: ModelRef,
    /// Only this round, when given.
    pub request: Option<i64>,
}

impl SubjectRounds {
    /// Every open round of `subject`.
    #[must_use]
    pub fn new(subject: ModelRef) -> Self {
        Self { subject, request: None }
    }

    within!();
}

/// Re-checking whether a subject's open round can still reach its threshold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recheck {
    /// The subject.
    pub subject: ModelRef,
    /// The round, when not the subject's latest open one.
    pub request: Option<i64>,
    /// Close an unreachable round as this (`Cancelled` or `Rejected`).
    pub close_as: Option<ApprovalStatus>,
}

impl Recheck {
    /// Re-checks `subject`'s latest open round, leaving it open.
    #[must_use]
    pub fn new(subject: ModelRef) -> Self {
        Self {
            subject,
            request: None,
            close_as: None,
        }
    }

    /// Closes an unreachable round as `outcome`.
    #[must_use]
    pub fn closing_as(mut self, outcome: ApprovalStatus) -> Self {
        self.close_as = Some(outcome);
        self
    }

    within!();
}

/// A delegator handing its approval authority to a delegate, for a window and optionally only
/// within one context (a team, a tenant).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delegate {
    /// Who hands its authority over.
    pub delegator: ModelRef,
    /// Who receives it.
    pub delegate: ModelRef,
    /// When it starts (at once when `None`).
    pub starts_at: Option<Timestamp>,
    /// When it ends (never when `None`).
    pub ends_at: Option<Timestamp>,
    /// The one context it counts in (everywhere when `None`).
    pub scope: Option<ModelRef>,
}

impl Delegate {
    /// `delegator` hands its authority to `delegate`, at once and for good.
    #[must_use]
    pub fn new(delegator: ModelRef, delegate: ModelRef) -> Self {
        Self {
            delegator,
            delegate,
            starts_at: None,
            ends_at: None,
            scope: None,
        }
    }

    /// Starts at `when`.
    #[must_use]
    pub fn from(mut self, when: Timestamp) -> Self {
        self.starts_at = Some(when);
        self
    }

    /// Ends at `when`.
    #[must_use]
    pub fn until(mut self, when: Timestamp) -> Self {
        self.ends_at = Some(when);
        self
    }

    /// Lasts `seconds` from its start (now when no [`from`](Self::from) was set yet).
    #[must_use]
    pub fn lasting(mut self, seconds: i64) -> Self {
        self.ends_at = Some(time::plus_seconds(self.starts_at.unwrap_or_else(time::now), seconds));
        self
    }

    /// Counts only in the rounds the scope resolver places in `scope`.
    #[must_use]
    pub fn within(mut self, scope: ModelRef) -> Self {
        self.scope = Some(scope);
        self
    }
}

/// An expiry sweep: everything due at or before `at` (now when `None`), only on one subject
/// type when given.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sweep {
    /// The moment.
    pub at: Option<Timestamp>,
    /// The subject morph type.
    pub subject_type: Option<String>,
}

impl Sweep {
    /// Everything due now, app-wide.
    #[must_use]
    pub fn now() -> Self {
        Self::default()
    }

    /// Everything due at `at`.
    #[must_use]
    pub fn at(mut self, at: Timestamp) -> Self {
        self.at = Some(at);
        self
    }

    /// Only on subjects of this morph type.
    #[must_use]
    pub fn of_type(mut self, subject_type: impl Into<String>) -> Self {
        self.subject_type = Some(subject_type.into());
        self
    }
}

/// Asking one person to confirm one exact action (its payload hash) on a subject, once. Its
/// `Debug` leaves the hash out.
#[derive(Clone, PartialEq, Eq)]
pub struct RequestConfirmation {
    /// What the confirmation is about.
    pub subject: ModelRef,
    /// The one person who may answer it.
    pub person: ModelRef,
    /// The hash of the exact action (at most 255 characters).
    pub payload_hash: String,
    /// When it lapses (`APPROVALS_CONFIRMATION_EXPIRY` from now when `None`).
    pub expires_at: Option<Timestamp>,
}

impl std::fmt::Debug for RequestConfirmation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RequestConfirmation")
            .field("subject", &self.subject)
            .field("person", &self.person)
            .field("payload_hash", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl RequestConfirmation {
    /// Asks `person` to confirm the action hashed `payload_hash` on `subject`.
    #[must_use]
    pub fn new(subject: ModelRef, person: ModelRef, payload_hash: impl Into<String>) -> Self {
        Self {
            subject,
            person,
            payload_hash: payload_hash.into(),
            expires_at: None,
        }
    }

    /// Every confirmation is single use; this says so at the call site and changes nothing.
    #[must_use]
    pub fn single_use(self) -> Self {
        self
    }

    expiring!();
}
