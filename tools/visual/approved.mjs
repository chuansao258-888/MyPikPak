// CDV (docs/plans/ci-delivery.md): choose the commit the picture comparison runs against.
// tools/visual/approved.json moves the base forward to a commit whose pictures were looked at.

const FIELDS = Object.freeze(["commit", "date", "reason"]);

function fail(message) {
  throw new Error(`visual approval: ${message}`);
}

export function parseApproval(text) {
  let approval;
  try {
    approval = JSON.parse(text);
  } catch (error) {
    fail(`not valid JSON (${error.message})`);
  }
  if (!approval || typeof approval !== "object" || Array.isArray(approval)) fail("not a JSON object");
  const unknown = Object.keys(approval).find((key) => !FIELDS.includes(key));
  if (unknown !== undefined) fail(`unknown field "${unknown}"`);
  const { commit, date, reason } = approval;
  if (typeof commit !== "string" || !/^[0-9a-f]{40}$/i.test(commit)) fail(`"commit" must be 40 hex characters`);
  const day = typeof date === "string" && /^\d{4}-\d{2}-\d{2}$/.test(date) ? new Date(`${date}T00:00:00Z`) : null;
  // The round trip rejects days that Date would roll over, such as 02-30.
  if (!day || Number.isNaN(day.getTime()) || !day.toISOString().startsWith(date)) {
    fail(`"date" must be a calendar date YYYY-MM-DD`);
  }
  if (typeof reason !== "string" || reason.trim().length < 20) fail(`"reason" must have at least 20 characters`);
  return { commit: commit.toLowerCase(), date, reason };
}

function isAncestor(ancestor, descendant, runGit) {
  const args = ["merge-base", "--is-ancestor", ancestor, descendant];
  const result = runGit(args);
  if (!result.error && (result.status === 0 || result.status === 1)) return result.status === 0;
  const detail = result.error?.message ?? (String(result.stderr ?? "").trim() || `exit ${result.status}`);
  return fail(`git ${args.join(" ")} failed: ${detail}`);
}

export function resolveVisualBase({ baseSha, approvalText, runGit }) {
  if (approvalText === null) return { sha: baseSha, source: "base", note: "no approval file" };
  const { commit, date, reason } = parseApproval(approvalText);
  if (!isAncestor(commit, "HEAD", runGit)) fail(`"commit" ${commit} is not in the history of HEAD`);
  if (!isAncestor(baseSha, commit, runGit)) {
    return { sha: baseSha, source: "base", note: `approval of ${date} (${commit}) is older than the base, ignored` };
  }
  return { sha: commit, source: "approved", note: `approved ${date}: ${reason}` };
}
