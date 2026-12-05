//! The seams a host fills by binding a service: the decision gate, the exclusion resolver and
//! the delegation scope resolver (the PHP twin's `Gate`, `approvals.exclusions.resolver` and
//! `approvals.delegations.scope_resolver`).

use std::sync::Arc;

use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::config::ApprovalsConfig;
use crate::error::ApprovalsError;
use crate::models::ApprovalRequest;

/// Decides whether an actor may decide on an approvable, while `APPROVALS_AUTHORIZATION` is on.
///
/// ```ignore
/// app.instance_as(Arc::new(TeamGate) as Arc<dyn DecisionGate>);
/// ```
#[async_trait]
pub trait DecisionGate: Send + Sync {
    /// Whether `actor` may `ability` (`APPROVALS_AUTHORIZATION_ABILITY`) on `approvable`.
    async fn allows(&self, ability: &str, actor: &ModelRef, approvable: &ModelRef) -> laravel::Result<bool>;
}

/// Names the actors who may never decide on an approvable, app-wide (its author, say). An
/// excluded actor can neither decide nor be asked, can't act as anyone's delegate, no delegate
/// can decide for it, and it can't be named as an approver.
#[async_trait]
pub trait ResolvesExcludedApprovers: Send + Sync {
    /// The actors excluded from deciding on `approvable`, within `request` when the decision
    /// belongs to a round (`None` for a standalone decision, and while a round is being opened).
    async fn excluded_approvers(
        &self,
        approvable: &ModelRef,
        request: Option<&ApprovalRequest>,
    ) -> laravel::Result<Vec<ModelRef>>;
}

/// Names the context (a team, a tenant) a round belongs to, so a delegation limited to one
/// context counts only there. With a resolver bound, a round counts the unscoped delegations
/// plus those limited to its scope; without one, every delegation counts everywhere.
#[async_trait]
pub trait ResolvesDelegationScope: Send + Sync {
    /// The context `round` belongs to, or `None`.
    async fn scope_of(&self, round: &ApprovalRequest) -> laravel::Result<Option<ModelRef>>;
}

/// Whether the decision gate is on.
pub(crate) fn gate_enabled() -> bool {
    ApprovalsConfig::current().authorization.0
}

/// Whether `actor` may decide on `approvable`: always while the gate is off.
pub(crate) async fn gate_allows(actor: &ModelRef, approvable: &ModelRef) -> Result<bool, ApprovalsError> {
    let config = ApprovalsConfig::current();
    if !config.authorization.0 {
        return Ok(true);
    }
    let gate: Arc<dyn DecisionGate> = Arc::from(
        package_toolkit_for_rust_laravel::app::resolve::<dyn DecisionGate>()
            .await
            .map_err(|_| {
                ApprovalsError::InvalidConfiguration(
                    "[APPROVALS_AUTHORIZATION] is on, but no DecisionGate is bound in the container.".to_owned(),
                )
            })?,
    );
    Ok(gate.allows(&config.authorization_ability.0, actor, approvable).await?)
}

/// The bound exclusion resolver, if any.
pub(crate) async fn exclusion_resolver() -> Option<Arc<dyn ResolvesExcludedApprovers>> {
    package_toolkit_for_rust_laravel::app::resolve::<dyn ResolvesExcludedApprovers>()
        .await
        .ok()
        .map(Arc::from)
}

/// The bound delegation scope resolver, if any.
pub(crate) async fn scope_resolver() -> Option<Arc<dyn ResolvesDelegationScope>> {
    package_toolkit_for_rust_laravel::app::resolve::<dyn ResolvesDelegationScope>()
        .await
        .ok()
        .map(Arc::from)
}
