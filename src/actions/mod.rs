//! The use cases, one struct per action with one `execute`. The manager (and the
//! [`approvals()`](crate::approvals) helper) reaches every one of them.

mod answering;
mod approve;
mod cancel_approval;
mod close_approval_request;
mod confirm;
mod decline;
mod delegate_approvals;
mod expire_approvals;
mod expire_confirmations;
mod open_approval_request;
mod open_workflow_request;
mod recheck_approval_threshold;
mod reject;
mod replace_request_approvers;
mod replace_stage_approvers;
mod replacing;
mod request_approval;
mod request_confirmation;
mod request_staged_approval;
mod revoke_approval_delegation;
pub(crate) mod shared;
mod toggle_approval;
mod void_changed_approval_requests;

pub use approve::Approve;
pub use cancel_approval::CancelApproval;
pub use close_approval_request::CloseApprovalRequest;
pub use confirm::Confirm;
pub use decline::Decline;
pub use delegate_approvals::DelegateApprovals;
pub use expire_approvals::ExpireApprovals;
pub use expire_confirmations::ExpireConfirmations;
pub use open_approval_request::OpenApprovalRequest;
pub use open_workflow_request::OpenWorkflowRequest;
pub use recheck_approval_threshold::RecheckApprovalThreshold;
pub use reject::Reject;
pub use replace_request_approvers::ReplaceRequestApprovers;
pub use replace_stage_approvers::ReplaceStageApprovers;
pub use request_approval::RequestApproval;
pub use request_confirmation::RequestConfirmation;
pub use request_staged_approval::RequestStagedApproval;
pub use revoke_approval_delegation::RevokeApprovalDelegation;
pub use toggle_approval::ToggleApproval;
pub use void_changed_approval_requests::VoidChangedApprovalRequests;
