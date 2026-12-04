//! Active delegations, and the context (scope) a round counts them in.

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::error::ApprovalsError;
use crate::models::{ApprovalDelegation, ApprovalRequest};
use crate::support::contracts::scope_resolver;

/// Where delegations count: anywhere, or only the unscoped ones plus those limited to a scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DelegationContext {
    Anywhere,
    Within(Option<ModelRef>),
}

impl DelegationContext {
    /// The context of `scope`: within it when given, anywhere otherwise.
    pub(crate) fn of(scope: Option<&ModelRef>) -> Self {
        scope.map_or(Self::Anywhere, |scope| Self::Within(Some(scope.clone())))
    }

    /// The context `round` counts delegations in: the scope resolver's, anywhere without one.
    pub(crate) async fn for_round(round: Option<&ApprovalRequest>) -> Result<Self, ApprovalsError> {
        let Some(round) = round else {
            return Ok(Self::Anywhere);
        };
        let Some(resolver) = scope_resolver().await else {
            return Ok(Self::Anywhere);
        };
        Ok(Self::Within(resolver.scope_of(round).await?))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Delegator,
    Delegate,
}

/// The active delegations on `side` of `model`, newest first.
pub(crate) async fn active(
    side: Side,
    model: &ModelRef,
    at: Option<Timestamp>,
    context: &DelegationContext,
) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
    let at = at.unwrap_or_else(crate::support::time::now);
    let party = match side {
        Side::Delegator => ApprovalDelegation::from_delegator(model),
        Side::Delegate => ApprovalDelegation::to_delegate(model),
    };
    let query = ApprovalDelegation::query()
        .filter(party)
        .filter(ApprovalDelegation::kept())
        .filter(ApprovalDelegation::active_at(at));
    let query = match context {
        DelegationContext::Anywhere => query,
        DelegationContext::Within(scope) => query.filter(ApprovalDelegation::within(scope.as_ref())),
    };
    Ok(query.order_by(ApprovalDelegation::id.desc()).get().await?)
}

/// The active delegations to `delegate` counting in `round`, newest first.
pub(crate) async fn to_in_round(
    delegate: &ModelRef,
    round: Option<&ApprovalRequest>,
) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
    active(
        Side::Delegate,
        delegate,
        None,
        &DelegationContext::for_round(round).await?,
    )
    .await
}

/// The active delegations from `delegator` counting in `round`, newest first.
pub(crate) async fn from_in_round(
    delegator: &ModelRef,
    round: Option<&ApprovalRequest>,
) -> Result<Vec<ApprovalDelegation>, ApprovalsError> {
    active(
        Side::Delegator,
        delegator,
        None,
        &DelegationContext::for_round(round).await?,
    )
    .await
}
