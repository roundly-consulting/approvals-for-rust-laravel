use laravel::model::create;

use crate::data;
use crate::error::ApprovalsError;
use crate::events::ApprovalDelegated;
use crate::models::ApprovalDelegation;
use crate::support::{keys, time};

/// Hands a delegator's approval authority to a delegate for a window, optionally only within
/// one context.
#[derive(Debug, Clone, Copy, Default)]
pub struct DelegateApprovals;

impl DelegateApprovals {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::SelfDelegation`], [`ApprovalsError::DelegationEndsBeforeStart`], a key
    /// that isn't an integer, or a database error.
    pub async fn execute(&self, input: data::Delegate) -> Result<ApprovalDelegation, ApprovalsError> {
        let delegator_id = keys::key_of(&input.delegator)?;
        let delegate_id = keys::key_of(&input.delegate)?;
        if input.delegator.kind == input.delegate.kind && delegator_id == delegate_id {
            return Err(ApprovalsError::SelfDelegation);
        }
        let starts_at = input.starts_at.map(time::second);
        let ends_at = input.ends_at.map(time::second);
        if let (Some(starts_at), Some(ends_at)) = (starts_at, ends_at)
            && ends_at < starts_at
        {
            return Err(ApprovalsError::DelegationEndsBeforeStart { starts_at, ends_at });
        }
        let (scope_type, scope_id) = match &input.scope {
            Some(scope) => (Some(scope.kind.clone()), Some(keys::key_of(scope)?)),
            None => (None, None),
        };
        let delegation = create!(ApprovalDelegation {
            delegator_type: input.delegator.kind.as_str(),
            delegator_id: delegator_id,
            delegate_type: input.delegate.kind.as_str(),
            delegate_id: delegate_id,
            starts_at: starts_at,
            ends_at: ends_at,
            scope_type: scope_type,
            scope_id: scope_id,
        })
        .await?;
        ApprovalDelegated {
            delegation: delegation.clone(),
        }
        .dispatch()
        .await?;
        Ok(delegation)
    }
}
