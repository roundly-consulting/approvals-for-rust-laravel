//! Who may not decide on an approvable: the round's own exclusions plus the resolver's.

use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::NamedApprover;
use crate::error::ApprovalsError;
use crate::models::ApprovalRequest;
use crate::support::contracts::exclusion_resolver;
use crate::support::keys::key_of;

/// The actors excluded from deciding on `approvable` within `request`.
pub(crate) async fn excluded_for(
    approvable: &ModelRef,
    request: Option<&ApprovalRequest>,
) -> Result<Vec<NamedApprover>, ApprovalsError> {
    let mut excluded = request.map_or_else(Vec::new, ApprovalRequest::excluded);
    if let Some(resolver) = exclusion_resolver().await {
        for actor in resolver.excluded_approvers(approvable, request).await? {
            // An actor whose key isn't an integer can't be stored, so it can't decide either.
            if let Ok(id) = key_of(&actor) {
                excluded.push(NamedApprover::new(actor.kind.clone(), id, 1));
            }
        }
    }
    Ok(excluded)
}

/// Whether `actor` is among `excluded`.
#[must_use]
pub(crate) fn is_excluded(excluded: &[NamedApprover], actor: &ModelRef) -> bool {
    NamedApprover::list_includes(excluded, actor)
}
