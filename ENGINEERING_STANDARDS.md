# MyPikPak Engineering Standards

This is the shared standard for the Rust desktop rewrite. The target stack is a Rust core, a Tauri host and a TypeScript web interface. The repository is currently in design. Build and test commands become authoritative when the workspace manifests and CI implement them.

Apply the latest explicit user decision, accepted plan and architecture decisions, this standard, and local conventions in that order. Cite applicable rule IDs in plans, implementation evidence, reviews, and bounded review fixes. Record the scope, reason, risk and verification of any exception.

## Clean code and logic

- **CLEAN-01** Keep the main flow readable with named guard clauses and explicit failure branches. Review nesting and indirect dispatch where they obscure behavior.
- **CLEAN-02** Keep each unit cohesive and related rules near their state. Split on responsibility or an actual boundary.
- **CLEAN-03** Use domain names consistently in commands, types, tables, tests and logs. Name predicates and units clearly.
- **CLEAN-04** Comments explain invariants, protocol exceptions and design reasons. Update them with behavior changes.
- **CLEAN-05** Make validation, normalization, unit conversion and redaction explicit. Preserve nullability and field meaning across boundaries.
- **CLEAN-06** Use size and complexity as review signals. Keep complicated behavior only when a concrete need and tests justify it.
- **LOGIC-01** Assign each important mutable state and business rule an authoritative owner. Remove superseded authorities.
- **LOGIC-02** Distinguish legal empty, rejection, invalid input, dependency failure, timeout, cancellation, conflict and deliberate fallback.
- **LOGIC-03** Specify ordering and commit boundaries. Account or attempt changes must fence stale mutations. Define recovery where external and local commits can diverge.

## Simplicity, architecture and consistency

- **SIMP-01** Make the smallest complete change inside the reviewed scope. Remove obsolete code introduced or replaced by that change.
- **SIMP-02** Add a parameter, retry, cache, fallback or abstraction only for a current requirement, real trigger and focused test. State why a direct approach is insufficient.
- **SIMP-03** Keep dependencies explicit. Avoid global mutable service locators, generic dispatch and generic containers that mix business ownership.
- **ARC-01** Organize code by capability and change reason.
- **ARC-02** The core stays independent of the Tauri runtime. The desktop shell composes core modules and platform integrations. Capability modules interact using explicit types and use cases. Provider wire shapes, SQL representation and FFI stay at their boundaries.
- **ARC-03** Use narrow visibility and explicit DTOs. Keep credentials, signed URLs, absolute paths and native handles in their owning boundary. Document exceptions for an approved user action.
- **CONS-01** Use the established local style. Rust modules and commands use `snake_case`, Rust types use `PascalCase`, and IPC DTOs use `camelCase` on the wire.
- **CONS-02** Update command registration, window permissions, DTOs, examples, fixtures and docs together. Keep state and error meanings aligned between backend and UI.
- **UX-01** User actions answer at once. A user action (download, upload, pause, resume, cancel, remove, retry, and any similar command) updates the interface in the same frame it is accepted: the row, button state or confirmation appears before any network call, disk scan or bulk store write finishes. The slow work continues in the background and reconciles the interface through events. A failure reconciles the interface to the authoritative state (re-read from the backend, never a stale local copy) and shows the error in the page; it never leaves the interface waiting on a spinner for work the user does not have to watch. Requests stay idempotent (request id), so a retried or duplicated action cannot double-apply. Tests prove both halves: the optimistic state is visible before the backend answers, and a backend failure reconciles it to the re-read state.

## Errors, testing and security

- **ERR-01** Validate input and scope at ingress before side effects. Return a stable, meaningful error code and redacted context.
- **ERR-02** Preserve timeout, cancellation and dependency failures in outcomes. Never equate success of one step with completion of a subsequent side effect.
- **ERR-03** Bound retries and polling. Separate transient failure, permission restriction and unknown outcome. Require reconciliation before replaying uncertain writes.
- **TEST-01** Verify observable behavior, ordering, payloads and state transitions. Keep default tests deterministic using local fixtures, fake clocks and explicit transport seams.
- **TEST-02** Test relevant negative, boundary and concurrent cases. Regressions need assertions that fail on the original behavior.
- **TEST-03** Verify from targeted to full suite, then check runtime and build when applicable. Report which checks actually ran. A real provider run requires a separate evidence record.
- **SEC-01** Grant least privilege and check resource ownership. Keep live credentials, device IDs, presigned links, private paths, and raw account/provider data out of fixtures, logs and Git.
- **OBS-01** Record stable outcome codes, durations, counts and safe operation IDs where needed to diagnose failures. Keep diagnostic output bounded and redacted.

## Documentation and verification evidence

- **DOC-01** Update applicable schema, architecture and workflow docs alongside behavior. Keep English and Chinese public README files paired. Keep tracked replay inputs in `specs/` or the test locations used by CI.
- **DOC-02** One home per rule: behaviour rules live in the module contract (`docs/architecture/modules/**`) or interface spec (`specs/`); plans and reviews link to rule IDs instead of restating them. Rule IDs are never renumbered or reused; changes record date, reason and source; review-round rulings are folded into the owning contract before implementation.
- **DOC-03** Typed documents in a predictable layout with an index per folder (`docs/README.md`): plans (temporary), architecture/contracts (current truth), specs (interfaces), archive. Run logs, prompts, screenshots and transcripts stay in `.local/`, not `docs/`.
- **DOC-04** Every plan and contract starts with a dated status line (PLANNED, IN REVIEW, IMPLEMENTED (commit), VERIFIED-LIVE (evidence), DONE, CANCELLED, ARCHIVED). Every ruling records date, decider, the user's words when the user decided, and evidence by `path:line` or measurement.
- **DOC-05** Lead with the current state; rules as tables (ID, MUST, test); about 600 lines per document at most; cite code by `path:line`; no logs or secrets; every relative link resolves.
- **DOC-06** Archive, never silently delete: move outdated or finished documents to `docs/archive/` with an index row (date, reason, successor) and repoint inbound links; review the tree at each release.
- **CHANGE-01** Remove superseded configuration and dead paths. Preserve unrelated user files and changes.
- **CHANGE-02** Inspect branch and status before editing. Stage only reviewed files for accepted checkpoints. Keep reviews and fixes on the feature branch.
- **EVID-01** Review decisions cite concrete code, tests or runtime results. Label design, captured behavior, synthetic fixtures and live verification clearly.

## Stack-specific profile

- Rust uses typed enums for meaningful state and failure categories, narrow module visibility and small named boundary conversions. FFI stays in platform adapters with documented lifetimes and callback ownership. Keep blocking filesystem and native work off UI paths.
- TypeScript uses typed IPC wrappers and runtime validation where untrusted input enters. UI derives display state from snapshots and events, with explicit cancel and resync behavior.
- SQLite schema changes use ordered migrations. Treat local commits, filesystem operations and remote mutations as separate effects. Document crash windows and observed recovery.
- Markdown, JSON and YAML use stable operation IDs and schema versions. Keep examples synthetic and refer to exact allowed paths and command names.

Before handoff, confirm rule ownership, permission scope, commit boundaries, redaction, behavior tests, and cleanup. Record evidence for the changed surfaces and check the planned commands against the actual workspace.
