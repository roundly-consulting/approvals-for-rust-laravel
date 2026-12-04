use laravel::stream::TryStreamExt;

use crate::data;
use crate::error::ApprovalsError;
use crate::models::ApprovalConfirmation;
use crate::support::time;

const PAGE: u64 = 200;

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
        // Walked in id pages of 200, like the PHP twin's `lazyById(200)`: a sweep after a long gap
        // never loads every overdue row at once.
        let mut pages = query.chunk_by_id(PAGE);
        let mut count = 0;
        while let Some(page) = pages.try_next().await? {
            for mut confirmation in page {
                if confirmation.lapse_if_overdue(Some(now)).await? {
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}
