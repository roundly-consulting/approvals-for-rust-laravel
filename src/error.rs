//! The package's one error type, with the PHP twin's exception messages.

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::NamedApprover;
use crate::enums::{ApprovalRule, ApprovalStatus, ConfirmationRefusal};
use crate::support::time::iso;

/// Everything the approvals API can fail with. Each variant is one of the PHP twin's exception
/// factories (named in its doc), with the same message.
#[derive(Debug, Clone, thiserror::Error, laravel::errors::Status)]
#[non_exhaustive]
pub enum ApprovalsError {
    /// `ChangedApprovalSubjectException::for()`: the subject changed since the round opened.
    #[error(
        "The subject of approval request [{request}] changed after the round opened, so it takes no decision{}",
        if *voided { ": the round was voided. Open a new round for the changed subject." } else { ". Void it with voidIfChanged() and open a new one." }
    )]
    #[status(409)]
    ChangedSubject {
        /// The round.
        request: i64,
        /// Whether the round was voided.
        voided: bool,
    },

    /// `ClosedApprovalRequestException::for()`: the round is closed.
    #[error("Approval request [{request}] is closed ({status}) and accepts no more decisions.")]
    #[status(409)]
    ClosedRequest {
        /// The round.
        request: i64,
        /// How it closed.
        status: ApprovalStatus,
    },

    /// `ClosedApprovalRequestException::overdue()`: the round is past its expiry.
    #[error("Approval request [{request}] is past its expiry and accepts no more changes.")]
    #[status(409)]
    OverdueRequest {
        /// The round.
        request: i64,
    },

    /// `ConfirmationRefusedException`: the message is the refusal's translated line.
    #[error("{}", refusal.message())]
    #[status(409)]
    ConfirmationRefused {
        /// Why (its stable error code is [`ConfirmationRefusal::code`]).
        refusal: ConfirmationRefusal,
        /// The confirmation.
        confirmation: i64,
    },

    /// `InvalidConfirmationException::invalidPayload()`.
    #[error("A confirmation payload hash must be a non-blank string of at most 255 characters.")]
    #[status(422)]
    InvalidConfirmationPayload,

    /// `InvalidConfirmationException::expiryNotInFuture()`.
    #[error("A confirmation expiry must be in the future.")]
    #[status(422)]
    ConfirmationExpiryNotInFuture,

    /// `InvalidDelegationException::selfDelegation()`.
    #[error("An approver cannot delegate approval authority to itself.")]
    #[status(422)]
    SelfDelegation,

    /// `InvalidDelegationException::futureRevocation()`.
    #[error(
        "A delegation cannot be revoked at [{}]: revocation takes effect at once, so it cannot be scheduled.",
        iso(*at)
    )]
    #[status(422)]
    FutureRevocation {
        /// The moment asked for.
        at: Timestamp,
    },

    /// `InvalidDelegationException::endsBeforeStart()`.
    #[error("A delegation cannot end at [{}] before it starts at [{}].", iso(*ends_at), iso(*starts_at))]
    #[status(422)]
    DelegationEndsBeforeStart {
        /// The start.
        starts_at: Timestamp,
        /// The end.
        ends_at: Timestamp,
    },

    /// `InvalidStatusTransitionException::between()`.
    #[error("Cannot transition an approval from [{from}] to [{to}].")]
    #[status(409)]
    InvalidStatusTransition {
        /// The status it has.
        from: ApprovalStatus,
        /// The status asked for.
        to: ApprovalStatus,
    },

    /// `InvalidStatusTransitionException::notAClosingOutcome()`.
    #[error(
        "An approval request can only be closed as [cancelled] or [expired], [{0}] given: approved and rejected come from its approvers' decisions."
    )]
    #[status(422)]
    NotAClosingOutcome(ApprovalStatus),

    /// `InvalidStatusTransitionException::notAnUnreachableOutcome()`.
    #[error(
        "A round that can no longer reach its threshold can only be closed as [cancelled] or [rejected], [{0}] given."
    )]
    #[status(422)]
    NotAnUnreachableOutcome(ApprovalStatus),

    /// `UnauthorizedApprovalException::forActor()`: the decision gate refused the actor. (The
    /// PHP twin names the actor's class; the Rust twin names its morph type and key.)
    #[error("The actor [{}] is not authorized to decide on this approval.", who(.0))]
    #[status(403)]
    NotAuthorized(ModelRef),

    /// `UnauthorizedApprovalException::excluded()`.
    #[error("The actor [{}] is excluded from deciding on this approval.", who(.0))]
    #[status(403)]
    ExcludedActor(ModelRef),

    /// `UnauthorizedApprovalException::excludedPrincipal()`.
    #[error(
        "The actor [{}] cannot decide on behalf of [{}], who is excluded from deciding on this approval.",
        who(actor),
        who(principal)
    )]
    #[status(403)]
    ExcludedPrincipal {
        /// Who tried to decide.
        actor: ModelRef,
        /// The excluded approver it stands in for.
        principal: ModelRef,
    },

    /// `UnauthorizedApprovalException::notAnApprover()`.
    #[error("The actor [{}] is not a named approver of {}.", who(actor), round_label(*request, stage.as_ref()))]
    #[status(403)]
    NotAnApprover {
        /// Who tried to decide.
        actor: ModelRef,
        /// The round.
        request: i64,
        /// The stage, as `(position, name)`.
        stage: Option<(i64, Option<String>)>,
    },

    /// `UnknownWorkflowException::named()`.
    #[error("No approval workflow preset named [{0}] is configured.")]
    #[status(422)]
    UnknownWorkflow(String),

    /// `UnknownWorkflowException::invalid()`.
    #[error("The approval workflow preset [{name}] is invalid: {detail}")]
    #[status(422)]
    InvalidWorkflow {
        /// The preset.
        name: String,
        /// What is wrong.
        detail: String,
    },

    /// `InvalidApprovalRequestException::foreignSubject()`.
    #[error(
        "Approval request [{request}] does not belong to the approvable [{}].",
        who(approvable)
    )]
    #[status(422)]
    ForeignSubject {
        /// The round.
        request: i64,
        /// The approvable it was used with.
        approvable: ModelRef,
    },

    /// `InvalidApprovalRequestException::moreRequiredThanNamed()`.
    #[error("An approval request cannot require {required} approvals from {named} named approver(s).")]
    #[status(422)]
    MoreRequiredThanNamed {
        /// The approvals asked for.
        required: i64,
        /// The approvers named.
        named: usize,
    },

    /// `InvalidApprovalRequestException::needsNoApprovals()`.
    #[error(
        "An approval request under the [{0}] rule needs at least one approval to resolve: name its approvers, set how many approvals it needs or a quorum, or use the [any] rule."
    )]
    #[status(422)]
    NeedsNoApprovals(ApprovalRule),

    /// `InvalidApprovalRequestException::thresholdBelowOne()`.
    #[error("An approval request's quorum must be at least 1, {0} given.")]
    #[status(422)]
    ThresholdBelowOne(i64),

    /// `InvalidApprovalRequestException::unreachableThreshold()`.
    #[error(
        "An approval request's threshold of {threshold} can never be met: its approvers carry {reachable} at most."
    )]
    #[status(422)]
    UnreachableThreshold {
        /// The threshold.
        threshold: i64,
        /// The most the approvers carry.
        reachable: i64,
    },

    /// `InvalidApprovalRequestException::noReplacementApprovers()`.
    #[error(
        "replaceApprovers() needs at least one approver: a stage (or round) without named approvers would let anyone decide it. Close the round with close() to stop it instead."
    )]
    #[status(422)]
    NoReplacementApprovers,

    /// `InvalidApprovalRequestException::noRound()`.
    #[error("The subject [{}] has no approval round to replace approvers on.", who(.0))]
    #[status(422)]
    NoRound(ModelRef),

    /// `InvalidApprovalRequestException::notStaged()`.
    #[error(
        "Approval request [{0}] is not staged: replaceApprovers() replaces the approvers of a stage. Use replaceFlatApprovers() to replace the approvers of a flat round."
    )]
    #[status(422)]
    NotStaged(i64),

    /// `InvalidApprovalRequestException::staged()`.
    #[error(
        "Approval request [{0}] is staged: its approvers are named per stage, so replace them with replaceApprovers($stage, $approvers)."
    )]
    #[status(422)]
    Staged(i64),

    /// `InvalidApprovalRequestException::alreadyDecidedRound()`.
    #[error(
        "The approver [{}] has already decided approval request [{request}]: its decision stands, so it cannot be named as a pending approver.",
        who(approver)
    )]
    #[status(422)]
    AlreadyDecidedRound {
        /// The approver.
        approver: ModelRef,
        /// The round.
        request: i64,
    },

    /// `InvalidApprovalRequestException::replacementSettlesRound()`.
    #[error(
        "These approvers would settle approval request [{0}] at once: under its rule the decisions already made decide it. Name approvers who can still change the outcome, or close the round."
    )]
    #[status(422)]
    ReplacementSettlesRound(i64),

    /// `InvalidApprovalRequestException::excludedApprover()`.
    #[error(
        "The approver [{}#{}] is excluded from deciding on this approval, so it cannot be named as an approver.",
        .0.kind,
        .0.id
    )]
    #[status(422)]
    ExcludedApprover(NamedApprover),

    /// `InvalidApprovalRequestException::fingerprintTooLong()`.
    #[error(
        "The approval fingerprint of [{}] is longer than {max} characters: return a version number or a digest from approvalFingerprint().",
        who(subject)
    )]
    #[status(422)]
    FingerprintTooLong {
        /// The subject.
        subject: ModelRef,
        /// The cap.
        max: usize,
    },

    /// `InvalidApprovalRequestException::unknownStage()`.
    #[error("Approval request [{request}] has no stage [{stage}].")]
    #[status(422)]
    UnknownStage {
        /// The round.
        request: i64,
        /// The stage name asked for.
        stage: String,
    },

    /// `InvalidApprovalRequestException::stageNotOpen()`.
    #[error("{}", stage_not_open(*request, *position, name.as_deref(), *status))]
    #[status(422)]
    StageNotOpen {
        /// The round.
        request: i64,
        /// The stage's position.
        position: i64,
        /// The stage's name.
        name: Option<String>,
        /// The stage's status.
        status: ApprovalStatus,
    },

    /// `InvalidApprovalRequestException::alreadyDecided()`.
    #[error(
        "The approver [{}] has already decided {}: its decision stands, so it cannot be named as a pending approver.",
        who(approver),
        lcfirst(&stage_label(*request, *position, name.as_deref()))
    )]
    #[status(422)]
    AlreadyDecidedStage {
        /// The approver.
        approver: ModelRef,
        /// The round.
        request: i64,
        /// The stage's position.
        position: i64,
        /// The stage's name.
        name: Option<String>,
    },

    /// `InvalidApprovalRequestException::replacementSettlesStage()`.
    #[error(
        "These approvers would settle {} at once: under its rule the decisions already made decide it. Name approvers who can still change the outcome, or close the round.",
        lcfirst(&stage_label(*request, *position, name.as_deref()))
    )]
    #[status(422)]
    ReplacementSettlesStage {
        /// The round.
        request: i64,
        /// The stage's position.
        position: i64,
        /// The stage's name.
        name: Option<String>,
    },

    /// A host model reference whose key isn't one the morph columns hold: an integer
    /// (`APPROVALS_KEY_TYPE=bigint`), a UUID or a ULID with the `uuid-keys` / `ulid-keys` feature,
    /// each in its canonical spelling (`"05"` is refused, `"5"` names row 5). The PHP twin's `unsaved*` refusals have no Rust form (a
    /// reference always names a saved row), so this is the one reference refusal.
    #[error("Only {} model keys are supported, [{}] given.", crate::support::keys::described(), who(.0))]
    #[status(422)]
    UnsupportedKey(ModelRef),

    /// A setting the package can't run with (the PHP `InvalidConfigurationException`).
    #[error("{0}")]
    #[status(500)]
    InvalidConfiguration(String),

    /// A framework error: the database or the container failed.
    #[error("{0}")]
    #[status(500)]
    Framework(laravel::Error),
}

