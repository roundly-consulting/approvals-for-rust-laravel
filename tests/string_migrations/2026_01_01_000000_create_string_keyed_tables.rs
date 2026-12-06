use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("reviewers", |table| {
            #[cfg(feature = "uuid-keys")]
            table.uuid("id").primary();
            #[cfg(feature = "ulid-keys")]
            table.ulid("id").primary();
            table.string("name").default("reviewer");
            table.integer("weight").default("1");
            table.timestamps();
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("releases", |table| {
            #[cfg(feature = "uuid-keys")]
            table.uuid("id").primary();
            #[cfg(feature = "ulid-keys")]
            table.ulid("id").primary();
            table.string("title").default("release");
            table.text("version").nullable();
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("squads", |table| {
            #[cfg(feature = "uuid-keys")]
            table.uuid("id").primary();
            #[cfg(feature = "ulid-keys")]
            table.ulid("id").primary();
            table.string("name").default("squad");
            table.timestamps();
        })
        .await
}
