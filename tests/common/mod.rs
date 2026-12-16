//! Host fixtures: an approver `User` (weights, soft deletes), an approvable `Post` (a version
//! fingerprint) and a `Team` scope, and the test application.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use approvals_for_rust_laravel::models::ApprovalRequest;
use approvals_for_rust_laravel::{
    ApprovalsServiceProvider, DecisionGate, GivesApprovals, HasApprovals, RequiresApproval, ResolvesDelegationScope,
    ResolvesExcludedApprovers, SoftDeletable,
};
use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

laravel::db::migrations!(fn fixture_migrations = "tests/migrations");

pub const DIR: &str = env!("CARGO_MANIFEST_DIR");

#[model(morph = "user")]
pub struct User {
    pub id: i64,
    #[default]
    pub name: String,
    #[default]
    pub weight: i64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub deleted_at: Option<Timestamp>,
}

impl SoftDeletable for User {
    const DELETED_AT: Option<&'static str> = Some("deleted_at");
}

impl GivesApprovals for User {
    fn approval_weight(&self, _approvable: Option<&ModelRef>) -> i64 {
        self.weight
    }
}

#[model(morph = "post")]
pub struct Post {
    pub id: i64,
    #[default]
    pub title: String,
    pub version: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HasApprovals for Post {
    fn approval_fingerprint(&self) -> Option<String> {
        self.version.clone()
    }
}

impl RequiresApproval for Post {}

#[model(morph = "team")]
pub struct Team {
    pub id: i64,
    #[default]
    pub name: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

pub fn on_sqlite() -> bool {
    std::env::var("DB_CONNECTION").map_or(true, |connection| connection == "sqlite")
}

pub fn provider() -> ApprovalsServiceProvider {
    ApprovalsServiceProvider::new().approver::<User>().approvable::<Post>()
}

pub fn configure_with(provider: ApprovalsServiceProvider) -> ApplicationBuilder {
    testing_for_rust_laravel::app::configure(DIR, provider)
        .with_envs([
            (
                "DB_CONNECTION",
                std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned()),
            ),
            (
                "DATABASE_URL",
                std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned()),
            ),
        ])
        .with_migrations(fixture_migrations())
        .refresh_database()
}

pub fn configure() -> ApplicationBuilder {
    configure_with(provider())
}

pub fn create() -> Application {
    configure().create()
}

/// Settings for one test, as `APPROVALS_*` env pairs.
pub fn create_with(envs: &[(&str, &str)]) -> Application {
    configure()
        .with_envs(envs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())))
        .create()
}

pub fn r<M: laravel::model::Model<Key = i64>>(model: &M) -> ModelRef {
    ModelRef::new(M::META.morph, *M::META.key.get(model))
}

pub async fn user(name: &str) -> laravel::Result<User> {
    create!(User { name: name }).await
}

pub async fn weighted(name: &str, weight: i64) -> laravel::Result<User> {
    create!(User {
        name: name,
        weight: weight
    })
    .await
}

pub async fn post() -> laravel::Result<Post> {
    create!(Post { title: "post" }).await
}

pub async fn versioned(version: &str) -> laravel::Result<Post> {
    create!(Post {
        title: "post",
        version: Some(version.to_owned())
    })
    .await
}

pub async fn team(name: &str) -> laravel::Result<Team> {
    create!(Team { name: name }).await
}

/// A gate allowing only the listed users.
pub struct AllowList(pub Vec<ModelRef>);

#[async_trait]
impl DecisionGate for AllowList {
    async fn allows(&self, ability: &str, actor: &ModelRef, _approvable: &ModelRef) -> laravel::Result<bool> {
        Ok(ability == "decide-approval" && self.0.contains(actor))
    }
}

/// Excludes an author per approvable, like the PHP twin's `AuthorExclusionResolver`, and
/// records the round each call was made in.
#[derive(Default)]
pub struct Authors {
    authors: Mutex<Vec<(ModelRef, ModelRef)>>,
    /// The round of each call (`None` standalone and while a round opens).
    pub calls: Mutex<Vec<Option<i64>>>,
}

impl Authors {
    /// Makes `author` the author of `approvable`.
    pub fn author(&self, approvable: &ModelRef, author: &ModelRef) {
        if let Ok(mut authors) = self.authors.lock() {
            authors.push((approvable.clone(), author.clone()));
        }
    }

    pub fn calls(&self) -> Vec<Option<i64>> {
        self.calls.lock().map_or_default(|calls| calls.clone())
    }
}

#[async_trait]
impl ResolvesExcludedApprovers for Authors {
    async fn excluded_approvers(
        &self,
        approvable: &ModelRef,
        request: Option<&ApprovalRequest>,
    ) -> laravel::Result<Vec<ModelRef>> {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(request.map(|request| request.id));
        }
        Ok(self.authors.lock().map_or_default(|authors| {
            authors
                .iter()
                .filter(|(subject, _)| subject == approvable)
                .map(|(_, author)| author.clone())
                .collect()
        }))
    }
}

/// Places subjects in teams, like the PHP twin's `TeamScopeResolver`.
#[derive(Default)]
pub struct Placement(Mutex<Vec<(ModelRef, ModelRef)>>);

impl Placement {
    /// Moves `subject` into `team`.
    pub fn place(&self, subject: &ModelRef, team: &ModelRef) {
        if let Ok(mut placed) = self.0.lock() {
            placed.retain(|(placed, _)| placed != subject);
            placed.push((subject.clone(), team.clone()));
        }
    }
}

#[async_trait]
impl ResolvesDelegationScope for Placement {
    async fn scope_of(&self, round: &ApprovalRequest) -> laravel::Result<Option<ModelRef>> {
        let subject = round.subject();
        Ok(self.0.lock().ok().and_then(|placed| {
            placed
                .iter()
                .find(|(placed, _)| Some(placed) == subject.as_ref())
                .map(|(_, team)| team.clone())
        }))
    }
}

pub fn bind_gate(app: &Application, allowed: Vec<ModelRef>) {
    app.swap_as(Arc::new(AllowList(allowed)) as Arc<dyn DecisionGate>);
}

pub fn bind_authors(app: &Application) -> Arc<Authors> {
    let authors = Arc::new(Authors::default());
    app.swap_as(authors.clone() as Arc<dyn ResolvesExcludedApprovers>);
    authors
}

pub fn bind_placement(app: &Application) -> Arc<Placement> {
    let placement = Arc::new(Placement::default());
    app.swap_as(placement.clone() as Arc<dyn ResolvesDelegationScope>);
    placement
}

/// The app with the decision gate on, allowing every actor (swap in a [`Blocking`] gate to deny
/// some).
pub fn create_gated() -> Application {
    configure()
        .with_env("APPROVALS_AUTHORIZATION", "true")
        .with_services(|app| {
            app.instance_as(Arc::new(Blocking(Vec::new())) as Arc<dyn DecisionGate>);
        })
        .create()
}

/// Denies the listed actors.
pub fn block(app: &Application, blocked: Vec<ModelRef>) {
    app.swap_as(Arc::new(Blocking(blocked)) as Arc<dyn DecisionGate>);
}

/// Allows `decide-approval` to every actor except the listed ones.
pub struct Blocking(pub Vec<ModelRef>);

#[async_trait]
impl DecisionGate for Blocking {
    async fn allows(&self, ability: &str, actor: &ModelRef, _approvable: &ModelRef) -> laravel::Result<bool> {
        Ok(ability == "decide-approval" && !self.0.contains(actor))
    }
}
