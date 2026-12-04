//! A multi-approver round on a subject: its rule, the approvers it names and its outcome.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("approval_requests", |table| {
            table.id();
            table.nullable_morphs("subject");
            table.string("rule");
            table.integer("quorum").unsigned().nullable();
            table.integer("required_approvers").unsigned().nullable();
            // `[{type, id, weight}]`: only they may decide; NULL lets anyone decide.
            table.json("approvers").nullable();
            table.string("status").default("pending").index();
            table.timestamp("resolved_at").nullable();
            table.timestamp("expires_at").nullable().index();
            table.timestamps();
            table.soft_deletes();
        })
        .await
}
