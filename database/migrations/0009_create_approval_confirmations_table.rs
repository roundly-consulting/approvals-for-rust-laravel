//! Single-use confirmations: one person confirms one exact action (its payload hash), once.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("approval_confirmations", |table| {
            table.id();
            // `APPROVALS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the host morph columns.
            #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
            table.morphs("subject");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("subject");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("subject");
            #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
            table.morphs("person");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("person");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("person");
            table.string("payload_hash");
            table.string("status").default("pending").index();
            table.text("reason").nullable();
            table.timestamp("expires_at").nullable().index();
            table.timestamp("resolved_at").nullable();
            table.timestamps();
        })
        .await
}
