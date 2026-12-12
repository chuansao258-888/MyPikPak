# MyPikPak Engineering Standards

Shared, tracked standard for the Rust rewrite (Rust core, Tauri host, TypeScript UI). It applies to every plan, implementation, review and review fix.

## Scope and precedence

- Product: unofficial Windows client for PikPak (local-first drive index, transfers, collections, viewer, player); see `README.md`. Languages: Rust 2024 (`crates/*`, `tools/api-probe`), TypeScript/React (`ui/`), SQL migrations (`crates/storage-sqlite/migrations/`), PowerShell (`scripts/`, `tools/`), Markdown/JSON/TSV (`docs/`, `specs/`, `DESIGN.md`, `CHANGELOG*.md`).
- Validation commands live in `AGENTS.md` → Commands. There is no CI, so nothing runs them automatically. `AGENTS.md` and `docs/` are local and Git-ignored; read them from the main working copy.
- Precedence: latest explicit user decision → accepted plan and architecture decisions → this standard → local conventions. Plans cite the applicable rule IDs in an Architecture Contract, implementations give conformance evidence, reviews cite violated IDs, and any exception records scope, reason, risk and verification.
- All families apply to every change; `DOC-02`–`DOC-08` govern this repository's documentation system.

## Code and logic

| ID | Rule |
|---|---|
| CLEAN-01 | Readable main flow: named guard clauses, explicit failure branches; question nesting or indirection that hides behaviour. |
| CLEAN-02 | Cohesive units; rules live next to their state; split on responsibility or a real boundary. |
| CLEAN-03 | One domain name per concept across commands, types, tables, tests and logs; name predicates and units clearly. |
| CLEAN-04 | Comments explain invariants, protocol exceptions and design reasons, and change with the behaviour. |
| CLEAN-05 | Validation, normalization, unit conversion and redaction are explicit; nullability and field meaning survive boundaries. |
| CLEAN-06 | Size and complexity are review signals; keep complexity only with a concrete need and tests. |
| LOGIC-01 | Each important mutable state and business rule has one authoritative owner; remove superseded ones. |
| LOGIC-02 | Distinguish legal empty, rejection, invalid input, dependency failure, timeout, cancellation, conflict and deliberate fallback. |
| LOGIC-03 | Specify ordering and commit boundaries; account or attempt changes fence stale mutations; define recovery when external and local commits diverge. |

## Simplicity, architecture, consistency, UX

| ID | Rule |
|---|---|
| SIMP-01 | Smallest complete change in the reviewed scope; remove code it obsoletes. |
| SIMP-02 | Add a parameter, retry, cache, fallback or abstraction only for a current requirement with a real trigger and a test; say why the direct way is not enough. |
| SIMP-03 | Explicit dependencies; no global mutable service locators or generic containers mixing business ownership. |
| ARC-01 | Organize code by capability and change reason. |
| ARC-02 | Core is independent of Tauri; the desktop shell composes core and platform integrations; provider wire shapes, SQL and FFI stay at their boundaries. |
| ARC-03 | Narrow visibility and explicit DTOs; credentials, signed URLs, absolute paths and native handles stay in their owning boundary. |
| CONS-01 | Local style: Rust `snake_case` modules/commands and `PascalCase` types; IPC DTOs `camelCase` on the wire. |
| CONS-02 | Change command registration, window permissions, DTOs, examples, fixtures and docs together; keep state and error meanings aligned between backend and UI. |
| UX-01 | A user action updates the UI in the frame it is accepted (row, button state or confirmation) before any network, disk scan or bulk write finishes; the slow work reconciles through events. A failure reconciles to the re-read authoritative state and shows the error in the page. Requests are idempotent (request id). Tests prove the optimistic state before the backend answers and the reconciliation after a failure. |
| UX-02 | `DESIGN.md` is the UI/UX standard for every visible change: cite its rules (including the cross-page CONS-R rules) in plans and reviews, verify affected states and recovery paths with screenshot acceptance, and record shared design decisions there. |

## Errors, tests, security, observability

