# Changelog

All notable changes to `approvals-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`) and the 0.2 roundly crates.
- **Breaking:** with `ulid-keys`, `HostKey` is `laravel::str::Ulid` (the toolkit's `LowerUlid` is gone).
  It still binds, stores and prints lower case, as PHP's `HasUlids` writes it; mixed-case keys stay
  refused (`UnsupportedKey`).

## 0.1.0 - 2026-12-16

### Changed

- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`); migrations take 0.3's `Transaction`.
- With `ulid-keys`, `HostKey` is the toolkit's `LowerUlid`: every host morph id (actor, approvable,
  subject, decided by, delegator, delegate, scope, person) is bound and stored lower case, as PHP's
  `HasUlids` writes it, so rows the PHP twin wrote match on PostgreSQL and SQLite. Host models
  keyed by ULID declare `id: HostKey`; an upper-case spelling is still read as the same key.
- `GivesApprovals` builds on the toolkit's shared `SoftDeletable` (re-exported at the crate root)
  instead of its own `DELETED_AT` constant: move `const DELETED_AT` from `impl GivesApprovals` to
  `impl SoftDeletable for <Model>` (an empty `impl` for a model without soft deletes). A trashed
  approver is still hidden from the existence and weight checks; the fingerprint read still sees
  trashed subjects, as PHP's `fresh()` does.
- `approvals()` and `ApprovalsManager` return an error instead of panicking outside a running
  application.
- Host keys are read only in their canonical spelling: the string `"5"` is the integer `5`, and
  `"05"`, `"+5"` or `"5 "` are refused (`UnsupportedKey`) instead of being read as `5`.
- `ModelRef`, `RefKey`, `async_trait` and the enums' `Helpers` are re-exported at the crate root;
  the README installs with a plain `cargo add` line.
- CI runs the doctests.

### Added

- The port of `approvals-for-laravel` 2.4: standalone approve, reject, ask, cancel and toggle;
  flat rounds under the unanimous, quorum, any and weighted rules; staged rounds; workflow
  presets; delegations, optionally limited to a scope; per-round and resolver exclusions; subject
  fingerprints; threshold re-checks; closing; expiry; single-use confirmations;
  `ApprovalRoundOpened`; the `approvals:expire` and `approvals:expire-confirmations` commands; and
  a recording `ApprovalsFake`. Same tables, rules and messages as the PHP twin.
- `models::PayloadHash`, the confirmation's payload hash with a redacted `Debug`.
- UUID and ULID host keys (`APPROVALS_KEY_TYPE=uuid|ulid`, as in PHP) with the `uuid-keys` /
  `ulid-keys` feature; `HostKey` and `host_key_type()` name the build's type. `APPROVALS_KEY_TYPE`
  takes PHP's spellings (case-insensitive, blank = `bigint`). CI runs the string-key builds on
  SQLite and PostgreSQL.

### Fixed

- A string key can no longer slip past the exclusion guard or name one approver twice: identity
  checks compare keys in their integer form, and non-canonical spellings are refused.
- A decision whose host listener fails after the commit resolves its round and fires its events
  (the listener error is reported); repeating a recorded decision resolves a round left pending.
- An expiry or lifetime too long for a timestamp saturates instead of expiring at once.
- Huge `requiring(..)` counts and approver weights no longer overflow.
- `Debug` on a confirmation, its events and `RequestConfirmation` no longer prints the payload hash.
- The confirmation sweep reads overdue rows in pages of 200.
- A decision never lands in a stage that settled while it was being written: the write re-checks
  its stage under the round lock and the decision is worked out again for the stage open now;
  `resolve()` tallies and closes under the same lock, so a decision written or withdrawn meanwhile
  is never missed.
- The expiry sweep lapses a decision only while it is still as read (one conditional update): a
  decision its actor re-decided meanwhile is no longer lapsed, announced and counted a second
  time.
- A toggle re-reads the approval it withdraws under a row lock: one superseded meanwhile (the
  actor rejected) is no longer cancelled, trashed and announced again; the toggle approves instead.
- `ApprovalsFake` assertions match a model by kind and key as the real API does, so a ULID written
  lower case matches the upper-case `ModelRef::of`.
