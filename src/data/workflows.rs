use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde::{Deserialize, Serialize};

use crate::enums::ApprovalRule;

/// One stage of a staged round: its approvers (none named lets anyone decide it), rule and name.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StageDefinition {
    /// The stage's named approvers.
    pub approvers: Vec<ModelRef>,
    /// How it resolves.
    pub rule: ApprovalRule,
    /// The quorum/weighted threshold.
    pub quorum: Option<i64>,
    /// Its name (what `replace_stage_approvers` addresses it by).
    pub name: Option<String>,
    /// The approvals it needs; one per named approver when `None`.
    pub required_approvers: Option<i64>,
}

impl StageDefinition {
    /// A unanimous stage of `approvers`.
    #[must_use]
    pub fn new(approvers: impl IntoIterator<Item = ModelRef>) -> Self {
        Self {
            approvers: approvers.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Names the stage.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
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

    /// Resolves once the approvers' summed weight reaches `threshold`.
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
}

/// A named, reusable round shape: flat (one rule) or staged (a list of stage shapes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowPreset {
    /// The preset's name.
    pub name: String,
    /// A flat preset's rule.
    pub rule: ApprovalRule,
    /// A flat preset's threshold.
    pub quorum: Option<i64>,
    /// A flat preset's headcount.
    pub required_approvers: Option<i64>,
    /// The round's deadline, in seconds from opening.
    pub expiry: Option<i64>,
    /// The stages of a staged preset (empty for a flat one).
    pub stages: Vec<WorkflowStagePreset>,
    /// Whether a rejected stage rejects the round.
    pub reject_on_stage_rejection: bool,
}

impl WorkflowPreset {
    /// A flat, unanimous preset.
    pub fn flat(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            rule: ApprovalRule::Unanimous,
            quorum: None,
            required_approvers: None,
            expiry: None,
            stages: Vec::new(),
            reject_on_stage_rejection: true,
        }
    }

    /// A staged preset.
    pub fn staged(name: impl Into<String>, stages: impl IntoIterator<Item = WorkflowStagePreset>) -> Self {
        Self {
            stages: stages.into_iter().collect(),
            ..Self::flat(name)
        }
    }

    /// Sets a flat preset's rule (and its threshold).
    #[must_use]
    pub fn rule(mut self, rule: ApprovalRule, quorum: Option<i64>) -> Self {
        self.rule = rule;
        self.quorum = quorum;
        self
    }

    /// Sets a flat preset's headcount.
    #[must_use]
    pub fn requiring(mut self, required: i64) -> Self {
        self.required_approvers = Some(required);
        self
    }

    /// Sets the round's deadline, in seconds from opening.
    #[must_use]
    pub fn expiring_after(mut self, seconds: i64) -> Self {
        self.expiry = Some(seconds);
        self
    }

    /// Keeps a staged round going past a rejected stage.
    #[must_use]
    pub fn continue_on_rejection(mut self) -> Self {
        self.reject_on_stage_rejection = false;
        self
    }

    /// Whether it is staged.
    #[must_use]
    pub fn is_staged(&self) -> bool {
        !self.stages.is_empty()
    }
}

/// One stage shape of a staged preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStagePreset {
    /// How it resolves.
    pub rule: ApprovalRule,
    /// The approvals it needs (at least 1).
    pub required_approvers: i64,
    /// Its threshold.
    pub quorum: Option<i64>,
    /// Its name.
    pub name: Option<String>,
}

impl WorkflowStagePreset {
    /// A stage needing `required` approvals under `rule`.
    #[must_use]
    pub fn new(rule: ApprovalRule, required: i64) -> Self {
        Self {
            rule,
            required_approvers: required,
            quorum: None,
            name: None,
        }
    }

    /// Names it.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets its threshold.
    #[must_use]
    pub fn quorum(mut self, quorum: i64) -> Self {
        self.quorum = Some(quorum);
        self
    }
}
