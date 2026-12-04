//! The stages of a staged round, in order: each with its own rule and approvers.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("approval_request_stages", |table| {
            table.id();
            table.big_integer("approval_request_id").unsigned().index();
            table.integer("position").unsigned();
            table.string("name").nullable();
            table.string("rule");
            table.integer("quorum").unsigned().nullable();
            table.integer("required_approvers").unsigned().nullable();
            table.json("approvers").nullable();
            table.string("status").default("pending").index();
            table.timestamp("opened_at").nullable();
            table.timestamp("cleared_at").nullable();
            table.timestamps();
            table.soft_deletes();
            table.index(["approval_request_id", "position"]);
        })
        .await
}
