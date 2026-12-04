//! Staged (sequential) rounds, the stage-rejection policy and the workflow preset's name.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("approval_requests", |table| {
            // SQLite reads boolean defaults back as '0' / '1', as the PHP twin writes them.
            table.boolean("staged").default("0").index();
            table.boolean("reject_on_stage_rejection").default("1");
            table.string("workflow").nullable();
        })
        .await
}
