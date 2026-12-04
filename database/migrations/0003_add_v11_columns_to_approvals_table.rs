//! Who physically decided (a delegate), the weight a decision carries and its stage.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("approvals", |table| {
            table.nullable_morphs("decided_by");
            // Quoted, as the PHP twin's SQLite schema reads the default back.
            table.integer("weight").unsigned().default("1");
            table.big_integer("approval_request_stage_id").unsigned().nullable().index();
        })
        .await
}
