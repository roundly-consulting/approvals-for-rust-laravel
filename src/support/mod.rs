//! The package's internals behind the actions.

pub(crate) mod approvers;
pub(crate) mod checker;
pub(crate) mod contracts;
pub(crate) mod delegations;
pub(crate) mod exclusions;
pub(crate) mod fingerprint;
pub(crate) mod keys;
pub(crate) mod registry;
pub mod rules;
pub(crate) mod scope;

/// The slot key of a decision in `request` (and `stage`): `''`, `r{request}` or
/// `r{request}:s{stage}`, the PHP twin's `DecisionScope::key`.
#[must_use]
pub fn scope_key(request: Option<i64>, stage: Option<i64>) -> String {
    scope::key(request, stage)
}
pub(crate) mod time;
pub(crate) mod workflows;
