//! The `approvals:*` console commands, with the PHP twin's names and output.

use laravel::console::{Console, command};

use crate::data::Sweep;
use crate::helper::api;

/// Lapses the decisions and rounds past their expiry. The count goes to stdout, as the PHP
/// twin's `info()` line does.
#[command("approvals:expire")]
pub async fn expire(console: &mut Console) -> laravel::Result<u8> {
    let count = api().await?.expire(Sweep::now()).await?;
    console.line(format!("Expired {count} approval(s) and request(s)."));
    Ok(0)
}

/// Lapses the confirmations past their expiry.
#[command("approvals:expire-confirmations")]
pub async fn expire_confirmations(console: &mut Console) -> laravel::Result<u8> {
    let count = api().await?.expire_confirmations(Sweep::now()).await?;
    console.line(format!("Expired {count} confirmation(s)."));
    Ok(0)
}
