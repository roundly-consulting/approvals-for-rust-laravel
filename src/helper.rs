//! The facade stand-in: the API as registered in the container.

use laravel::container::Inject;

use crate::contract::ApprovalsApi;
use crate::error::ApprovalsError;

/// The package's API, as registered in the container: the manager, or a fake in tests.
///
/// # Errors
///
/// When the provider isn't registered.
pub async fn approvals() -> laravel::Result<Inject<dyn ApprovalsApi>> {
    laravel::resolve::<dyn ApprovalsApi>().await
}

/// [`approvals()`], with the package's error.
pub(crate) async fn api() -> Result<Inject<dyn ApprovalsApi>, ApprovalsError> {
    Ok(approvals().await?)
}
