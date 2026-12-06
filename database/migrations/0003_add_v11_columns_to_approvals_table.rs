//! Who physically decided (a delegate), the weight a decision carries and its stage.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("approvals", |table| {
            // `APPROVALS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the host morph columns.
            #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
            table.nullable_morphs("decided_by");
            #[cfg(feature = "uuid-keys")]
            table.nullable_uuid_morphs("decided_by");
            #[cfg(feature = "ulid-keys")]
            table.nullable_ulid_morphs("decided_by");
            // Quoted, as the PHP twin's SQLite schema reads the default back.
            table.integer("weight").unsigned().default("1");
            table.big_integer("approval_request_stage_id").unsigned().nullable().index();
        })
        .await
}
