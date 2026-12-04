//! Single-use confirmations: one person confirms one exact action (its payload hash), once.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("approval_confirmations", |table| {
            table.id();
            table.morphs("subject");
            table.morphs("person");
            table.string("payload_hash");
            table.string("status").default("pending").index();
            table.text("reason").nullable();
            table.timestamp("expires_at").nullable().index();
            table.timestamp("resolved_at").nullable();
            table.timestamps();
        })
        .await
}
