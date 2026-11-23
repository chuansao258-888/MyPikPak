/** Collision-safe idempotency request id for write commands (fresh per user action). */
export function newRequestId(): string {
  return crypto.randomUUID();
}
