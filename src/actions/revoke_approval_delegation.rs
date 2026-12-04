use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::error::ApprovalsError;
use crate::events::ApprovalDelegationRevoked;
use crate::models::ApprovalDelegation;

/// Revokes a delegator's delegations in force or scheduled (only those to one delegate when
/// given), at once. Returns how many it revoked.
#[derive(Debug, Clone, Copy, Default)]
pub struct RevokeApprovalDelegation;

impl RevokeApprovalDelegation {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn execute(&self, delegator: &ModelRef, delegate: Option<&ModelRef>) -> Result<u64, ApprovalsError> {
        let query = ApprovalDelegation::query()
            .filter(ApprovalDelegation::from_delegator(delegator))
            .filter(ApprovalDelegation::kept())
            .filter(ApprovalDelegation::in_force_or_scheduled());
        let query = match delegate {
            Some(delegate) => query.filter(ApprovalDelegation::to_delegate(delegate)),
            None => query,
        };
        let mut count = 0;
        for mut delegation in query.order_by(ApprovalDelegation::id.asc()).get().await? {
            delegation.revoke(None).await?;
            ApprovalDelegationRevoked { delegation }.dispatch().await?;
            count += 1;
        }
        Ok(count)
    }
}
