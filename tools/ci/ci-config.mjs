import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const RUST_PIN_PATTERN = /^\d+\.\d+\.\d+$/;
export const TAURI_CLI_PIN_PATTERN = /^\d+\.\d+\.\d+$/;
export const EXPECTED_RUST_VERSION = '1.100.0';
export const EXPECTED_TAURI_CLI_VERSION = '2.12.6';
const RUST_CACHE_SAVE_IF =
  /^ *save-if:\s*\$\{\{\s*github\.event_name\s*==\s*'push'\s*&&\s*github\.ref\s*==\s*'refs\/heads\/master'\s*\}\}\s*$/m;

function normalizeLines(text) {
  return String(text ?? '').replace(/\r\n?/g, '\n').split('\n');
}

function stripComments(text) {
  return normalizeLines(text)
    .map((line) => (line.trimStart().startsWith('#') ? '' : line))
    .join('\n');
}

function indentOf(line) {
  return /^ */.exec(line)[0].length;
}

function isIgnorable(line) {
  const trimmed = line.trim();
  return trimmed === '' || trimmed.startsWith('#');
}

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function findKeyLine(lines, key, start = 0, end = lines.length, exactIndent = null) {
  const re = new RegExp('^( *)' + escapeRegExp(key) + '\\s*:(.*)$');
  for (let i = start; i < end; i += 1) {
    if (isIgnorable(lines[i])) continue;
    const match = re.exec(lines[i]);
    if (match && (exactIndent === null || match[1].length === exactIndent)) return i;
  }
  return -1;
}

function childBlock(lines, lineIndex) {
  const baseIndent = indentOf(lines[lineIndex]);
  let end = lineIndex + 1;
  while (end < lines.length) {
    if (isIgnorable(lines[end])) {
      end += 1;
      continue;
    }
    if (indentOf(lines[end]) <= baseIndent) break;
    end += 1;
  }
  return {
    start: lineIndex + 1,
    end,
    text: lines.slice(lineIndex + 1, end).join('\n'),
  };
}

function rootKey(lines, key) {
  const index = findKeyLine(lines, key, 0, lines.length, 0);
  if (index < 0) return null;
  const block = childBlock(lines, index);
  return { index, line: lines[index], ...block };
}

function childIndent(lines, start, end) {
  let smallest = null;
  for (let i = start; i < end; i += 1) {
    if (isIgnorable(lines[i])) continue;
    const current = indentOf(lines[i]);
    if (smallest === null || current < smallest) smallest = current;
  }
  return smallest;
}

function jobBlocks(lines) {
  const jobs = rootKey(lines, 'jobs');
  if (!jobs) return { jobs: null, map: new Map() };
  const jobIndent = childIndent(lines, jobs.start, jobs.end);
  const map = new Map();
  if (jobIndent === null) return { jobs, map };
  for (let i = jobs.start; i < jobs.end; i += 1) {
    if (isIgnorable(lines[i]) || indentOf(lines[i]) !== jobIndent) continue;
    const match = /^ *([A-Za-z0-9_-]+)\s*:\s*(.*)$/.exec(lines[i]);
    if (!match) continue;
    const block = childBlock(lines, i);
    map.set(match[1], {
      index: i,
      line: lines[i],
      inline: match[2],
      start: block.start,
      end: block.end,
      text: block.text,
    });
  }
  return { jobs, map };
}

function stepBlocks(lines, start, end) {
  const steps = [];
  for (let i = start; i < end; ) {
    const match = /^( *)-\s+(.*)$/.exec(lines[i]);
    if (!match) {
      i += 1;
      continue;
    }
    const indent = match[1].length;
    let j = i + 1;
    while (j < end) {
      if (isIgnorable(lines[j])) {
        j += 1;
        continue;
      }
      const lineIndent = indentOf(lines[j]);
      if (lineIndent < indent) break;
      if (lineIndent === indent && /^\s*-\s/.test(lines[j])) break;
      j += 1;
    }
    steps.push({ index: i, text: lines.slice(i, j).join('\n') });
    i = j;
  }
  return steps;
}

function runBlocks(lines, start, end) {
  const blocks = [];
  for (let i = start; i < end; i += 1) {
    const match = /^( *)run:\s*[|>]\s*$/.exec(lines[i]);
    if (!match) continue;
    const indent = match[1].length;
    let j = i + 1;
    while (j < end) {
      if (isIgnorable(lines[j])) {
        j += 1;
        continue;
      }
      if (indentOf(lines[j]) <= indent) break;
      j += 1;
    }
    blocks.push({ index: i, text: lines.slice(i + 1, j).join('\n') });
    i = j;
  }
  return blocks;
}

function pipelineList(text, key) {
  const lines = normalizeLines(text);
  const re = new RegExp('^ *' + escapeRegExp(key) + ':\\s*[|>]\\s*$');
  const index = lines.findIndex((line) => re.test(line));
  if (index < 0) return null;
  const indent = indentOf(lines[index]);
  const items = [];
  for (let i = index + 1; i < lines.length; i += 1) {
    if (isIgnorable(lines[i])) continue;
    if (indentOf(lines[i]) <= indent) break;
    items.push(lines[i].trim());
  }
  return items;
}

function artifactPaths(text) {
  const list = pipelineList(text, 'path');
  if (list) return list;
  const scalar = /^ *path:\s*(\S.*?)\s*$/m.exec(text);
  return scalar ? [scalar[1]] : null;
}

function usesStep(text, action) {
  return new RegExp('^ *uses:\\s*' + escapeRegExp(action) + '(?:@\\S*)?\\s*$', 'm').test(text);
}

function checkBaseInput(lines, triggerName, on, errors) {
  const triggerIndex = findKeyLine(lines, triggerName, on.start, on.end);
  if (triggerIndex < 0) {
    errors.push(`workflow must trigger on ${triggerName}`);
    return;
  }
  const triggerBlock = childBlock(lines, triggerIndex);
  const inputsIndex = findKeyLine(lines, 'inputs', triggerBlock.start, triggerBlock.end);
  if (inputsIndex < 0) {
    errors.push(`workflow ${triggerName} must declare inputs`);
    return;
  }
  const inputsBlock = childBlock(lines, inputsIndex);
  const baseIndex = findKeyLine(lines, 'base', inputsBlock.start, inputsBlock.end);
  if (baseIndex < 0) {
    errors.push(`workflow ${triggerName} must declare a base input`);
    return;
  }
  const baseBlock = childBlock(lines, baseIndex);
  if (!/^ *required:\s*true\s*$/m.test(baseBlock.text)) {
    errors.push(`workflow ${triggerName} base input must be required: true`);
  }
  if (!/^ *type:\s*string\s*$/m.test(baseBlock.text)) {
    errors.push(`workflow ${triggerName} base input must be type: string`);
  }
}

