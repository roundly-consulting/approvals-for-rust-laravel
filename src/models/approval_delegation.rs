use laravel::db::{Condition, any};
use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::error::ApprovalsError;
use crate::support::keys::{key_of, reference};
use crate::support::time;

/// An approver (the delegator) handing its approval authority to a delegate for a window,
/// optionally only within one context (`approval_delegations`). Soft-deleted like the PHP
/// twin's.
#[model(table = "approval_delegations", morph = "approval_delegation")]
pub struct ApprovalDelegation {
    /// The key.
    pub id: i64,
    /// The delegator's morph type.
    pub delegator_type: String,
    /// The delegator's key.
    pub delegator_id: i64,
    /// The delegate's morph type.
    pub delegate_type: String,
    /// The delegate's key.
    pub delegate_id: i64,
    /// When it starts (at once when `None`).
    pub starts_at: Option<Timestamp>,
    /// When it ends (never when `None`).
    pub ends_at: Option<Timestamp>,
    /// When it was revoked.
    pub revoked_at: Option<Timestamp>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
    /// Trashed.
    pub deleted_at: Option<Timestamp>,
    /// The context's morph type (everywhere when `None`).
    pub scope_type: Option<String>,
    /// The context's key.
    pub scope_id: Option<i64>,
}

fn none() -> Condition {
    any(Vec::<Condition>::new())
}

impl ApprovalDelegation {
    /// Rows not trashed.
    #[must_use]
    pub fn kept() -> Condition {
        Self::deleted_at.is_null()
    }

    /// Delegations active at `at`: not revoked, started, not ended.
    #[must_use]
    pub fn active_at(at: Timestamp) -> Condition {
        Self::revoked_at.is_null()
            & (Self::starts_at.is_null() | Self::starts_at.le(Some(at)))
            & (Self::ends_at.is_null() | Self::ends_at.ge(Some(at)))
    }

    /// Delegations active now.
    #[must_use]
    pub fn active() -> Condition {
        Self::active_at(time::now())
    }

    /// Delegations in force now or scheduled to start: not revoked, not ended.
    #[must_use]
    pub fn in_force_or_scheduled() -> Condition {
        let now = time::now();
        Self::revoked_at.is_null() & (Self::ends_at.is_null() | Self::ends_at.ge(Some(now)))
    }

    /// Delegations counting within `scope`: the unscoped ones, plus those limited to `scope`.
    #[must_use]
    pub fn within(scope: Option<&ModelRef>) -> Condition {
        let unscoped = Self::scope_type.is_null();
        match scope.and_then(|scope| key_of(scope).ok().map(|id| (scope, id))) {
            Some((scope, id)) => {
                unscoped | (Self::scope_type.eq(Some(scope.kind.clone())) & Self::scope_id.eq(Some(id)))
            }
            None => unscoped,
        }
    }

    /// Delegations from `delegator`.
    #[must_use]
    pub fn from_delegator(delegator: &ModelRef) -> Condition {
        key_of(delegator).map_or_else(
            |_| none(),
            |id| Self::delegator_type.eq(delegator.kind.as_str()) & Self::delegator_id.eq(id),
        )
    }

    /// Delegations to `delegate`.
    #[must_use]
    pub fn to_delegate(delegate: &ModelRef) -> Condition {
        key_of(delegate).map_or_else(
            |_| none(),
            |id| Self::delegate_type.eq(delegate.kind.as_str()) & Self::delegate_id.eq(id),
        )
    }

    /// The delegator.
    #[must_use]
    pub fn delegator(&self) -> ModelRef {
        reference(&self.delegator_type, self.delegator_id)
    }

    /// The delegate.
    #[must_use]
    pub fn delegate(&self) -> ModelRef {
        reference(&self.delegate_type, self.delegate_id)
    }

    /// The context it is limited to.
    #[must_use]
    pub fn scope(&self) -> Option<ModelRef> {
        match (&self.scope_type, self.scope_id) {
            (Some(kind), Some(id)) => Some(reference(kind, id)),
            _ => None,
        }
    }

    /// Whether it is limited to one context.
    #[must_use]
    pub fn is_scoped(&self) -> bool {
        self.scope_type.is_some()
    }

    /// Whether it counts within `scope`.
    #[must_use]
    pub fn counts_within(&self, scope: Option<&ModelRef>) -> bool {
        if !self.is_scoped() {
            return true;
        }
        scope.is_some_and(|scope| {
            self.scope_type.as_deref() == Some(scope.kind.as_str())
                && self.scope_id.map(|id| id.to_string()) == Some(scope.id.to_string())
        })
    }

    /// Whether it is active at `at`.
    #[must_use]
    pub fn is_active_at(&self, at: Timestamp) -> bool {
        self.revoked_at.is_none()
            && self.starts_at.is_none_or(|starts| at >= starts)
            && self.ends_at.is_none_or(|ends| at <= ends)
    }

    /// Whether it is active now.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.is_active_at(time::now())
    }

    /// Revokes it at `at` (now when `None`). Revocation takes effect at once.
    ///
    /// # Errors
    ///
    /// [`ApprovalsError::FutureRevocation`] for a moment in the future, or a database error.
    pub async fn revoke(&mut self, at: Option<Timestamp>) -> Result<(), ApprovalsError> {
        let now = time::now();
        let at = at.map_or(now, time::second);
        if at > now {
            return Err(ApprovalsError::FutureRevocation { at });
        }
        update!(self { revoked_at: Some(at) }).await?;
        Ok(())
    }

    /// Soft-deletes it.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn trash(&mut self) -> Result<(), ApprovalsError> {
        update!(self {
            deleted_at: Some(time::now())
        })
        .await?;
        Ok(())
    }
}

/// Builds delegations: an open-ended one between two random actors.
#[factory(ApprovalDelegation)]
pub struct ApprovalDelegationFactory;

impl ApprovalDelegationFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ApprovalDelegation> {
        create!(ApprovalDelegation {
            delegator_type: "user",
            delegator_id: fake.number(1_i64..=1_000_000),
            delegate_type: "user",
            delegate_id: fake.number(1_i64..=1_000_000),
        })
    }
}
