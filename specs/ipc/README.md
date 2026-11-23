# Desktop IPC

Commands return their documented output or a structured error with `code`, `messageKey`, `retry` and optional `operationId`. Retry policies are `none`, `manual` and `reconcile`. Window authorization uses the desktop command manifest, window capabilities and Rust caller checks. TypeScript command signatures are generated from the same Rust registry that dispatches invokes.

- [Capabilities](commands/capability.md)
- [Session](commands/session.md)
- [Drive](commands/drive.md)
- [Transfers](commands/transfers.md)
- [Trash](commands/trash.md)
- [Share](commands/share.md)
- M5a adds the workspace-only upload picker, admission, and reconciliation commands
  documented in [Transfers](commands/transfers.md#m5a-local-uploads).
