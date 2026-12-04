use crate::data;
use crate::error::ApprovalsError;
use crate::models::ApprovalConfirmation;
use crate::support::time;

/// Lapses the open confirmations past their expiry, optionally only on one subject type.
/// Returns how many it lapsed.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpireConfirmations;

impl ExpireConfirmations {
    /// Runs it.
    ///
    /// # Errors
    ///
    /// A database error, or a listener's.
    pub async fn execute(&self, input: data::Sweep) -> Result<u64, ApprovalsError> {
        let now = input.at.unwrap_or_else(time::now);
        let query = ApprovalConfirmation::query().filter(ApprovalConfirmation::overdue_at(now));
        let query = match &input.subject_type {
            Some(kind) => query.filter(ApprovalConfirmation::subject_type.eq(kind.as_str())),
            None => query,
        };
        let mut count = 0;
        for mut confirmation in query.order_by(ApprovalConfirmation::id.asc()).get().await? {
            if confirmation.lapse_if_overdue(Some(now)).await? {
                count += 1;
            }
        }
        Ok(count)
    }
}