| ID | Rule |
|---|---|
| ERR-01 | Validate input and scope at ingress before side effects; return a stable error code with redacted context. |
| ERR-02 | Keep timeout, cancellation and dependency failures in outcomes; one step's success never implies a later side effect. |
| ERR-03 | Bound retries and polling; separate transient failure, permission restriction and unknown outcome; reconcile before replaying uncertain writes. |
| TEST-01 | Test observable behaviour, ordering, payloads and state transitions; default tests are deterministic (local fixtures, fake clocks, transport seams). |
| TEST-02 | Cover negative, boundary and concurrent cases; a regression test fails on the original behaviour. |
| TEST-03 | Verify targeted → full → runtime/build as applicable; report which checks actually ran; a real provider run needs its own evidence record. |
| SEC-01 | Least privilege and ownership checks; no live credentials, device ids, presigned links, private paths or raw account/provider data in fixtures, logs or Git. |
| OBS-01 | Record stable outcome codes, durations, counts and safe operation ids where diagnosis needs them; keep output bounded and redacted. |

## Documentation, change and evidence

| ID | Rule |
|---|---|
| DOC-01 | Update schema, architecture and workflow docs with behaviour; keep English/Chinese README pairs; tracked replay inputs live in `specs/` or test folders. |
| DOC-02 | One home per rule: behaviour rules in the module contract (`docs/architecture/modules/**`) or interface spec (`specs/`); others link by ID. IDs are never renumbered or reused; changes record date, reason and source; review rulings are folded into the owning contract before implementation. |
| DOC-03 | Typed layout with an index per folder (`docs/README.md`): plans (temporary), architecture/contracts (current truth), specs, archive. Logs, prompts, screenshots and transcripts stay in `.local/`. |
| DOC-04 | Plans and contracts start with a dated status line (PLANNED, IN REVIEW, IMPLEMENTED (commit), VERIFIED-LIVE (evidence), DONE, CANCELLED, ARCHIVED). Rulings record date, decider, the user's words when the user decided, and `path:line` or measured evidence. |
| DOC-05 | Current state first; rules as tables (ID, MUST, test); about 600 lines per document at most; cite code by `path:line`; no logs or secrets; relative links resolve. |
| DOC-06 | Archive, never silently delete: move outdated documents to `docs/archive/` with an index row (date, reason, successor) and repoint links; review the tree each release. |
| DOC-07 | A product-facing repository keeps `docs/prd.md` (G-, M-, FR-, NFR-, SR-, UR-), `docs/tech-spec.md` (ADR-, API-, TH-) and `docs/test-report.md` (TC-, BUG-); every P0 requirement and metric traces to design, test and measured result; unrun tests read `NOT RUN`, unmeasured values `TBD`. Status 2026-12-12: none exists; creating them is a product decision. |
| DOC-08 | Load the fewest documents sufficient for the task: `AGENTS.md`, this standard, `docs/README.md`, then only the contracts, specs and plans the task touches; `docs/archive/` only for historical evidence. Every document states owner and scope. |
| CHANGE-01 | Remove superseded configuration and dead paths; preserve unrelated user files and changes. |
| CHANGE-02 | Inspect branch and status before editing; stage only reviewed files for accepted checkpoints; keep reviews and fixes on the feature branch. |
| EVID-01 | Review decisions cite concrete code, tests or runtime results; label design, captured behaviour, synthetic fixtures and live verification. |

## Stack profile

- **Rust:** typed enums for state and failure categories, narrow module visibility, small named boundary conversions; FFI only in platform adapters with documented lifetimes and callback ownership; blocking filesystem and native work off UI paths. fmt and clippy run with defaults (no pinned toolchain or config).
- **TypeScript/React** (`strict`, `noUncheckedIndexedAccess`): IPC wrappers generated from Rust DTOs; runtime validation where untrusted input enters; display state derived from snapshots and events with explicit cancel and resync. No lint config, so `tsc --noEmit` plus unit and guard tests are the static checks.
- **SQL:** append-only, ordered, checksummed migrations (LF via `.gitattributes`); local commits, filesystem operations and remote mutations are separate effects with documented crash windows and recovery.
- **PowerShell:** `$ErrorActionPreference = 'Stop'`, `Set-StrictMode`, `-LiteralPath`, propagate child exit codes.
- **Python** (`ui/tests/compose_fe01.py`): local evidence helper only, never a build or release step.
- **Markdown/JSON/TSV:** stable operation IDs and schema versions; synthetic examples; exact paths and command names.

## Decision gates

Before editing, answer: where the behaviour belongs and who owns its state (LOGIC-01, ARC-01); whether an authoritative rule or real abstraction already exists (DOC-02, SIMP-02); which branches, states, transactions, fallbacks and public surfaces the change adds (SIMP-01, ARC-03, CONS-02); what can be removed or done more directly (CHANGE-01); which rule IDs and tests prove it (TEST-01, EVID-01). Before handoff, confirm rule ownership, permission scope, commit boundaries, redaction, behaviour tests and cleanup.
