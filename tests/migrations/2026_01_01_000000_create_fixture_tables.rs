use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.string("name").default("user");
            table.integer("weight").default("1");
            table.timestamps();
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("posts", |table| {
            table.id();
            table.string("title").default("post");
            table.text("version").nullable();
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("teams", |table| {
            table.id();
            table.string("name").default("team");
            table.timestamps();
        })
        .await
}
