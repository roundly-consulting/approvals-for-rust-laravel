//! The slot a decision occupies: standalone (`''`), one request (`r{id}`), or one stage of a
//! staged request (`r{id}:s{stage}`). An actor holds at most one live decision per slot, which
//! the `approvals_live_decision_unique` index enforces.

/// The standalone slot.
pub const STANDALONE: &str = "";

/// The slot key of a decision in `request` (and `stage`).
#[must_use]
pub fn key(request: Option<i64>, stage: Option<i64>) -> String {
    match (request, stage) {
        (None, _) => STANDALONE.to_owned(),
        (Some(request), None) => format!("r{request}"),
        (Some(request), Some(stage)) => format!("r{request}:s{stage}"),
    }
}
