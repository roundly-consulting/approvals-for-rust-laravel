//! The API's input and output structs (the PHP twin's DTOs and builders).

mod approvers;
mod inputs;
mod outcomes;
mod workflows;

pub use approvers::NamedApprover;
pub use inputs::{
    Approve, Ask, Cancel, Close, Delegate, OpenRequest, OpenStagedRequest, OpenWorkflowRequest, Recheck, Reject,
    ReplaceFlatApprovers, ReplaceStageApprovers, RequestConfirmation, SubjectRounds, Sweep,
};
pub use outcomes::{ApprovalProgress, DecisionTally, ThresholdVerdict};
pub use workflows::{StageDefinition, WorkflowPreset, WorkflowStagePreset};
