//! An approver handing its authority to a delegate, for a window.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("approval_delegations", |table| {
            table.id();
            table.morphs("delegator");
            table.morphs("delegate");
            table.timestamp("starts_at").nullable();
            table.timestamp("ends_at").nullable().index();
            table.timestamp("revoked_at").nullable().index();
            table.timestamps();
            table.soft_deletes();
            table
                .index(["delegate_id", "delegate_type", "delegator_id", "delegator_type"])
                .name("approval_delegations_delegate_delegator_index");
        })
        .await
}