impl From<laravel::Error> for ApprovalsError {
    fn from(error: laravel::Error) -> Self {
        Self::lift(error)
    }
}

impl ApprovalsError {
    /// The package error inside a framework error (one that crossed a transaction or a
    /// listener), else the framework error itself.
    #[must_use]
    pub fn lift(error: laravel::Error) -> Self {
        error.downcast_ref::<Self>().cloned().unwrap_or(Self::Framework(error))
    }

    /// The refusal, when a confirmation was refused.
    #[must_use]
    pub const fn refusal(&self) -> Option<ConfirmationRefusal> {
        match self {
            Self::ConfirmationRefused { refusal, .. } => Some(*refusal),
            _ => None,
        }
    }
}

fn who(reference: &ModelRef) -> String {
    format!("{}#{}", reference.kind, reference.id)
}

fn round_label(request: i64, stage: Option<&(i64, Option<String>)>) -> String {
    match stage {
        Some((position, name)) => format!(
            "stage {position}{} of approval request [{request}]",
            name.as_ref().map_or_else(String::new, |name| format!(" [{name}]"))
        ),
        None => format!("approval request [{request}]"),
    }
}

fn stage_label(request: i64, position: i64, name: Option<&str>) -> String {
    format!(
        "Stage {position}{} of approval request [{request}]",
        name.map_or_else(String::new, |name| format!(" [{name}]"))
    )
}

fn stage_not_open(request: i64, position: i64, name: Option<&str>, status: ApprovalStatus) -> String {
    let label = stage_label(request, position, name);
    if status.is_final() {
        format!("{label} has already settled ({status}): only the open stage's approvers can be replaced.")
    } else {
        format!("{label} has not opened yet: only the open stage's approvers can be replaced.")
    }
}

fn lcfirst(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_lowercase().chain(chars).collect())
}