function checkWorkflowTop(content, lines, errors) {
  if (!/^name:\s*\S/m.test(content)) errors.push('workflow must declare a top-level name');
  if (/\$\{\{\s*secrets\./.test(content)) errors.push('workflow must not reference secrets');
  if (/\bpull_request_target\b/.test(content)) errors.push('workflow must not use pull_request_target');
  if (/\t/.test(content)) errors.push('workflow must use spaces, not tabs');
  if (/\bbase-sha\b/.test(content)) {
    errors.push('workflow must name the base input base, not base-sha');
  }

  const on = rootKey(lines, 'on');
  if (!on || on.text.trim() === '') {
    errors.push('workflow must declare triggers under on:');
  } else {
    if (findKeyLine(lines, 'pull_request', on.start, on.end) < 0) {
      errors.push('workflow must trigger on pull_request');
    }
    const pushIndex = findKeyLine(lines, 'push', on.start, on.end);
    if (pushIndex < 0) {
      errors.push('workflow must trigger on push');
    } else {
      const pushBlock = childBlock(lines, pushIndex);
      if (!pushBlock.text.includes('master')) errors.push('push trigger must include master');
      if (!pushBlock.text.includes('int/**')) errors.push('push trigger must include int/**');
    }
    checkBaseInput(lines, 'workflow_call', on, errors);
    checkBaseInput(lines, 'workflow_dispatch', on, errors);
  }

  const env = rootKey(lines, 'env');
  if (!env || !/^ *CARGO_INCREMENTAL:\s*'0'\s*$/m.test(env.text)) {
    errors.push("workflow top-level env must set CARGO_INCREMENTAL: '0'");
  }

  const permissions = rootKey(lines, 'permissions');
  if (!permissions) {
    errors.push('workflow must declare read-only permissions');
  } else {
    const permLines = normalizeLines(permissions.text)
      .map((line) => line.trim())
      .filter(Boolean);
    if (!permLines.includes('contents: read')) {
      errors.push('workflow permissions must be contents: read');
    }
    if (permLines.some((line) => /:\s*write\b/.test(line))) {
      errors.push('workflow permissions must not include write');
    }
  }
}

function checkJobShapes(lines, map, errors) {
  const expectedJobs = [
    'plan',
    'fast',
    'ui-unit',
    'ui-visual',
    'e2e',
    'ui',
    'rust-lint',
    'rust-tests',
    'rust',
    'app',
    'ci-required',
  ];
  for (const jobName of expectedJobs) {
    if (!map.has(jobName)) errors.push(`workflow must define job ${jobName}`);
  }
  const ubuntuJobs = new Set(['plan', 'ui', 'rust', 'ci-required']);
  const noCheckoutJobs = new Set(['ui', 'rust', 'ci-required']);
  for (const [jobName, job] of map.entries()) {
    const runner = ubuntuJobs.has(jobName) ? 'ubuntu-latest' : 'windows-2025';
    if (!new RegExp('^ *runs-on:\\s*' + escapeRegExp(runner) + '\\s*$', 'm').test(job.text)) {
      errors.push(`job ${jobName} must run on ${runner}`);
    }
    const timeoutMatch = /^ *timeout-minutes:\s*(\d+)\s*$/m.exec(job.text);
    if (!timeoutMatch) {
      errors.push(`job ${jobName} must declare timeout-minutes`);
    } else {
      const minutes = Number(timeoutMatch[1]);
      if (!Number.isInteger(minutes) || minutes < 1 || minutes > 120) {
        errors.push(`job ${jobName} timeout-minutes must be between 1 and 120`);
      }
    }
    if (jobName === 'plan') {
      const permIndex = findKeyLine(lines, 'permissions', job.start, job.end);
      if (permIndex < 0) {
        errors.push('plan job must declare permissions contents: read and actions: read');
      } else {
        const permBlock = childBlock(lines, permIndex);
        const permLines = normalizeLines(permBlock.text)
          .map((line) => line.trim())
          .filter(Boolean)
          .sort();
        if (permLines.length !== 2 || permLines[0] !== 'actions: read' || permLines[1] !== 'contents: read') {
          errors.push('plan job permissions must be exactly contents: read and actions: read');
        }
      }
    } else if (findKeyLine(lines, 'permissions', job.start, job.end) >= 0) {
      errors.push(`only plan job may declare a permissions block (found on ${jobName})`);
    }
    if (!noCheckoutJobs.has(jobName)) {
      if (!usesStep(job.text, 'actions/checkout')) {
        errors.push(`job ${jobName} must checkout the repository`);
      }
      if (!/^ *fetch-depth:\s*0\s*$/m.test(job.text)) {
        errors.push(`job ${jobName} must use full fetch (fetch-depth: 0)`);
      }
      if (!/^ *persist-credentials:\s*false\s*$/m.test(job.text)) {
        errors.push(`job ${jobName} must not persist checkout credentials`);
      }
    }
  }
  for (const fullJob of ['ui-unit', 'ui-visual', 'e2e', 'rust-lint', 'rust-tests', 'app']) {
    const job = map.get(fullJob);
    if (!job) continue;
    if (!/^ *timeout-minutes:\s*120\s*$/m.test(job.text)) {
      errors.push(`full job ${fullJob} must declare timeout-minutes: 120`);
    }
    const needsMatch = /^ *needs:\s*(.+)$/m.exec(job.text);
    if (!needsMatch || !/\bplan\b/.test(needsMatch[1])) {
      errors.push(`full job ${fullJob} must wait for plan via needs: plan`);
    }
  }
  for (const uiJobName of ['ui-unit', 'ui-visual', 'e2e']) {
    const uiJob = map.get(uiJobName);
    if (!uiJob) continue;
    if (usesStep(uiJob.text, './.github/actions/setup')) {
      errors.push(`${uiJobName} job must be UI-only and must not use ./.github/actions/setup`);
    }
    if (/\brustup\b|\bcargo\b|vendor-libmpv|MPV_ARCHIVE_URL/.test(uiJob.text)) {
      errors.push(`${uiJobName} job must not install Rust, Tauri CLI or libmpv`);
    }
  }
  for (const setupJob of ['rust-lint', 'rust-tests', 'app']) {
    const job = map.get(setupJob);
    if (!job) continue;
    if (!usesStep(job.text, './.github/actions/setup')) {
      errors.push(`full job ${setupJob} must use ./.github/actions/setup`);
    }
  }
  const ciRequired = map.get('ci-required');
  if (ciRequired) {
    if (!/^ *if:\s*always\(\)\s*$/m.test(ciRequired.text)) {
      errors.push('ci-required must run with if: always()');
    }
    const needsMatch = /^ *needs:\s*(.+)$/m.exec(ciRequired.text);
    if (!needsMatch) {
      errors.push('ci-required must depend on the CI jobs');
    } else {
      for (const dep of ['plan', 'fast', 'ui', 'rust', 'app']) {
        if (!new RegExp('\\b' + dep + '\\b').test(needsMatch[1])) {
          errors.push(`ci-required needs ${dep}`);
        }
      }
    }
    for (const flag of ['run_unit', 'run_visual', 'run_e2e', 'run_rust', 'package']) {
      if (!new RegExp("'" + flag + "'").test(ciRequired.text)) {
        errors.push(`ci-required must validate flag ${flag}`);
      }
    }
    if (!/-notin\s+@\('true',\s*'false'\)/.test(ciRequired.text)) {
      errors.push('ci-required must reject any flag that is not true or false');
    }
    if (!/exit 1/.test(ciRequired.text) || !/result/.test(ciRequired.text)) {
      errors.push('ci-required must fail when any needed job did not match the plan');
    }
  }
}

function checkPlanJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *name:\s*Plan\s*$/m.test(text)) {
    errors.push('plan job must be named Plan');
  }
  if (!/tools\/ci\/ci-base\.mjs/.test(text)) {
    errors.push('plan job must resolve base SHA with tools/ci/ci-base.mjs');
  }
  if (!/INPUT_BASE:\s*\$\{\{\s*inputs\.base\s*\}\}/.test(text)) {
    errors.push('plan job must pass INPUT_BASE from inputs.base');
  }
  if (/npm\s+--prefix|\bcache:\s*npm\b/.test(text)) {
    errors.push('plan job must not run npm or cache npm');
  }
  if (!/^ *outputs:\s*$/m.test(text) || !/base_sha:/.test(text)) {
    errors.push('plan job must expose the resolved base SHA as an output');
  }
  for (const output of [
    'tier',
    'package',
    'e2e_shards',
    'e2e_shards_list',
    'run_unit',
    'run_visual',
    'run_e2e',
    'run_rust',
    'e2e_scope',
    'e2e_base',
    'visual_base',
    'rust_parts_list',
  ]) {
    if (!new RegExp('^ *' + output + ':\\s*\\$\\{\\{\\s*steps\\.base\\.outputs\\.' + output + '\\s*\\}\\}\\s*$', 'm').test(text)) {
      errors.push(`plan job must expose ${output} as an output`);
    }
  }
  const planSteps = stepBlocks(lines, job.start, job.end);
  const tokenSteps = planSteps.filter((step) => /GH_TOKEN:\s*\$\{\{\s*github\.token\s*\}\}/.test(step.text));
  if (tokenSteps.length !== 1 || !/tools\/ci\/ci-tier\.mjs plan/.test(tokenSteps[0].text)) {
    errors.push('plan job must pass GH_TOKEN only on the plan step');
  }
  const planUpload = planSteps.find((step) => /name:\s*ci-plan-\$\{\{\s*github\.run_attempt\s*\}\}/.test(step.text));
  if (!planUpload) {
    errors.push('plan job must upload ci-plan-${{ github.run_attempt }} on every event');
  } else {
    if (!/^ *path:\s*ci-plan\.json\s*$/m.test(planUpload.text)) errors.push('plan job ci-plan artifact must upload ci-plan.json');
    if (!/^ *retention-days:\s*30\s*$/m.test(planUpload.text)) errors.push('plan job ci-plan artifact must retain 30 days');
    if (!/^ *if-no-files-found:\s*error\s*$/m.test(planUpload.text)) errors.push('plan job ci-plan artifact must fail when missing');
    if (/^ *if:\s*/m.test(planUpload.text)) errors.push('plan job ci-plan artifact must upload on every event including workflow_call');
  }
  if (!usesStep(text, 'actions/setup-node')) errors.push('plan job must setup Node');
  if (!/^ *node-version:\s*['"]?24['"]?\s*$/m.test(text)) errors.push('plan job must use Node 24');
}

// The temporary folder of the runner lies on the slow system drive; database and Git tests live in it.
function checkTempOnWorkDrive(text, jobName, errors) {
  for (const name of ['TEMP', 'TMP']) {
    if (!text.includes(`"${name}=$env:RUNNER_TEMP" | Out-File -FilePath $env:GITHUB_ENV`)) {
      errors.push(`${jobName} job must put ${name} on the work drive (RUNNER_TEMP)`);
    }
  }
}

function checkFastJob(job, _lines, errors) {
  if (!job) return;
  const text = job.text;
  const needsMatch = /^ *needs:\s*(.+)$/m.exec(text);
  if (!needsMatch || !/\bplan\b/.test(needsMatch[1])) {
    errors.push('fast job must wait for plan via needs: plan');
  }
  checkTempOnWorkDrive(text, 'fast', errors);
  if (/GH_TOKEN:/.test(text)) {
    errors.push('fast job must not receive GH_TOKEN');
  }
  if (!/BASE_SHA:\s*\$\{\{\s*needs\.plan\.outputs\.base_sha\s*\}\}/.test(text)) {
    errors.push('fast job must pass BASE_SHA from needs.plan.outputs.base_sha');
  }
  if (!/node tools\/guards\/run-all\.mjs --check --base\b/.test(text)) {
    errors.push('fast job must run node tools/guards/run-all.mjs --check --base SHA');
  }
  if (!/node --test tools\/guards\/\*\.test\.mjs/.test(text)) {
    errors.push('fast job must run node --test tools/guards/*.test.mjs');
  }
  if (!/node --test tools\/ci\/\*\.test\.mjs/.test(text)) {
    errors.push('fast job must run node --test tools/ci/*.test.mjs');
  }
  if (!usesStep(text, 'actions/setup-node')) errors.push('fast job must setup Node');
  if (!/^ *node-version:\s*['"]?24['"]?\s*$/m.test(text)) errors.push('fast job must use Node 24');
  if (!/npm --prefix ui ci/.test(text)) errors.push('fast job must run npm ci');
}

function checkUiUnitJob(job, _lines, errors) {
  if (!job) return;
  const text = job.text;
  for (const [label, pattern] of [
    ['UI typecheck', /npm --prefix ui run typecheck/],
    ['UI unit tests', /npm --prefix ui run test\b/],
    ['UI preview build', /npm --prefix ui run build:preview/],
    ['UI app build', /npm --prefix ui run build(?:\s|$)/m],
  ]) {
    if (!pattern.test(text)) errors.push(`ui-unit job must run ${label}`);
  }
  if (!/^ *if:\s*needs\.plan\.outputs\.run_unit\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("ui-unit job must run only when needs.plan.outputs.run_unit == 'true'");
  }
  if (!usesStep(text, './.github/actions/ui-browser')) {
    errors.push('ui-unit job must use ./.github/actions/ui-browser');
  }
  if (/actions\/setup-node|npm --prefix ui ci|playwright install|NotoSansSC|AddFontResourceW/.test(text)) {
    errors.push('ui-unit Node, npm ci, font and Chromium setup belong in ./.github/actions/ui-browser');
  }
  if (/playwright test|npx --prefix ui playwright/.test(text)) {
    errors.push('ui-unit job must not run Playwright e2e tests');
  }
  if (/tools\/visual\/compare\.mjs/.test(text)) {
    errors.push('ui-unit job must not run visual compare (moved to ui-visual)');
  }
  if (/BASE_SHA:/.test(text)) {
    errors.push('ui-unit job must not declare BASE_SHA');
  }
  if (/actions\/upload-artifact@/.test(text)) {
    errors.push('ui-unit job must not upload visual shots (moved to ui-visual)');
  }
  if (!/^ *MYPIKPAK_PREVIEW_PORT:\s*'5173'\s*$/m.test(text)) {
    errors.push("ui-unit job must set MYPIKPAK_PREVIEW_PORT: '5173'");
  }
}

function checkUiVisualJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *name:\s*UI visual\s*$/m.test(text)) {
    errors.push('ui-visual job must be named UI visual');
  }
  if (!/^ *if:\s*needs\.plan\.outputs\.run_visual\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("ui-visual job must run only when needs.plan.outputs.run_visual == 'true'");
  }
  if (!usesStep(text, './.github/actions/ui-browser')) {
    errors.push('ui-visual job must use ./.github/actions/ui-browser');
  }
  if (/actions\/setup-node|npm --prefix ui ci|playwright install|NotoSansSC|AddFontResourceW/.test(text)) {
    errors.push('ui-visual Node, npm ci, font and Chromium setup belong in ./.github/actions/ui-browser');
  }
  if (/npm --prefix ui run build:preview/.test(text)) {
    errors.push('ui-visual job must not run UI preview build (compare.mjs builds both sides)');
  }
  if (!/node tools\/visual\/compare\.mjs \$env:VISUAL_BASE/.test(text)) {
    errors.push('ui-visual job must run node tools/visual/compare.mjs $env:VISUAL_BASE');
  }
  if (!/VISUAL_BASE:\s*\$\{\{\s*needs\.plan\.outputs\.visual_base\s*\}\}/.test(text)) {
    errors.push('ui-visual job must pass VISUAL_BASE from plan');
  }
  if (!/^ *MYPIKPAK_PREVIEW_PORT:\s*'5173'\s*$/m.test(text)) {
    errors.push("ui-visual job must set MYPIKPAK_PREVIEW_PORT: '5173'");
  }
  const steps = stepBlocks(lines, job.start, job.end);
  const upload = steps.find((step) => /uses:\s*actions\/upload-artifact@/.test(step.text));
  if (!upload) {
    errors.push('ui-visual job must upload visual shots');
    return;
  }
  if (!/^ *name:\s*ui-visual-\$\{\{\s*github\.run_attempt\s*\}\}\s*$/m.test(upload.text)) {
    errors.push('ui-visual artifact must be named ui-visual-${{ github.run_attempt }}');
  }
  if (!/^ *if:\s*always\(\)\s*$/m.test(upload.text)) {
    errors.push('ui-visual artifacts must upload with if: always()');
  }
  if (!/^ *include-hidden-files:\s*true\s*$/m.test(upload.text)) {
    errors.push('ui-visual artifacts must set include-hidden-files: true');
  }
  if (!/^ *if-no-files-found:\s*ignore\s*$/m.test(upload.text)) {
    errors.push('ui-visual artifacts must ignore missing files');
  }
  if (!/^ *retention-days:\s*14\s*$/m.test(upload.text)) {
    errors.push('ui-visual artifacts must retain 14 days');
  }
  const paths = artifactPaths(upload.text);
  if (!paths) {
    errors.push('ui-visual artifacts must declare paths');
  } else if (paths.length !== 1 || paths[0] !== '.shots') {
    errors.push('ui-visual artifact paths must be restricted to .shots');
  }
}

function checkE2eJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *if:\s*needs\.plan\.outputs\.run_e2e\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("e2e job must run only when needs.plan.outputs.run_e2e == 'true'");
  }
  if (!/^ *strategy:\s*$/m.test(text)) errors.push('e2e job must declare a strategy');
  if (!/^ *fail-fast:\s*false\s*$/m.test(text)) errors.push('e2e job must set fail-fast: false');
  if (!/^ *shard:\s*\$\{\{\s*fromJSON\(needs\.plan\.outputs\.e2e_shards_list\)\s*\}\}\s*$/m.test(text)) {
    errors.push('e2e job matrix shard must use fromJSON(needs.plan.outputs.e2e_shards_list)');
  }
  if (!/^ *E2E_SHARDS:\s*\$\{\{\s*needs\.plan\.outputs\.e2e_shards\s*\}\}\s*$/m.test(text)) {
    errors.push('e2e job must pass E2E_SHARDS from plan');
  }
  if (!/^ *E2E_BASE:\s*\$\{\{\s*needs\.plan\.outputs\.e2e_base\s*\}\}\s*$/m.test(text)) {
    errors.push('e2e job must pass E2E_BASE from plan: ci-tier.mjs specs reads the changed specs against it');
  }
  if (!/^ *PLAYWRIGHT_JSON_OUTPUT_NAME:\s*dist\/playwright-report-\$\{\{\s*matrix\.shard\s*\}\}\.json\s*$/m.test(text)) {
    errors.push('e2e job must set PLAYWRIGHT_JSON_OUTPUT_NAME to dist/playwright-report-${{ matrix.shard }}.json (relative to ui/)');
  }
  if (!text.includes("if (-not (Test-Path 'ui/dist/playwright-report-${{ matrix.shard }}.json')) { throw")) {
    errors.push('e2e job must fail when its time report is missing');
  }
  if (!usesStep(text, './.github/actions/ui-browser')) {
    errors.push('e2e job must use ./.github/actions/ui-browser');
  }
  if (/actions\/setup-node|npm --prefix ui ci|playwright install|NotoSansSC|AddFontResourceW/.test(text)) {
    errors.push('e2e Node, npm ci, font and Chromium setup belong in ./.github/actions/ui-browser');
  }
  const steps = stepBlocks(lines, job.start, job.end);
  const prevAttempt = steps.find((step) => /id:\s*prev_attempt/.test(step.text));
  if (!prevAttempt || !/if:\s*github\.run_attempt > 1/.test(prevAttempt.text) || !/RUN_ATTEMPT:\s*\$\{\{\s*github\.run_attempt\s*\}\}/.test(prevAttempt.text)) {
    errors.push('e2e job must compute previous attempt number in a pwsh step from RUN_ATTEMPT env on attempt > 1');
  }
  const download = steps.find((step) => /uses:\s*actions\/download-artifact@v4/.test(step.text));
  if (!download || !/if:\s*github\.run_attempt > 1/.test(download.text) || !/continue-on-error:\s*true/.test(download.text)) {
    errors.push('e2e job must download previous shard artifact with continue-on-error on attempt > 1');
  }
  const lastFailed = steps.find((step) => /tools\/ci\/e2e-last-failed\.mjs/.test(step.text));
  if (!lastFailed || !/if:\s*github\.run_attempt > 1/.test(lastFailed.text)) {
    errors.push('e2e job must run tools/ci/e2e-last-failed.mjs on attempt > 1');
  }
  const scopedStep = steps.find((step) => /if:\s*needs\.plan\.outputs\.e2e_scope != 'full'/.test(step.text));
  if (!scopedStep || !/node tools\/ci\/ci-tier\.mjs specs/.test(scopedStep.text)) {
    errors.push('scoped e2e step must filter specs with node tools/ci/ci-tier.mjs specs');
  } else {
    if (!/LAST_FAILED_ARG:\s*\$\{\{\s*steps\.last_failed\.outputs\.arg\s*\}\}/.test(scopedStep.text)) {
      errors.push('scoped e2e step must pass LAST_FAILED_ARG via env');
    }
    if (!/--reporter=dot,json\s+\$filter\s+@extra/.test(scopedStep.text)) {
      errors.push('scoped e2e step must pass --reporter=dot,json, spec filter and @extra last-failed arg');
    }
    if (/--shard=/.test(scopedStep.text)) {
      errors.push('scoped e2e step must not pass --shard');
    }
  }
  const fullStep = steps.find((step) => /if:\s*needs\.plan\.outputs\.e2e_scope == 'full'/.test(step.text));
  if (!fullStep || !/node tools\/ci\/e2e-shards\.mjs \$\{\{\s*matrix\.shard\s*\}\} \$env:E2E_SHARDS/.test(fullStep.text)) {
    errors.push('full e2e step must compute its filter with node tools/ci/e2e-shards.mjs');
  } else {
    if (!/LAST_FAILED_ARG:\s*\$\{\{\s*steps\.last_failed\.outputs\.arg\s*\}\}/.test(fullStep.text)) {
      errors.push('full e2e step must pass LAST_FAILED_ARG via env');
    }
    if (!/playwright test --config ui\/playwright\.config\.ts --workers=1 --reporter=dot,json \$filter @extra/.test(fullStep.text)) {
      errors.push('full e2e step must run isolated Playwright with --reporter=dot,json, $filter and @extra last-failed arg');
    }
    if (/--shard=/.test(fullStep.text)) {
      errors.push('full e2e step must use the e2e-shards filter instead of --shard=');
    }
  }
  if (/--workers=(?!1\b)/.test(text)) {
    errors.push('e2e job must run Playwright with --workers=1');
  }
  const upload = steps.find((step) => /uses:\s*actions\/upload-artifact@/.test(step.text));
  if (!upload) {
    errors.push('e2e job must upload failure artifacts');
    return;
  }
  if (!/^ *name:\s*ui-e2e-\$\{\{\s*github\.run_attempt\s*\}\}-shard-\$\{\{\s*matrix\.shard\s*\}\}\s*$/m.test(upload.text)) {
    errors.push('e2e artifact must be named ui-e2e-${{ github.run_attempt }}-shard-${{ matrix.shard }}');
  }
  if (!/^ *if:\s*always\(\)\s*$/m.test(upload.text)) {
    errors.push('e2e artifacts must upload with if: always()');
  }
  if (!/^ *include-hidden-files:\s*true\s*$/m.test(upload.text)) {
    errors.push('e2e artifacts must set include-hidden-files: true');
  }
  if (!/^ *if-no-files-found:\s*ignore\s*$/m.test(upload.text)) {
    errors.push('e2e artifacts must ignore missing files');
  }
  if (!/^ *retention-days:\s*14\s*$/m.test(upload.text)) {
    errors.push('e2e artifacts must retain 14 days');
  }
  const paths = artifactPaths(upload.text);
  if (!paths) {
    errors.push('e2e artifacts must declare paths');
  } else {
    const expected = ['ui/dist/playwright', 'ui/dist/playwright-report-${{ matrix.shard }}.json'];
    const actual = [...paths].sort();
    const sortedExpected = [...expected].sort();
    if (actual.length !== sortedExpected.length || actual.some((p, i) => p !== sortedExpected[i])) {
      errors.push('e2e artifact paths must be restricted to ui/dist/playwright and ui/dist/playwright-report-${{ matrix.shard }}.json');
    }
  }
}

function checkUiAggregatorJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *name:\s*UI full\s*$/m.test(text)) errors.push('ui job must be named UI full');
  const needsMatch = /^ *needs:\s*(.+)$/m.exec(text);
  if (!needsMatch) {
    errors.push('ui aggregator must depend on plan, ui-unit, ui-visual and e2e');
  } else {
    for (const dep of ['plan', 'ui-unit', 'ui-visual', 'e2e']) {
      if (!new RegExp('\\b' + dep + '\\b').test(needsMatch[1])) {
        errors.push(`ui aggregator needs ${dep}`);
      }
    }
  }
  if (!/^ *if:\s*always\(\)\s*&&\s*needs\.plan\.result\s*==\s*'success'\s*$/m.test(text)) {
    errors.push("ui aggregator must run with if: always() && needs.plan.result == 'success'");
  }
  const steps = stepBlocks(lines, job.start, job.end);
  if (steps.length !== 1) {
    errors.push('ui aggregator must have a single step');
    return;
  }
  const step = steps[0];
  if (!/^ *shell:\s*pwsh\s*$/m.test(step.text)) errors.push('ui aggregator step must use shell: pwsh');
  for (const [key, expr] of [
    ['RUN_UNIT', 'needs.plan.outputs.run_unit'],
    ['RUN_VISUAL', 'needs.plan.outputs.run_visual'],
    ['RUN_E2E', 'needs.plan.outputs.run_e2e'],
    ['UI_UNIT_RESULT', 'needs.ui-unit.result'],
    ['UI_VISUAL_RESULT', 'needs.ui-visual.result'],
    ['E2E_RESULT', 'needs.e2e.result'],
  ]) {
    if (!new RegExp('^ *' + key + ':\\s*\\$\\{\\{\\s*' + escapeRegExp(expr) + '\\s*\\}\\}\\s*$', 'm').test(step.text)) {
      errors.push(`ui aggregator must pass ${expr} via ${key} env`);
    }
  }
  const runMatch = /run:\s*\|\s*\n([\s\S]*)$/.exec(step.text);
  if (!runMatch) {
    errors.push('ui aggregator must run a script');
  } else {
    const body = runMatch[1];
    if (/\$\{\{/.test(body)) {
      errors.push('ui aggregator must pass results via env, not interpolated into the script body');
    }
    for (const key of ['RUN_UNIT', 'RUN_VISUAL', 'RUN_E2E', 'UI_UNIT_RESULT', 'UI_VISUAL_RESULT', 'E2E_RESULT']) {
      if (!body.includes(`$env:${key}`)) {
        errors.push(`ui aggregator script must check $env:${key}`);
      }
    }
    if (!/-notin\s+@\('true',\s*'false'\)/.test(body)) {
      errors.push('ui aggregator script must reject invalid run flags');
    }
    if (!/exit 1/.test(body)) errors.push('ui aggregator must exit non-zero on failure');
  }
}

function checkRustCacheStep(job, jobName, lines, expectedKey, errors) {
  const steps = stepBlocks(lines, job.start, job.end);
  const cacheIndex = steps.findIndex((step) => usesStep(step.text, 'Swatinem/rust-cache@v2'));
  if (cacheIndex < 0) {
    errors.push(`${jobName} job must restore the Rust build cache with Swatinem/rust-cache@v2`);
    return;
  }
  const cache = steps[cacheIndex];
  if (!/^ *uses:\s*Swatinem\/rust-cache@v2\s*$/m.test(cache.text)) {
    errors.push(`${jobName} job must use Swatinem/rust-cache@v2`);
  }
  if (!/^ *-\s*name:\s*Rust build cache\s*$/m.test(cache.text)) {
    errors.push(`${jobName} job must name the cache step Rust build cache`);
  }
  const setupIndex = steps.findIndex((step) => usesStep(step.text, './.github/actions/setup'));
  if (setupIndex < 0 || cacheIndex !== setupIndex + 1) {
    errors.push(`${jobName} job must run Rust build cache directly after Shared Windows setup`);
  }
  if (!new RegExp('^ *key:\\s*' + escapeRegExp(expectedKey) + '\\s*$', 'm').test(cache.text)) {
    errors.push(`${jobName} job Rust build cache key must be ${expectedKey}`);
  }
  if (!/^ *cache-on-failure:\s*false\s*$/m.test(cache.text)) {
    errors.push(`${jobName} job Rust build cache must set cache-on-failure: false`);
  }
  if (!RUST_CACHE_SAVE_IF.test(cache.text)) {
    errors.push(`${jobName} job Rust build cache must save only on master pushes`);
  }
}

function checkRustDebugZeroEnv(job, jobName, errors) {
  if (!/^ *CARGO_PROFILE_DEV_DEBUG:\s*'0'\s*$/m.test(job.text)) {
    errors.push(`${jobName} job must set CARGO_PROFILE_DEV_DEBUG: '0'`);
  }
  if (!/^ *CARGO_PROFILE_TEST_DEBUG:\s*'0'\s*$/m.test(job.text)) {
    errors.push(`${jobName} job must set CARGO_PROFILE_TEST_DEBUG: '0'`);
  }
}

function checkRustLintJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *name:\s*Rust lint\s*$/m.test(text)) {
    errors.push('rust-lint job must be named Rust lint');
  }
  if (!/^ *if:\s*needs\.plan\.outputs\.run_rust\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("rust-lint job must run only when needs.plan.outputs.run_rust == 'true'");
  }
  if (!/npm --prefix ui run build(?:\s|$)/m.test(text)) {
    errors.push('rust-lint job must build the UI app bundle before Rust commands');
  }
  if (!/^ *MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}\s*$/m.test(text)) {
    errors.push('rust-lint job must pass MPV_ARCHIVE_URL from repository variables via job env');
  }
  checkRustDebugZeroEnv(job, 'rust-lint', errors);
  checkRustCacheStep(job, 'rust-lint', lines, 'rust-lint', errors);
  if (!/cargo fmt --all --check/.test(text)) errors.push('rust-lint job must run cargo fmt --all --check');
  if (!/cargo clippy --workspace --all-targets -- -D warnings/.test(text)) {
    errors.push('rust-lint job must run cargo clippy --workspace --all-targets -- -D warnings');
  }
  if (!/^ *run:\s*cargo clippy -p mypikpak-desktop --lib --config profile\.dev\.debug-assertions=false -- -D warnings\s*$/m.test(text)) {
    errors.push('rust-lint job must run cargo clippy -p mypikpak-desktop --lib --config profile.dev.debug-assertions=false -- -D warnings');
  }
  const steps = stepBlocks(lines, job.start, job.end);
  const clippyIndex = steps.findIndex((step) => /^ *-\s*name:\s*Rust clippy\s*$/m.test(step.text));
  const releaseIndex = steps.findIndex((step) => /^ *-\s*name:\s*Rust clippy \(release cfg\)\s*$/m.test(step.text));
  if (clippyIndex >= 0 && releaseIndex >= 0 && releaseIndex !== clippyIndex + 1) {
    errors.push('rust-lint job Rust clippy (release cfg) must directly follow Rust clippy');
  }
}

function checkRustTestsJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *name:\s*Rust tests \$\{\{\s*matrix\.part\s*\}\}\s*$/m.test(text)) {
    errors.push('rust-tests job must be named Rust tests ${{ matrix.part }}');
  }
  if (!/^ *if:\s*needs\.plan\.outputs\.run_rust\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("rust-tests job must run only when needs.plan.outputs.run_rust == 'true'");
  }
  if (!/^ *strategy:\s*$/m.test(text)) errors.push('rust-tests job must declare a strategy');
  if (!/^ *fail-fast:\s*false\s*$/m.test(text)) errors.push('rust-tests job must set fail-fast: false');
  if (!/^ *part:\s*\$\{\{\s*fromJSON\(needs\.plan\.outputs\.rust_parts_list\)\s*\}\}\s*$/m.test(text)) {
    errors.push('rust-tests job matrix part must use fromJSON(needs.plan.outputs.rust_parts_list)');
  }
  if (!/^ *MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}\s*$/m.test(text)) {
    errors.push('rust-tests job must pass MPV_ARCHIVE_URL from repository variables via job env');
  }
  checkTempOnWorkDrive(text, 'rust-tests', errors);
  checkRustDebugZeroEnv(job, 'rust-tests', errors);
  checkRustCacheStep(job, 'rust-tests', lines, 'rust-${{ matrix.part }}', errors);
  const steps = stepBlocks(lines, job.start, job.end);
  const uiBuildStep = steps.find((step) => /npm --prefix ui run build(?:\s|$)/m.test(step.text));
  if (!uiBuildStep) {
    errors.push('rust-tests job must build the UI app bundle for desktop');
  } else if (!/^ *if:\s*matrix\.part\s*==\s*'desktop'\s*$/m.test(uiBuildStep.text)) {
    errors.push("rust-tests UI app bundle step must be gated by if: matrix.part == 'desktop'");
  }
  const testStep = steps.find((step) => /tools\/ci\/rust-parts\.mjs args/.test(step.text));
  if (!testStep) {
    errors.push('rust-tests job must resolve packages with node tools/ci/rust-parts.mjs args');
  } else {
    if (!/PART:\s*\$\{\{\s*matrix\.part\s*\}\}/.test(testStep.text)) {
      errors.push('rust-tests step must pass PART via env');
    }
    if (!/cargo test @pkgArgs --no-fail-fast -- --show-output/.test(testStep.text)) {
      errors.push('rust-tests step must run cargo test @pkgArgs --no-fail-fast -- --show-output');
    }
    if (/--test\b/.test(testStep.text)) {
      errors.push('rust-tests step must not filter with --test');
    }
  }
  if (/backend_foundation|ipc_permissions/.test(text)) {
    errors.push('rust-tests job must not run a duplicate backend_foundation or ipc_permissions step');
  }
}

function checkRustAggregatorJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *name:\s*Rust full\s*$/m.test(text)) errors.push('rust job must be named Rust full');
  const needsMatch = /^ *needs:\s*(.+)$/m.exec(text);
  if (!needsMatch) {
    errors.push('rust aggregator must depend on plan, rust-lint and rust-tests');
  } else {
    for (const dep of ['plan', 'rust-lint', 'rust-tests']) {
      if (!new RegExp('\\b' + dep + '\\b').test(needsMatch[1])) {
        errors.push(`rust aggregator needs ${dep}`);
      }
    }
  }
  if (!/^ *if:\s*always\(\)\s*&&\s*needs\.plan\.result\s*==\s*'success'\s*&&\s*needs\.plan\.outputs\.run_rust\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("rust aggregator must run with if: always() && needs.plan.result == 'success' && needs.plan.outputs.run_rust == 'true'");
  }
  const steps = stepBlocks(lines, job.start, job.end);
  if (steps.length !== 1) {
    errors.push('rust aggregator must have a single step');
    return;
  }
  const step = steps[0];
  if (!/^ *shell:\s*pwsh\s*$/m.test(step.text)) errors.push('rust aggregator step must use shell: pwsh');
  for (const [key, expr] of [
    ['RUST_LINT_RESULT', 'needs.rust-lint.result'],
    ['RUST_TESTS_RESULT', 'needs.rust-tests.result'],
  ]) {
    if (!new RegExp('^ *' + key + ':\\s*\\$\\{\\{\\s*' + escapeRegExp(expr) + '\\s*\\}\\}\\s*$', 'm').test(step.text)) {
      errors.push(`rust aggregator must pass ${expr} via ${key} env`);
    }
  }
  const runMatch = /run:\s*\|\s*\n([\s\S]*)$/.exec(step.text);
  if (!runMatch) {
    errors.push('rust aggregator must run a script');
  } else {
    const body = runMatch[1];
    if (/\$\{\{/.test(body)) {
      errors.push('rust aggregator must pass results via env, not interpolated into the script body');
    }
    for (const key of ['RUST_LINT_RESULT', 'RUST_TESTS_RESULT']) {
      if (!body.includes(`$env:${key}`)) {
        errors.push(`rust aggregator script must check $env:${key}`);
      }
    }
    if (!/exit 1/.test(body)) errors.push('rust aggregator must exit non-zero on failure');
  }
}

function checkAppJob(job, lines, errors) {
  if (!job) return;
  const text = job.text;
  if (!/^ *if:\s*needs\.plan\.outputs\.package\s*==\s*'true'\s*$/m.test(text)) {
    errors.push("app job must run only when needs.plan.outputs.package == 'true'");
  }
  if (/CARGO_PROFILE_/.test(text)) {
    errors.push('app job must not set CARGO_PROFILE_* variables');
  }
  if (!usesStep(text, './.github/actions/package')) {
    errors.push('app job must package through ./.github/actions/package');
  }
  if (/scripts\/build-release\.ps1/.test(text)) {
    errors.push('app job must not call scripts/build-release.ps1 outside ./.github/actions/package');
  }
  if (/tools\/check-release-fake\.ps1|npm --prefix ui run build|ci-evidence\.json|ci-tier\.mjs evidence/.test(text)) {
    errors.push('app job packaging commands belong in ./.github/actions/package');
  }
  if (!/^ *MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}\s*$/m.test(text)) {
    errors.push('app job must pass MPV_ARCHIVE_URL from repository variables via job env');
  }
  checkRustCacheStep(job, 'app', lines, 'app-release', errors);
  const steps = stepBlocks(lines, job.start, job.end);
  const upload = steps.find((step) => /uses:\s*actions\/upload-artifact@/.test(step.text));
  if (upload) errors.push('app job must not upload installer or evidence artifacts');
  const packageIndex = steps.findIndex((step) => usesStep(step.text, './.github/actions/package'));
  const cacheIndex = steps.findIndex((step) => usesStep(step.text, 'Swatinem/rust-cache@v2'));
  if (packageIndex >= 0 && cacheIndex >= 0 && packageIndex !== cacheIndex + 1) {
    errors.push('app job must run ./.github/actions/package directly after Rust build cache');
  }
}

export function validateWorkflow(text) {
  const raw = String(text ?? '');
  if (!raw.trim()) return ['workflow is empty'];
  const content = stripComments(raw);
  const lines = normalizeLines(content);
  const errors = [];
  checkWorkflowTop(content, lines, errors);
  if (/scripts\/build-release\.ps1/.test(content)) {
    errors.push('workflow steps must not call scripts/build-release.ps1 outside ./.github/actions/package');
  }
  for (const required of [
    'cron:', 'node tools/ci/ci-tier.mjs plan $base', 'node tools/ci/ci-tier.mjs specs',
    'node tools/ci/e2e-shards.mjs', 'node tools/ci/rust-parts.mjs args',
    "if: needs.plan.outputs.run_unit == 'true'",
    "if: needs.plan.outputs.run_visual == 'true'",
    "if: needs.plan.outputs.run_e2e == 'true'",
    "if: needs.plan.outputs.run_rust == 'true'",
    "if: needs.plan.outputs.e2e_scope == 'full'",
    "if: needs.plan.outputs.e2e_scope != 'full'",
    'if-no-files-found: error', 'if ($result -ne $expected)',
    "if: needs.plan.outputs.package == 'true'",
    'uses: ./.github/actions/package', 'ci-plan.json', 'ci-plan-${{ github.run_attempt }}',
  ]) {
    if (!content.includes(required)) errors.push('missing CI tier contract: ' + required);
  }
  const { jobs, map } = jobBlocks(lines);
  if (!jobs) {
    errors.push('workflow must define jobs');
    return errors;
  }
  if (/playwright install|NotoSansSC-VF|D68BAFCB48A2707749396AA12BBBD833CB70401F3A9A689FD2902C7E0D295964/.test(content)) {
    errors.push('workflow must install Playwright and the reference font only through ./.github/actions/ui-browser');
  }
  if (!raw.includes('Avoid competing Chromium workers during first-paint measurements.')) {
    errors.push('e2e job must keep the competing Chromium workers comment');
  }
  if (content.includes('master-ui')) {
    errors.push('workflow must not reference removed tier master-ui');
  }
  checkJobShapes(lines, map, errors);
  checkPlanJob(map.get('plan'), lines, errors);
  checkFastJob(map.get('fast'), lines, errors);
  checkUiUnitJob(map.get('ui-unit'), lines, errors);
  checkUiVisualJob(map.get('ui-visual'), lines, errors);
  checkE2eJob(map.get('e2e'), lines, errors);
  checkUiAggregatorJob(map.get('ui'), lines, errors);
  checkRustLintJob(map.get('rust-lint'), lines, errors);
  checkRustTestsJob(map.get('rust-tests'), lines, errors);
  checkRustAggregatorJob(map.get('rust'), lines, errors);
  checkAppJob(map.get('app'), lines, errors);
  return errors;
}

