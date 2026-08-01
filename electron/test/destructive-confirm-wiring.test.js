'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')

const bridge = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'bridge.js'), 'utf8')

// Every destructive call the renderer can make. Adding a new one without a
// confirm gate must fail this file rather than ship silently.
const DESTRUCTIVE_INVOKES = [
  { label: '彻底删除', pattern: /invoke\('client', 'deleteFiles', \[file\.id\]\)/ },
  { label: '移到回收站', pattern: /invoke\('client', 'trashFile', file\.id\)/ },
  { label: '批量彻底删除', pattern: /invoke\('client', 'batchDelete', ids\)/ },
  { label: '批量移到回收站', pattern: /invoke\('client', 'batchTrash', ids\)/ },
  {
    label: '清空回收站',
    pattern: /invoke\('client', 'deleteFiles', batch\)/,
    // Gated indirectly: the only caller of emptyTrashCompletely is a confirm.
    indirectGate: /withConfirm\(\{[\s\S]{0,300}?\}, emptyTrashCompletely\)/,
  },
  { label: '删除分享', pattern: /invoke\('client', 'shareBatchDelete'/ },
  { label: '单条云任务删除', pattern: /invoke\('cloud', 'deleteTask'/ },
  { label: '任务页清除全部', pattern: /invoke\('cloud', 'clearTasks'\), loadTasks/ },
  { label: '浮动中心清除全部', pattern: /invoke\('cloud', 'clearTasks'\)\)(?!,\s*loadTasks)/ },
  { label: '浮动中心清除本地完成记录', pattern: /invoke\('transfers', 'clearFinished'\)/ },
  { label: '取消传输', pattern: /transferControlRunner\.run\('cancel'/ },
  { label: '删除传输记录', pattern: /invoke\('transfers', 'remove'/ },
  { label: '清除播放历史', pattern: /invoke\('history', 'clear'\)/ },
]

function gateBefore(source, index, window = 900) {
  return source.slice(Math.max(0, index - window), index)
}

test('every destructive renderer call sits behind a confirm gate', () => {
  for (const entry of DESTRUCTIVE_INVOKES) {
    const match = entry.pattern.exec(bridge)
    assert.ok(match, `destructive call not found: ${entry.label}`)
    if (entry.indirectGate) {
      assert.match(bridge, entry.indirectGate, `${entry.label} lost its confirm gate`)
      // The indirectly gated helper must have exactly one caller.
      const callers = bridge.match(/emptyTrashCompletely/g) || []
      assert.equal(callers.length, 2, 'emptyTrashCompletely must have one definition and one caller')
      continue
    }
    const preceding = gateBefore(bridge, match.index)
    assert.ok(
      /withConfirm\(\{|confirmDestructive\(\{|answer\.confirmed/.test(preceding),
      `${entry.label} is reachable without a confirm gate`
    )
  }
})

test('the destructive call inventory matches what the renderer actually contains', () => {
  // A count guard: a newly added destructive invoke shows up here first.
  const counted = [
    ...bridge.matchAll(/invoke\('client', '(deleteFiles|trashFile|batchDelete|batchTrash|shareBatchDelete)'/g),
    ...bridge.matchAll(/invoke\('cloud', '(deleteTask|clearTasks)'/g),
    ...bridge.matchAll(/invoke\('history', 'clear'\)/g),
    ...bridge.matchAll(/invoke\('transfers', 'remove'/g),
    ...bridge.matchAll(/invoke\('transfers', 'clearFinished'\)/g),
  ]
  assert.equal(counted.length, 12, 'destructive invoke count changed; update the confirm inventory')
})

// The bridge.js-only inventory above is exactly how the settings-page
// history.clear entry stayed unconfirmed: it uses checked(), not invoke(), and
// lives in another file. Sweep every renderer file and match both helpers.
const RENDERER_DIR = path.join(__dirname, '..', 'renderer')
const DESTRUCTIVE_CALL = /(?:checked|invoke)\(\s*'(?:client|cloud|transfers|history)'\s*,\s*'(deleteFiles|trashFile|batchDelete|batchTrash|shareBatchDelete|deleteTask|clearTasks|clearFinished|remove|clear)'/g

// Proximity is not a gate: an unrelated confirm sitting near an ungated call
// would pass a "look back N characters" check. These helpers compute the actual
// lexical extent of each gate by matching delimiters, so only calls that really
// sit inside a gated region count as gated.
function matchingParen(source, openIndex) {
  let depth = 0
  for (let i = openIndex; i < source.length; i += 1) {
    if (source[i] === '(') depth += 1
    else if (source[i] === ')') {
      depth -= 1
      if (depth === 0) return i
    }
  }
  return source.length
}

function enclosingBlockEnd(source, index) {
  let depth = 0
  for (let i = index; i < source.length; i += 1) {
    if (source[i] === '{') depth += 1
    else if (source[i] === '}') {
      if (depth === 0) return i
      depth -= 1
    }
  }
  return source.length
}

// A region is gated when it is either the argument list of withConfirm(...) or
// the remainder of the block guarded by an `answer.confirmed` early return.
function gatedRanges(source) {
  const ranges = []
  for (const match of source.matchAll(/withConfirm\(/g)) {
    const open = match.index + 'withConfirm'.length
    ranges.push([match.index, matchingParen(source, open)])
  }
  const guard = /if\s*\(\s*!\s*answer\s*\|\|\s*!\s*answer\.confirmed\s*\)\s*return\s*;?/g
  for (const match of source.matchAll(guard)) {
    const from = match.index + match[0].length
    ranges.push([from, enclosingBlockEnd(source, from)])
  }
  return ranges
}

function inRanges(ranges, index) {
  return ranges.some(([from, to]) => index >= from && index < to)
}

// Name of the function a given offset sits inside, by scanning backwards for
// the nearest declaration.
function enclosingFunctionName(source, index) {
  const declaration = /(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(/g
  let name = null
  for (const match of source.matchAll(declaration)) {
    if (match.index > index) break
    name = { name: match[1], start: match.index }
  }
  return name
}

// A helper that performs a destructive call is itself gated when every one of
// its call sites is gated. This replaces the previous hardcoded allowance for
// one specific helper with a rule that holds for any indirection.
// End offset of a function declaration's body. Matching must start *at* the
// body's opening brace; starting before it counts that brace as balanced and
// runs past the function, swallowing later call sites.
function functionBodyEnd(source, declStart) {
  const parenOpen = source.indexOf('(', declStart)
  if (parenOpen < 0) return source.length
  const bodyOpen = source.indexOf('{', matchingParen(source, parenOpen))
  if (bodyOpen < 0) return source.length
  return enclosingBlockEnd(source, bodyOpen + 1)
}

function helperIsFullyGated(source, ranges, helper) {
  const bodyEnd = functionBodyEnd(source, helper.start)
  const callSites = []
  for (const match of source.matchAll(new RegExp(`\\b${helper.name}\\s*\\(`, 'g'))) {
    if (match.index >= helper.start && match.index <= bodyEnd) continue
    callSites.push(match.index)
  }
  // Also accept passing the helper by reference, e.g. withConfirm({...}, helper).
  for (const match of source.matchAll(new RegExp(`,\\s*${helper.name}\\s*\\)`, 'g'))) {
    callSites.push(match.index)
  }
  if (!callSites.length) return false
  return callSites.every((index) => inRanges(ranges, index))
}

function ungatedDestructiveCalls(source) {
  const ranges = gatedRanges(source)
  const found = []
  DESTRUCTIVE_CALL.lastIndex = 0
  let match
  while ((match = DESTRUCTIVE_CALL.exec(source)) !== null) {
    if (inRanges(ranges, match.index)) continue
    const helper = enclosingFunctionName(source, match.index)
    if (helper && helperIsFullyGated(source, ranges, helper)) continue
    found.push(match[1])
  }
  return found
}

test('no renderer file anywhere reaches a destructive route without a confirm gate', () => {
  const ungated = []
  const files = fs.readdirSync(RENDERER_DIR)
    .filter((name) => name.endsWith('.js') || name.endsWith('.html'))
  for (const name of files) {
    const source = fs.readFileSync(path.join(RENDERER_DIR, name), 'utf8')
    for (const route of ungatedDestructiveCalls(source)) ungated.push(`${name}:${route}`)
  }
  assert.deepEqual(ungated, [], `unconfirmed destructive calls: ${ungated.join(', ')}`)
})

test('the guard reports every one of the 13 real entries as gated', () => {
  let gated = 0
  const files = fs.readdirSync(RENDERER_DIR)
    .filter((name) => name.endsWith('.js') || name.endsWith('.html'))
  for (const name of files) {
    const source = fs.readFileSync(path.join(RENDERER_DIR, name), 'utf8')
    DESTRUCTIVE_CALL.lastIndex = 0
    while (DESTRUCTIVE_CALL.exec(source) !== null) gated += 1
  }
  // 12 in bridge.js + history.clear in settings.html (D-22).
  assert.equal(gated, 13, 'destructive entry count changed; update the inventory and the plan')
})

test('an ungated call is still caught when unrelated confirm code sits right beside it', () => {
  // The exact false negative a proximity check would produce: a fully gated
  // action immediately above, and an ungated one directly after it.
  const source = [
    "function gatedNeighbour() {",
    "  return withConfirm({ title: '删除分享？' }, () =>",
    "    invoke('client', 'shareBatchDelete', [id]))",
    "}",
    "function sneaky() {",
    "  return invoke('history', 'clear')",
    "}",
  ].join('\n')
  assert.deepEqual(ungatedDestructiveCalls(source), ['clear'])
})

test('an ungated call inside the same function as a settled confirm is still caught', () => {
  // The confirm resolves and the guard returns, but a second destructive call
  // is placed *before* the guard, so it runs unconditionally.
  const source = [
    "async function mixed() {",
    "  invoke('client', 'deleteFiles', [id])",
    "  const answer = await confirmDestructive({ title: '清除？' })",
    "  if (!answer || !answer.confirmed) return",
    "  await invoke('history', 'clear')",
    "}",
  ].join('\n')
  assert.deepEqual(ungatedDestructiveCalls(source), ['deleteFiles'])
})

test('a helper reached from even one ungated call site is still reported', () => {
  // The indirection rule must require *every* call site to be gated, otherwise
  // adding one unguarded shortcut to an existing helper would slip through.
  const source = [
    "async function wipe() {",
    "  await invoke('history', 'clear')",
    "}",
    "function gated() {",
    "  return withConfirm({ title: '清除？' }, wipe)",
    "}",
    "function shortcut() {",
    "  return wipe()",
    "}",
  ].join('\n')
  assert.deepEqual(ungatedDestructiveCalls(source), ['clear'])
})

test('a helper whose only call site is gated is accepted', () => {
  const source = [
    "async function wipe() {",
    "  await invoke('history', 'clear')",
    "}",
    "function gated() {",
    "  return withConfirm({ title: '清除？' }, wipe)",
    "}",
  ].join('\n')
  assert.deepEqual(ungatedDestructiveCalls(source), [])
})

test('a genuinely gated call is not reported, so the guard is not trivially failing', () => {
  const source = [
    "async function fine() {",
    "  const answer = await confirmDestructive({ title: '清除？' })",
    "  if (!answer || !answer.confirmed) return",
    "  await invoke('history', 'clear')",
    "}",
  ].join('\n')
  assert.deepEqual(ungatedDestructiveCalls(source), [])
})

test('the settings page shares the same confirm controller as the workspace', () => {
  const settings = fs.readFileSync(path.join(RENDERER_DIR, 'settings.html'), 'utf8')
  assert.match(settings, /<script src="confirm-dialog-state\.js"><\/script>/)
  assert.match(settings, /createConfirmController\(/)
  assert.match(settings, /id="dlg-confirm"[^>]*role="alertdialog"/)
  // history.clear must sit inside the confirmed branch, not before it.
  const confirmIndex = settings.indexOf('confirmDestructive({')
  const clearIndex = settings.indexOf("checked('history','clear')")
  assert.ok(confirmIndex > 0 && clearIndex > confirmIndex, 'history.clear must follow its confirm')
  assert.match(settings, /if\(!answer \|\| !answer\.confirmed\) return;/)
})

test('clearCache stays unconfirmed on purpose because it drops only a rebuildable index', () => {
  const settings = fs.readFileSync(path.join(RENDERER_DIR, 'settings.html'), 'utf8')
  const call = "checked('settings','clearCache')"
  const index = settings.indexOf(call)
  assert.ok(index > 0, 'clearCache entry must exist')
  // Asserted so that gating it later is a deliberate decision, not a drift.
  // clearCache destroys no user data; the local search index rebuilds itself.
  assert.doesNotMatch(settings.slice(Math.max(0, index - 400), index), /confirmDestructive/)
})

test('the confirm dialog is loaded before bridge.js and has its own overlay', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'index.html'), 'utf8')
  assert.match(html, /<script src="confirm-dialog-state\.js"><\/script>[\s\S]*<script src="bridge\.js"><\/script>/)
  assert.match(html, /id="dlg-confirm"[^>]*role="alertdialog"/)
  assert.match(html, /id="confirmAccept"/)
  assert.match(html, /id="confirmCancel"/)
})

test('clearing the trash reads every page before deleting anything', () => {
  const fn = bridge.slice(
    bridge.indexOf('async function collectAllTrashIds'),
    bridge.indexOf('async function loadTrash')
  )
  assert.match(fn, /invoke\('client', 'listTrash', pageToken\)/)
  assert.match(fn, /nextPageToken/)
  // Discovery must complete before the first delete leaves the renderer.
  const discoveryEnd = fn.indexOf('return ids')
  const firstDelete = fn.indexOf("invoke('client', 'deleteFiles'")
  assert.ok(discoveryEnd > 0 && firstDelete > discoveryEnd, 'deletion must follow full discovery')
  // Repeated page tokens must not loop forever.
  assert.match(fn, /seenTokens\.has\(next\)/)
})

test('the emptied count reports confirmed deletions, never merely collected ids', () => {
  const fn = bridge.slice(
    bridge.indexOf('async function emptyTrashCompletely'),
    bridge.indexOf('async function loadTrash')
  )
  assert.match(fn, /confirmedDeleted \+= batch\.length/)
  // The increment must come after the awaited delete, not before it.
  const deleteIndex = fn.indexOf("invoke('client', 'deleteFiles', batch)")
  const countIndex = fn.indexOf('confirmedDeleted += batch.length')
  assert.ok(deleteIndex > 0 && countIndex > deleteIndex)
  assert.match(fn, /confirmedDeleted\s*\n\s*\?\s*`[\s\S]*confirmedDeleted/)
})

test('the empty-trash button is disabled when the bin is empty', () => {
  assert.match(bridge, /emptyTrashBtn\.disabled = state\.busy \|\| \(!state\.trash\.length && !state\.trashNextPage\)/)
  assert.match(bridge, /if \(!state\.trash\.length && !state\.trashNextPage\) return/)
})

test('only downloads offer the delete-local-file option', () => {
  const handler = bridge.slice(
    bridge.indexOf('const remove = event.target.closest'),
    bridge.indexOf('function ensureLocalTransferSurface') + 4000
  )
  assert.match(handler, /item\.direction !== 'up'/)
  assert.match(handler, /deleteLocalFile/)
})

test('escape and enter settle a pending confirm through the controller', () => {
  assert.match(bridge, /confirmController\.isPending\(\)/)
  assert.match(bridge, /confirmController\.cancel\(\)/)
  assert.match(bridge, /confirmController\.confirm\(\)/)
})

test('every path that dismisses the confirm dialog settles its pending promise', () => {
  assert.match(bridge, /if \(confirmController\.isPending\(\)\) return Promise\.resolve\(null\)/)
  assert.match(bridge, /if \(confirmController\.isPending\(\)\) confirmController\.cancel\(\)/)
  assert.match(bridge, /if \(o\.id === 'dlg-confirm'\) confirmController\.cancel\(\)/)
})
