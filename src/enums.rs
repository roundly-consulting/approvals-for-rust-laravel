//! The package's closed sets, with the PHP twin's values.

use enums_for_rust_laravel::Helpers;
use laravel::prelude::*;
use package_toolkit_for_rust_laravel::translation;
use serde::{Deserialize, Serialize};

use crate::NAMESPACE;

/// The lifecycle state of a decision, and of a request or stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    /// Asked for, not decided yet (a request: still open).
    Pending,
    /// Approved.
    Approved,
    /// Rejected.
    Rejected,
    /// Withdrawn, superseded, or closed from outside.
    Cancelled,
    /// Lapsed past its expiry.
    Expired,
}

impl ApprovalStatus {
    /// The stored value (`pending`, `approved`, …).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }

    /// Whether it is pending.
    #[must_use]
    pub const fn is_pending(self) -> bool {
        matches!(self, Self::Pending)
    }

    /// A decision has been made (approved or rejected).
    #[must_use]
    pub const fn is_decided(self) -> bool {
        matches!(self, Self::Approved | Self::Rejected)
    }

    /// A terminal state that can no longer transition (anything but pending).
    #[must_use]
    pub const fn is_final(self) -> bool {
        !self.is_pending()
    }

    /// Whether a decision in this status is still the actor's live decision in its slot
    /// (pending, approved or rejected) rather than withdrawn, superseded or lapsed.
    #[must_use]
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Pending | Self::Approved | Self::Rejected)
    }

    /// Whether a decision may move from this status to `to`.
    ///
    /// A pending decision may move to any other state. An approved one may still be cancelled
    /// (withdrawn or superseded) or lapse; a rejected one may only be cancelled. Cancelled and
    /// expired are terminal.
    #[must_use]
    pub const fn can_transition_to(self, to: Self) -> bool {
        match self {
            Self::Pending => !matches!(to, Self::Pending),
            Self::Approved => matches!(to, Self::Cancelled | Self::Expired),
            Self::Rejected => matches!(to, Self::Cancelled),
            Self::Cancelled | Self::Expired => false,
        }
    }
}

impl std::fmt::Display for ApprovalStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// How a request (or a stage) resolves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Enum, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRule {
    /// Every approver must approve.
    #[default]
    Unanimous,
    /// A number of approvals (by weight, 1 each by default) is required.
    Quorum,
    /// A single approval resolves it.
    Any,
    /// Approvals carry a weight; it resolves once the summed weight reaches the threshold.
    Weighted,
}

impl ApprovalRule {
    /// The stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unanimous => "unanimous",
            Self::Quorum => "quorum",
            Self::Any => "any",
            Self::Weighted => "weighted",
        }
    }

    /// The rule stored as `value`.
    #[must_use]
    pub fn from_value(value: &str) -> Option<Self> {
        [Self::Unanimous, Self::Quorum, Self::Any, Self::Weighted]
            .into_iter()
            .find(|rule| rule.as_str() == value)
    }

    /// Whether it resolves on the summed weight of approvals rather than a headcount.
    #[must_use]
    pub const fn is_weighted(self) -> bool {
        matches!(self, Self::Weighted | Self::Quorum)
    }
}

impl std::fmt::Display for ApprovalRule {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The lifecycle of a single-use confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmationStatus {
    /// Asked for, not answered yet.
    Pending,
    /// The person confirmed it.
    Confirmed,
    /// The person declined it.
    Declined,
    /// It lapsed unanswered.
    Expired,
}

impl ConfirmationStatus {
    /// The stored value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Confirmed => "confirmed",
            Self::Declined => "declined",
            Self::Expired => "expired",
        }
    }

    /// A terminal state: used (confirmed or declined) or lapsed.
    #[must_use]
    pub const fn is_final(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

/// Why a confirmation was refused. The value is the stable error code a host returns to its
/// client; [`message`](Self::message) is the translated text (`approvals::confirmations.refused.<code>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmationRefusal {
    /// The payload hash given isn't the one the confirmation was asked for.
    Mismatch,
    /// The confirmation was already confirmed: it is single use.
    Used,
    /// The confirmation is past its expiry.
    Expired,
    /// The model answering isn't the person the confirmation was asked of.
    NotThePerson,
    /// The person already declined it.
    Declined,
}

impl ConfirmationRefusal {
    /// The stable error code (`mismatch`, `used`, `expired`, `not_the_person`, `declined`).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Mismatch => "mismatch",
            Self::Used => "used",
            Self::Expired => "expired",
            Self::NotThePerson => "not_the_person",
            Self::Declined => "declined",
        }
    }

    /// The translated message, in the current locale.
    #[must_use]
    pub fn message(self) -> String {
        translation::trans(&format!("{NAMESPACE}::confirmations.refused.{}", self.code()))
    }
}

/// Every state-changing operation of the API: what [`ApprovalsFake`](crate::ApprovalsFake)
/// records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalOperation {
    /// An actor approved an approvable.
    Approve,
    /// An actor rejected an approvable.
    Reject,
    /// A pending decision was asked of one actor.
    Ask,
    /// An actor withdrew its live decision.
    Cancel,
    /// An actor toggled its approval on or off.
    Toggle,
    /// A round (flat, staged or from a workflow preset) was opened.
    Open,
    /// A delegator handed its authority to a delegate.
    Delegate,
    /// A delegator revoked delegations.
    Revoke,
    /// Overdue decisions and requests were lapsed.
    Expire,
    /// A subject's open round was closed from outside.
    Close,
    /// The pending approvers of a stage or a flat round were replaced.
    Replace,
    /// A subject's changed rounds were voided.
    Void,
    /// A round's threshold was re-checked.
    Recheck,
    /// A single-use confirmation was asked of a person.
    RequestConfirmation,
    /// A person confirmed a confirmation.
    Confirm,
    /// A person declined a confirmation.
    Decline,
    /// Overdue confirmations were lapsed.
    ExpireConfirmations,
}

/// What a decision on a changed subject does (`APPROVALS_FINGERPRINT_ON_CHANGE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum FingerprintMode {
    /// Record it (the default).
    #[default]
    Ignore,
    /// Refuse it.
    Refuse,
    /// Refuse it and void the round.
    Void,
}

impl std::str::FromStr for FingerprintMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            "" | "ignore" => Ok(Self::Ignore),
            "refuse" => Ok(Self::Refuse),
            "void" => Ok(Self::Void),
            other => Err(format!(
                "Configuration value [approvals.fingerprint.on_change] must be one of [ignore, refuse, void], [{other}] given."
            )),
        }
    }
}

impl From<&str> for FingerprintMode {
    /// A default written in code.
    ///
    /// # Panics
    ///
    /// On an unknown mode: a bug in the package.
    fn from(value: &str) -> Self {
        match value.parse() {
            Ok(mode) => mode,
            Err(error) => panic!("{error}"),
        }
    }
}

impl std::fmt::Display for FingerprintMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Ignore => "ignore",
            Self::Refuse => "refuse",
            Self::Void => "void",
        })
    }
}