export function validatePackageAction(text) {
  const errors = [];
  const raw = stripComments(String(text ?? ''));
  if (!raw.trim()) return ['package action is empty'];
  if (/\t/.test(raw)) errors.push('package action must use spaces, not tabs');
  if (/\$\{\{\s*secrets\./.test(raw)) errors.push('package action must not reference secrets');
  if (/\$\{\{\s*vars\./.test(raw)) errors.push('package action must not read vars.* directly; the workflow passes MPV_ARCHIVE_URL via env');
  if (/\$\{\{\s*inputs\./.test(raw) || /\binputs\./.test(raw)) errors.push('package action must not read inputs');
  if (/CARGO_PROFILE_/.test(raw)) errors.push('package action must not set CARGO_PROFILE_* variables');
  const lines = normalizeLines(raw);
  if (rootKey(lines, 'inputs')) errors.push('package action must not declare inputs');
  const runs = rootKey(lines, 'runs');
  if (!runs) {
    errors.push('package action must define runs');
  } else if (!/^ *using:\s*composite\s*$/m.test(runs.text)) {
    errors.push('package action must be a composite action');
  }
  if (!/npm --prefix ui run build/.test(raw)) errors.push('package action must build the UI app bundle');
  if (!/scripts\/build-release\.ps1/.test(raw)) errors.push('package action must build the Tauri release installer');
  if (!/tools\/check-release-fake\.ps1/.test(raw)) errors.push('package action must run the release fake-symbol scan');
  const scans = raw.match(/tools\/check-release-fake\.ps1/g)?.length ?? 0;
  if (scans < 2) errors.push('package action must scan both the NSIS installer and the release binary');
  if (!/-Filter\s+'\*-setup\.exe'/.test(raw) || !/Count\s*-ne\s*1/.test(raw) || !/expected one NSIS installer/.test(raw)) {
    errors.push('package action must require exactly one NSIS installer');
  }
  if (!/target\/release\/mypikpak-desktop\.exe/.test(raw)) {
    errors.push('package action must scan target/release/mypikpak-desktop.exe');
  }
  const blocks = runBlocks(lines, 0, lines.length);
  if (blocks.length < 3) errors.push('package action must define UI build, installer build and fake scan steps');
  for (const block of blocks) {
    if (!/\$ErrorActionPreference\s*=\s*'Stop'/.test(block.text)) {
      errors.push('package action run steps must set $ErrorActionPreference = Stop');
    }
    if (!/\$LASTEXITCODE\s*-ne\s*0/.test(block.text)) {
      errors.push('package action run steps must fail fast on native command errors');
    }
  }
  const pwshShells = raw.match(/^ *shell:\s*pwsh\s*$/gm)?.length ?? 0;
  if (pwshShells < blocks.length) {
    errors.push('every composite run step must declare shell: pwsh');
  }
  return errors;
}

export function validateReleaseWorkflow(text) {
  const raw = String(text ?? '');
  if (!raw.trim()) return ['release workflow is empty'];
  const content = stripComments(raw);
  const lines = normalizeLines(content);
  const errors = [];
  if (/\t/.test(content)) errors.push('release workflow must use spaces, not tabs');
  if (/continue-on-error/.test(content)) errors.push('release workflow must not use continue-on-error');
  if (/ci_run_id/.test(content)) errors.push('release workflow must not accept or use ci_run_id');
  if (/CARGO_PROFILE_/.test(content)) errors.push('release workflow must not set CARGO_PROFILE_* variables');
  if (/scripts\/build-release\.ps1/.test(content)) {
    errors.push('release workflow must not call scripts/build-release.ps1 outside ./.github/actions/package');
  }
  if (/evidence\.mjs|ci-evidence\.json/.test(content)) {
    errors.push('release workflow must not use evidence.mjs or ci-evidence.json');
  }
  if (!/^on:\n  workflow_dispatch:/m.test(content)) {
    errors.push('release workflow must be manually dispatched');
  }
  const permissions = rootKey(lines, 'permissions');
  if (!permissions) {
    errors.push('release workflow must declare read-only permissions');
  } else {
    const permLines = normalizeLines(permissions.text).map((line) => line.trim()).filter(Boolean);
    if (!permLines.includes('contents: read')) errors.push('release workflow permissions must be contents: read');
    if (permLines.some((line) => /:\s*write\b/.test(line))) {
      errors.push('release workflow top-level permissions must not include write');
    }
  }
  const { jobs, map } = jobBlocks(lines);
  if (!jobs) {
    errors.push('release workflow must define jobs');
    return errors;
  }
  if (map.has('build')) errors.push('release workflow must not define job build');
  for (const required of ['preflight', 'ci', 'package', 'publish']) {
    if (!map.has(required)) errors.push(`release workflow must define job ${required}`);
  }
  const preflight = map.get('preflight');
  if (preflight) {
    const text = preflight.text;
    if (!/^ *actions:\s*read\s*$/m.test(text)) errors.push('release preflight must have actions: read');
    for (const output of ['tests', 'ci_run', 'ci_attempt', 'visual_auto']) {
      if (!new RegExp('^ *' + output + ':', 'm').test(text)) {
        errors.push(`release preflight must expose output ${output}`);
      }
    }
    if (!/GH_TOKEN:\s*\$\{\{\s*github\.token\s*\}\}/.test(text)) errors.push('release preflight must pass GH_TOKEN');
    if (!/node tools\/ci\/release\.mjs select-ci/.test(text)) {
      errors.push('release preflight must run node tools/ci/release.mjs select-ci');
    }
    if (!/node tools\/ci\/release\.mjs preflight/.test(text)) {
      errors.push('release preflight must run node tools/ci/release.mjs preflight');
    }
    if (!/node tools\/guards\/run-all\.mjs --check --base/.test(text)) {
      errors.push('release preflight must run node tools/guards/run-all.mjs --check --base');
    }
    if (/run-all\.mjs --merge/.test(text)) errors.push('release preflight must not run run-all.mjs --merge');
    const steps = stepBlocks(lines, preflight.start, preflight.end);
    const installIndex = steps.findIndex((step) => /\bnpm --prefix ui ci\b/.test(step.text));
    const gateIndex = steps.findIndex((step) => /run-all\.mjs --check --base\b/.test(step.text));
    if (installIndex < 0 || (gateIndex >= 0 && installIndex > gateIndex)) {
      errors.push('release preflight must install UI dependencies (npm --prefix ui ci) before the range gate');
    } else {
      const install = steps[installIndex];
      if (!/^ *shell:\s*pwsh\s*$/m.test(install.text)) {
        errors.push('release preflight UI dependency install must use shell: pwsh');
      }
      if (!/\$LASTEXITCODE\s*-ne\s*0/.test(install.text)) {
        errors.push('release preflight UI dependency install must fail on native command errors');
      }
    }
  }
  const ci = map.get('ci');
  if (ci) {
    if (!/uses:\s*\.\/\.github\/workflows\/ci\.yml/.test(ci.text)) {
      errors.push('release ci job must call ./.github/workflows/ci.yml');
    }
    if (!/if:.*needs\.preflight\.outputs\.tests == 'run'/.test(ci.text)) {
      errors.push("release ci job must run only when needs.preflight.outputs.tests == 'run'");
    }
    if (!/with:\s*\n\s+base:\s*\$\{\{\s*needs\.preflight\.outputs\.base\s*\}\}/.test(ci.text)) {
      errors.push('release ci job must pass the prior release tag as base');
    }
    const permIndex = findKeyLine(lines, 'permissions', ci.start, ci.end);
    if (permIndex < 0) {
      errors.push('release ci job must declare permissions contents: read and actions: read');
    } else {
      const permBlock = childBlock(lines, permIndex);
      const permLines = normalizeLines(permBlock.text)
        .map((line) => line.trim())
        .filter(Boolean)
        .sort();
      if (permLines.length !== 2 || permLines[0] !== 'actions: read' || permLines[1] !== 'contents: read') {
        errors.push('release ci job permissions must be exactly contents: read and actions: read');
      }
    }
  }
  const pkg = map.get('package');
  if (pkg) {
    const text = pkg.text;
    if (!/needs:.*\bpreflight\b/.test(text) || !/needs:.*\bci\b/.test(text)) {
      errors.push('release package job must need preflight and ci');
    }
    if (!/tests == 'reuse'/.test(text) || !/tests == 'run'/.test(text)) {
      errors.push('release package job must handle reuse and run test routing');
    }
    if (!/^ *actions:\s*read\s*$/m.test(text) || !/contents:\s*read/.test(text)) {
      errors.push('release package job must have contents: read and actions: read');
    }
    if (!/persist-credentials:\s*false/.test(text)) {
      errors.push('release package job must not persist checkout credentials');
    }
    if (!/fetch-depth:\s*0/.test(text) || !/fetch-tags:\s*true/.test(text)) {
      errors.push('release package job must checkout full history and tags');
    }
    if (!usesStep(text, './.github/actions/setup')) errors.push('release package job must use ./.github/actions/setup');
    if (!/MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}/.test(text)) {
      errors.push('release package job must pass MPV_ARCHIVE_URL from repository variables');
    }
    if (!usesStep(text, 'Swatinem/rust-cache@v2')) {
      errors.push('release package job must restore the Rust build cache with Swatinem/rust-cache@v2');
    }
    if (!/key:\s*app-release\s*$/m.test(text)) errors.push('release package job Rust build cache key must be app-release');
    if (!/cache-on-failure:\s*false\s*$/m.test(text)) {
      errors.push('release package job Rust build cache must set cache-on-failure: false');
    }
    if (!RUST_CACHE_SAVE_IF.test(text) &&
        !/^ *save-if:\s*\$\{\{\s*github\.ref\s*==\s*'refs\/heads\/master'\s*\}\}\s*$/m.test(text)) {
      errors.push('release package job Rust build cache must save on master releases');
    }
    const steps = stepBlocks(lines, pkg.start, pkg.end);
    const setupIndex = steps.findIndex((step) => usesStep(step.text, './.github/actions/setup'));
    const cacheIndex = steps.findIndex((step) => usesStep(step.text, 'Swatinem/rust-cache@v2'));
    const packageIndex = steps.findIndex((step) => usesStep(step.text, './.github/actions/package'));
    if (setupIndex < 0 || cacheIndex !== setupIndex + 1) {
      errors.push('release package job must run Rust build cache directly after Shared Windows setup');
    }
    if (packageIndex !== cacheIndex + 1) {
      errors.push('release package job must run ./.github/actions/package directly after Rust build cache');
    }
    if (!/tools\/ci\/installer-smoke\.ps1/.test(text)) errors.push('release package job must run installer-smoke.ps1');
    if (!/PREVIOUS_TAG:\s*\$\{\{\s*needs\.preflight\.outputs\.previous_tag\s*\}\}/.test(text)) {
      errors.push('release package job must pass PREVIOUS_TAG from preflight');
    }
    if (!/node tools\/ci\/release\.mjs prepare-artifacts/.test(text)) {
      errors.push('release package job must run release.mjs prepare-artifacts');
    }
    if (/run-all|--merge/.test(text)) errors.push('release package job must not run foundation merge gates');
    if (/actions\/download-artifact@/.test(text)) {
      errors.push('release package job must not download CI installer artifacts');
    }
    if (/npm --prefix ui run build|scripts\/build-release\.ps1|check-release-fake\.ps1/.test(text)) {
      errors.push('release package job packaging commands belong in ./.github/actions/package');
    }
    if (!/uses:\s*actions\/upload-artifact@v4/.test(text)) {
      errors.push('release package job must upload release artifacts');
    }
    if (!/RELEASE_INSTALLER:\s*\$\{\{\s*needs\.preflight\.outputs\.installer_name\s*\}\}/.test(text)) {
      errors.push('release package job must pass RELEASE_INSTALLER');
    }
  }
  const publish = map.get('publish');
  if (publish) {
    const text = publish.text;
    if (!/needs:.*\bpreflight\b/.test(text) || !/needs:.*\bpackage\b/.test(text)) {
      errors.push('release publish job must need preflight and package');
    }
    if (!/needs\.package\.result == 'success'/.test(text)) {
      errors.push('release publish must require a successful package job');
    }
    if (!/environment:/.test(text)) errors.push('release publish must use a protected environment');
    if (!/^ *contents:\s*write\s*$/m.test(text)) errors.push('release publish must have contents: write');
    if (!/^ *actions:\s*read\s*$/m.test(text)) errors.push('release publish must have actions: read');
    if (!/node tools\/ci\/release\.mjs publish/.test(text)) {
      errors.push('release publish must run release.mjs publish');
    }
    if (!/RELEASE_CI_RUN:/.test(text) || !/RELEASE_CI_ATTEMPT:/.test(text)) {
      errors.push('release publish must pass the selected CI run and attempt');
    }
  }
  const writeCount = (content.match(/^ *contents:\s*write\s*$/gm) || []).length;
  if (writeCount !== 1) errors.push('release workflow must grant contents: write only in publish');
  return errors;
}

export function validateUiBrowserAction(text) {
  const errors = [];
  const raw = stripComments(String(text ?? ''));
  if (!raw.trim()) return ['ui-browser action is empty'];
  if (/\t/.test(raw)) errors.push('ui-browser action must use spaces, not tabs');
  if (/\$\{\{\s*secrets\./.test(raw)) errors.push('ui-browser action must not reference secrets');
  if (/\bvars\./.test(raw)) errors.push('ui-browser action must not read vars.* directly');
  if (/\$\{\{\s*inputs\./.test(raw) || /\binputs\./.test(raw)) {
    errors.push('ui-browser action must not read inputs');
  }
  const lines = normalizeLines(raw);
  if (rootKey(lines, 'inputs')) errors.push('ui-browser action must not declare inputs');
  const runs = rootKey(lines, 'runs');
  if (!runs) {
    errors.push('ui-browser action must define runs');
  } else if (!/^ *using:\s*composite\s*$/m.test(runs.text)) {
    errors.push('ui-browser action must be a composite action');
  }
  if (!usesStep(raw, 'actions/setup-node')) errors.push('ui-browser action must use actions/setup-node');
  if (!/^ *node-version:\s*['"]?24['"]?\s*$/m.test(raw)) {
    errors.push('ui-browser action must install Node 24');
  }
  if (!/^ *cache:\s*npm\s*$/m.test(raw)) errors.push('ui-browser action must cache npm');
  if (!/^ *cache-dependency-path:\s*ui\/package-lock\.json\s*$/m.test(raw)) {
    errors.push('ui-browser action npm cache must key on ui/package-lock.json');
  }
  if (!/npm --prefix ui ci/.test(raw)) {
    errors.push('ui-browser action must run npm --prefix ui ci');
  }
  if (!/notofonts\/noto-cjk\/165c01b46ea533872e002e0785ff17e44f6d97d8\/Sans\/Variable\/TTF\/Subset\/NotoSansSC-VF\.ttf/.test(raw)) {
    errors.push('ui-browser action must download the pinned DESIGN-UI-03 reference font');
  }
  if (!/D68BAFCB48A2707749396AA12BBBD833CB70401F3A9A689FD2902C7E0D295964/.test(raw)) {
    errors.push('ui-browser action must verify the Noto Sans SC SHA-256');
  }
  if (!/AddFontResourceW/.test(raw)) {
    errors.push('ui-browser action must register the reference font');
  }
  if (!/npx --prefix ui playwright install chromium/.test(raw)) {
    errors.push('ui-browser action must install Playwright Chromium');
  }
  const blocks = runBlocks(lines, 0, lines.length);
  if (blocks.length < 3) {
    errors.push('ui-browser action must define npm, font and Chromium steps');
  }
  for (const block of blocks) {
    if (!/\$ErrorActionPreference\s*=\s*'Stop'/.test(block.text)) {
      errors.push('ui-browser action run steps must set $ErrorActionPreference = Stop');
    }
    if (!/\$LASTEXITCODE\s*-ne\s*0/.test(block.text)) {
      errors.push('ui-browser action run steps must fail fast on native command errors');
    }
  }
  const pwshShells = raw.match(/^ *shell:\s*pwsh\s*$/gm)?.length ?? 0;
  if (pwshShells < blocks.length) {
    errors.push('every ui-browser composite run step must declare shell: pwsh');
  }
  return errors;
}

export function validateSetupAction(text) {
  const errors = [];
  const raw = stripComments(String(text ?? ''));
  if (!raw.trim()) return ['setup action is empty'];
  if (/\t/.test(raw)) errors.push('setup action must use spaces, not tabs');
  if (/\$\{\{\s*secrets\./.test(raw)) errors.push('setup action must not reference secrets');
  if (/\bvars\./.test(raw)) {
    errors.push('setup action must not read vars.* directly; the workflow passes MPV_ARCHIVE_URL via env');
  }
  const lines = normalizeLines(raw);
  if (rootKey(lines, 'inputs')) errors.push('shared setup action must not declare inputs');
  const runs = rootKey(lines, 'runs');
  if (!runs) {
    errors.push('setup action must define runs');
  } else if (!/^ *using:\s*composite\s*$/m.test(runs.text)) {
    errors.push('setup action must be a composite action');
  }
  if (!usesStep(raw, 'actions/setup-node')) errors.push('setup action must use actions/setup-node');
  if (!/^ *node-version:\s*['"]?24['"]?\s*$/m.test(raw)) {
    errors.push('setup action must install Node 24');
  }
  if (!/npm --prefix ui ci/.test(raw)) errors.push('setup action must run npm --prefix ui ci');

  const rustPin = /^ *RUST_VERSION:\s*['"]?([^'"\s#]+)['"]?\s*$/m.exec(raw);
  if (!rustPin) {
    errors.push('setup action must declare a pinned RUST_VERSION');
  } else if (!RUST_PIN_PATTERN.test(rustPin[1])) {
    errors.push('setup action RUST_VERSION must be an exact x.y.z pin');
  } else if (rustPin[1] !== EXPECTED_RUST_VERSION) {
    errors.push(`setup action RUST_VERSION must be ${EXPECTED_RUST_VERSION}`);
  }
  if (!/rustup toolchain install\s+\$env:RUST_VERSION\b/.test(raw)) {
    errors.push('setup action must install the pinned Rust toolchain explicitly');
  }
  if (!/rustup default\s+\$env:RUST_VERSION\b/.test(raw)) {
    errors.push('setup action must select the pinned Rust toolchain as default');
  }
  if (!/--component\s+rustfmt/.test(raw) || !/--component\s+clippy/.test(raw)) {
    errors.push('setup action must install rustfmt and clippy components');
  }
  if (/toolchain:\s*stable\b/.test(raw) || /dtolnay\/rust-toolchain@stable/.test(raw)) {
    errors.push('setup action must not use the floating stable Rust toolchain');
  }
  if (!/rustc --version/.test(raw)) {
    errors.push('setup action must verify the installed rustc version');
  }
  if (!/-notmatch[^\n]*\$env:RUST_VERSION/.test(raw)) {
    errors.push('setup action must verify installed rustc matches RUST_VERSION');
  }

  const tauriPin = /^ *TAURI_CLI_VERSION:\s*['"]?([^'"\s#]+)['"]?\s*$/m.exec(raw);
  if (!tauriPin) {
    errors.push('setup action must declare a pinned TAURI_CLI_VERSION');
  } else if (!TAURI_CLI_PIN_PATTERN.test(tauriPin[1])) {
    errors.push('setup action TAURI_CLI_VERSION must be an exact x.y.z pin');
  } else if (tauriPin[1] !== EXPECTED_TAURI_CLI_VERSION) {
    errors.push(`setup action TAURI_CLI_VERSION must be ${EXPECTED_TAURI_CLI_VERSION}`);
  }
  const cacheLine = lines.find((line) => /^ *key:\s*cargo-tauri-/.test(line));
  if (!cacheLine) {
    errors.push('setup action must cache the pinned Tauri CLI binary');
  } else if (tauriPin && !cacheLine.trim().endsWith(tauriPin[1])) {
    errors.push('setup action Tauri cache key must include the pinned version');
  }
  const installLine = lines.find((line) => /cargo install tauri-cli\b/.test(line));
  if (!installLine) {
    errors.push('setup action must install tauri-cli');
  } else {
    if (!/--version\s+"=\$env:TAURI_CLI_VERSION"/.test(installLine)) {
      errors.push('setup action must install tauri-cli at TAURI_CLI_VERSION');
    }
    if (!/--locked/.test(installLine)) {
      errors.push('setup action must install tauri-cli with --locked');
    }
    if (!/--force/.test(installLine)) {
      errors.push('setup action must force-replace a preinstalled Tauri CLI with the pinned version');
    }
  }
  if (/if\s*\(\s*-not\s*\(\s*Get-Command\s+cargo-tauri/.test(raw)) {
    errors.push('setup action must verify and replace preinstalled Tauri CLI versions');
  }
  if (!/\$installed\s+-ne\s+\$env:TAURI_CLI_VERSION/.test(raw)) {
    errors.push('setup action must compare the installed Tauri CLI version to the pin');
  }
  if (!/-notmatch[^\n]*\$env:TAURI_CLI_VERSION/.test(raw)) {
    errors.push('setup action must verify cargo tauri version matches TAURI_CLI_VERSION');
  }

  if (!/IsNullOrWhiteSpace\(\$env:MPV_ARCHIVE_URL\)/.test(raw)) {
    errors.push('setup action must fail clearly when MPV_ARCHIVE_URL is empty');
  }
  if (!/scripts\/vendor-libmpv\.ps1/.test(raw) || !/-Archive/.test(raw)) {
    errors.push('setup action must vendor libmpv through scripts/vendor-libmpv.ps1 -Archive');
  }

  const blocks = runBlocks(lines, 0, lines.length);
  if (blocks.length === 0) errors.push('setup action must define run steps');
  for (const block of blocks) {
    if (!/\$ErrorActionPreference\s*=\s*'Stop'/.test(block.text)) {
      errors.push('setup action run steps must set $ErrorActionPreference = Stop');
    }
    if (!/\$LASTEXITCODE\s*-ne\s*0/.test(block.text)) {
      errors.push('setup action run steps must fail fast on native command errors');
    }
  }
  const pwshShells = raw.match(/^ *shell:\s*pwsh\s*$/gm)?.length ?? 0;
  if (pwshShells < blocks.length) {
    errors.push('every composite run step must declare shell: pwsh');
  }
  return errors;
}

export function validateReadme(text) {
  const raw = String(text ?? '').replace(/<!--[\s\S]*?-->/g, '');
  const errors = [];
  if (!raw.trim()) return ['README is empty'];
  if (/\bbase-sha\b/.test(raw)) {
    errors.push('CI README must name the workflow input base, not base-sha');
  }
  const requirements = [
    ['setup action path', /\.github\/actions\/setup/],
    ['pull_request branch rule', /pull_request/],
    ['push branch rule', /push/],
    ['master branch rule', /master/],
    ['int/** branch rule', /int\/\*\*/],
    ['workflow_call trigger', /workflow_call/],
    ['base input name', /\bbase\b/],
    ['workflow_dispatch manual release caller', /workflow_dispatch/],
    ['prior tag base rule', /prior [^\n]*tag/i],
    ['explicit not HEAD rule', /not HEAD/i],
    ['merge-base resolution', /merge-base/],
    ['MPV_ARCHIVE_URL variable', /MPV_ARCHIVE_URL/],
    ['MPV_ARCHIVE_URL passed via workflow env', /via [^\n]*env/i],
    ['BASE_SHA env', /BASE_SHA/],
    ['Node 24', /Node(?:\.js)? 24/],
    ['pinned Rust version', /Rust 1\.100\.0/],
    ['pinned Tauri CLI version', /Tauri CLI 2\.12\.6/],
    ['preinstalled version replacement', /preinstalled/i],
    ['fail fast native errors', /fail fast/i],
    ['UI-only lane', /UI-only/],
    ['UI lane skips Rust/Tauri/MPV', /no Rust, Tauri CLI or libmpv/i],
    ['Rust lane builds UI app bundle', /builds the UI app bundle/i],
    ['hidden artifacts inventory', /include-hidden-files/],
    ['user approval for gate edits', /user approval/i],
    ['GATE-WAIVER', /GATE-WAIVER/],
    ['visual compare invocation', /tools\/visual\/compare\.mjs/],
    ['.shots artifacts', /\.shots/],
    ['failure artifacts', /failure artifacts/i],
    ['ci-required gate', /ci-required/],
    ['full 120 minute timeout', /120\s*min/i],
    ['no secrets', /no secrets/i],
    ['release-meta tier', /release-meta/i],
    ['ci-tools tier', /ci-tools/],
    ['package composite', /\.github\/actions\/package/],
    ['ci-plan artifact', /ci-plan/],
    ['package condition', /needs\.plan\.outputs\.package|package output/i],
    ['ui-browser composite', /\.github\/actions\/ui-browser/],
    ['E2E sharding', /E2E shard/],
    ['UI full aggregator', /UI full/],
    ['e2e_shards output', /e2e_shards/],
    ['UI visual job', /UI visual/],
    ['ci-reuse module', /ci-reuse\.mjs/],
    ['last-failed rerun', /--last-failed/],
    ['e2e-last-failed module', /e2e-last-failed\.mjs/],
    ['visualBase field', /visualBase/],
    ['ui-visual artifact', /ui-visual-/],
    ['Plan job', /\bPlan\b/],
    ['Rust lint job', /Rust lint/],
    ['Rust tests matrix', /Rust tests/],
    ['rust-parts module', /rust-parts\.mjs/],
    ['e2e-shards module', /e2e-shards\.mjs/],
    ['e2e-durations data', /e2e-durations\.json/],
  ];
  for (const [label, pattern] of requirements) {
    if (!pattern.test(raw)) errors.push(`CI README must document ${label}`);
  }
  return errors;
}

export function validateRepositoryCi(rootDir) {
  const read = (rel) => readFileSync(path.join(rootDir, rel), 'utf8');
  return {
    workflow: validateWorkflow(read('.github/workflows/ci.yml')),
    release: validateReleaseWorkflow(read('.github/workflows/release.yml')),
    setup: validateSetupAction(read('.github/actions/setup/action.yml')),
    uiBrowser: validateUiBrowserAction(read('.github/actions/ui-browser/action.yml')),
    package: validatePackageAction(read('.github/actions/package/action.yml')),
    readme: validateReadme(read('tools/ci/README.md')),
  };
}

const invokedDirectly =
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (invokedDirectly) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
  const result = validateRepositoryCi(root);
  const failures = [
    ...result.workflow.map((error) => `workflow: ${error}`),
    ...result.release.map((error) => `release: ${error}`),
    ...result.setup.map((error) => `setup: ${error}`),
    ...result.uiBrowser.map((error) => `ui-browser: ${error}`),
    ...result.package.map((error) => `package: ${error}`),
    ...result.readme.map((error) => `readme: ${error}`),
  ];
  if (failures.length > 0) {
    console.error(failures.join('\n'));
    process.exitCode = 1;
  } else {
    console.log('CI config OK');
  }
}
