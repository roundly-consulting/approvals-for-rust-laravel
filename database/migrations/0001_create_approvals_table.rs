//! One row per decision: who decided (the actor), on what (the approvable), in which slot
//! (standalone, a request, or a request's stage), and its status.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("approvals", |table| {
            table.id();
            table.morphs("actor");
            table.morphs("approvable");
            table.string("status").default("approved").index();
            table.text("reason").nullable();
            table.nullable_morphs("approval_request");
            // The slot an actor holds one live decision in: '' standalone, `r{request}`, or
            // `r{request}:s{stage}`.
            table.string("decision_scope").length(64).default("");
            // True while the decision is the actor's live one in its slot, NULL otherwise, so the
            // unique index below holds one live decision per slot and any number of past ones.
            table.boolean("live").nullable();
            table.timestamp("decided_at").nullable();
            table.timestamp("expires_at").nullable().index();
            table.timestamps();
            table.soft_deletes();
            table
                .index(["actor_id", "actor_type", "approvable_id", "approvable_type"])
                .name("approvals_actor_approvable_status_index");
            table
                .unique([
                    "approvable_type",
                    "approvable_id",
                    "actor_type",
                    "actor_id",
                    "decision_scope",
                    "live",
                ])
                .name("approvals_live_decision_unique");
        })
        .await
}
