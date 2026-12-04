//! The service provider: config, translations, the API, migrations, commands and the host
//! model registry.

use std::fmt;
use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::embed::Embedded;
use laravel::foundation::ServiceProvider;
use package_toolkit_for_rust_laravel::{reference, translation};

use crate::NAMESPACE;
use crate::config::ApprovalsConfig;
use crate::contract::ApprovalsApi;
use crate::error::ApprovalsError;
use crate::manager::ApprovalsManager;
use crate::support::contracts::DecisionGate;
use crate::support::registry::HostModels;
use crate::traits::{GivesApprovals, HasApprovals};

static LANG: Embedded = laravel::embed!("resources/lang");

laravel::db::migrations!(fn migrations = "database/migrations");

type Registration = Arc<dyn Fn(&HostModels) + Send + Sync>;

/// Registers the package: config, translations, the API, migrations, the `approvals:*`
/// commands, and the host models whose weight, fingerprint and existence it reads back.
///
/// ```ignore
/// providers.add(ApprovalsServiceProvider::new().approver::<User>().approvable::<Post>());
/// ```
#[derive(Clone, Default)]
pub struct ApprovalsServiceProvider {
    models: Vec<Registration>,
}

impl fmt::Debug for ApprovalsServiceProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApprovalsServiceProvider")
            .field("models", &self.models.len())
            .finish()
    }
}

impl ApprovalsServiceProvider {
    /// The provider, with no host models yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the approver model `M`: its [`GivesApprovals::approval_weight`] counts when it
    /// is named, and the threshold re-check can tell whether it still exists.
    #[must_use]
    pub fn approver<M: GivesApprovals>(mut self) -> Self {
        self.models.push(Arc::new(HostModels::approver::<M>));
        self
    }

    /// Registers the approvable model `M`: its [`HasApprovals::approval_fingerprint`] is stamped
    /// on every round and decision, and checked when the subject changes.
    #[must_use]
    pub fn approvable<M: HasApprovals>(mut self) -> Self {
        self.models.push(Arc::new(HostModels::approvable::<M>));
        self
    }
}

impl ServiceProvider for ApprovalsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
        translation::register(NAMESPACE, &LANG);
        reference::register_default(app);
        app.instance_as(Arc::new(ApprovalsManager) as Arc<dyn ApprovalsApi>);
        let models = HostModels::default();
        for registration in &self.models {
            registration(&models);
        }
        app.instance(models);
        if app.config().section::<ApprovalsConfig>().run_migrations {
            app.migrations().add(migrations());
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config().section::<ApprovalsConfig>().clone();
        config.validate().map_err(ApprovalsError::InvalidConfiguration)?;
        if config.authorization.0 && app.resolve::<dyn DecisionGate>().await.is_err() {
            return Err(ApprovalsError::InvalidConfiguration(
                "[APPROVALS_AUTHORIZATION] is on, but no DecisionGate is bound in the container.".to_owned(),
            )
            .into());
        }
        Ok(())
    }
}
