# Desktop IPC

Commands return their documented output or a structured error with `code`, `messageKey`, `retry` and optional `operationId`. Retry policies are `none`, `manual` and `reconcile`. Window authorization uses the desktop command manifest, window capabilities and Rust caller checks. TypeScript command signatures are generated from the same Rust registry that dispatches invokes.

The workspace UI listens for the window-scoped `close_requested` event and therefore requires `core:event:allow-listen` and `core:event:allow-unlisten` in the workspace capability.

- [Capabilities](commands/capability.md)
- [Session](commands/session.md)
- [Drive](commands/drive.md)
- [Search](commands/search.md)
- [Transfers](commands/transfers.md)
- [Trash](commands/trash.md)
- [Share](commands/share.md)
- [Cloud download](commands/cloud.md)
- [Archive preview and extraction](commands/archive.md)
- [Settings and desktop](commands/settings.md)
- [Account](commands/account.md)
- [Window](commands/window.md)
- M5a adds the workspace-only upload picker, admission, and reconciliation commands
  documented in [Transfers](commands/transfers.md#m5a-local-uploads).
- M5b adds the cloud download and archive commands documented in
  [Cloud download](commands/cloud.md) and [Archive](commands/archive.md).
