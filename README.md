<!-- roundly-hero:start -->
<p align="center">
  <a href="https://roundly-consulting.com/open-source/docs/approvals-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=approvals-for-rust-laravel">
    <img src="https://raw.githubusercontent.com/roundly-consulting/approvals-for-rust-laravel/main/art/hero.png" alt="Approvals for Rust Laravel — Roundly open source" width="100%">
  </a>
</p>
<!-- roundly-hero:end -->

<!-- roundly-badges:start -->
<p align="center">
  <a href="https://crates.io/crates/approvals-for-rust-laravel"><img src="https://img.shields.io/crates/v/approvals-for-rust-laravel?style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://docs.rs/approvals-for-rust-laravel"><img src="https://img.shields.io/docsrs/approvals-for-rust-laravel?style=flat-square&label=docs.rs" alt="docs.rs"></a>
  <a href="https://github.com/roundly-consulting/approvals-for-rust-laravel/actions/workflows/run-tests.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/approvals-for-rust-laravel/run-tests.yml?branch=main&style=flat-square&label=tests" alt="Tests"></a>
  <a href="https://github.com/roundly-consulting/approvals-for-rust-laravel/actions/workflows/lint.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/approvals-for-rust-laravel/lint.yml?branch=main&style=flat-square&label=lint" alt="Lint"></a>
  <a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/donate-support%20our%20open%20source-F24E29?style=flat-square&logo=stripe&logoColor=white" alt="Donate"></a>
  <a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/patreon-become%20a%20patron-F96854?style=flat-square&logo=patreon&logoColor=white" alt="Patreon"></a>
  <a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=approvals-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=flat-square&logo=bitcoin&logoColor=white" alt="Crypto"></a>
</p>
<!-- roundly-badges:end -->

# Approvals for Rust Laravel

Model approvals, rejections and multi-approver sign-off for Laravel Rust. Any model can decide on
any other, and a subject can open a round that resolves by unanimous, quorum, any-one or weighted
rules, as staged pipelines, with delegation, expiry and an event for every transition. Same tables
and rules as its PHP twin, [Approvals for Laravel](https://github.com/roundly-consulting/approvals-for-laravel).

## Installation

Requires Rust 1.99 and Laravel Rust 0.4.

```bash
cargo add approvals-for-rust-laravel
```

The crate's `sqlite`, `postgres` and `mysql` features are for its standalone builds, tests and
docs.rs only: your app's own `laravel-rust` driver feature (`database-postgres`, `database-mysql`
or `database-sqlite`) completes the build. Hosts keyed by UUID or ULID (`APPROVALS_KEY_TYPE`) enable one
feature in `Cargo.toml`:

```toml
approvals-for-rust-laravel = { version = "0.2", features = ["uuid-keys"] } # or "ulid-keys"
```

## Usage

Implement the traits on the deciding model and the decided-on model, and register both:

```rust
use approvals_for_rust_laravel::{ApprovalsServiceProvider, GivesApprovals, HasApprovals, RequiresApproval, SoftDeletable};

impl GivesApprovals for User {}
impl SoftDeletable for User {} // or `const DELETED_AT: Option<&'static str> = Some("deleted_at");`
impl HasApprovals for Invoice {}
impl RequiresApproval for Invoice {}

Application::configure().with_providers(|providers| {
    providers.add(ApprovalsServiceProvider::new().approver::<User>().approvable::<Invoice>());
});
```

Then open a round that needs two of three named approvers. It resolves as their decisions come in:

```rust
use approvals_for_rust_laravel::{ApprovalStatus, Approve, ModelRef, OpenRequest, approvals};

let invoice_ref = ModelRef::of(&invoice);
approvals().await?
    .open_request(OpenRequest::new(invoice_ref.clone()).from([ModelRef::of(&lead), ModelRef::of(&qa), ModelRef::of(&pm)]).quorum(2))
    .await?;

lead.approve(&invoice_ref, None).await?;
invoice.current_approval_status().await?;       // ApprovalStatus::Pending: 1 of 2

intern.approve(&invoice_ref, None).await;       // Err(ApprovalsError::NotAnApprover { .. })

approvals().await?.approve(Approve::new(invoice_ref, ModelRef::of(&qa)).because("Totals check out")).await?;
invoice.current_approval_status().await?;       // ApprovalStatus::Approved
invoice.is_approved().await?;                   // true
```

<!-- roundly-docs:start -->
## Documentation

The full documentation (configuration, every feature and its API, and testing) lives on our
website: **[roundly-consulting.com/open-source/docs/approvals-for-rust-laravel](https://roundly-consulting.com/open-source/docs/approvals-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=approvals-for-rust-laravel)**

Release notes are in [CHANGELOG.md](CHANGELOG.md). To contribute, see the
[contributing guide](https://github.com/roundly-consulting/.github/blob/main/CONTRIBUTING.md).
<!-- roundly-docs:end -->

<!-- roundly-support:start -->
## Support our work

This crate is free and open source, built and maintained by
[Roundly Consulting](https://roundly-consulting.com/open-source?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=approvals-for-rust-laravel).
If it saves you time, please consider supporting our open-source work — a one-time donation, a
monthly pledge on Patreon or a crypto donation helps fund maintenance, new features and new
packages.

<a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/Donate-Support%20Roundly%20open%20source-F24E29?style=for-the-badge&logo=stripe&logoColor=white" alt="Donate to Roundly open source"></a>
<a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/Patreon-Become%20a%20patron-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Become a patron on Patreon"></a>
<a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=approvals-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/Crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=for-the-badge&logo=bitcoin&logoColor=white" alt="Donate crypto: BTC, ETH, BNB or SOL"></a>
<!-- roundly-support:end -->

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
