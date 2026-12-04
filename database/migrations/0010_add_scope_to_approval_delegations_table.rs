//! The one context (a team, a tenant) a delegation is limited to; NULL counts everywhere.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("approval_delegations", |table| {
            table.nullable_morphs("scope");
            table
                .index(["delegate_id", "delegate_type", "scope_id", "scope_type"])
                .name("approval_delegations_delegate_scope_index");
        })
        .await
}
