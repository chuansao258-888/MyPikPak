'use strict'

const test = require('node:test')
const assert = require('node:assert/strict')
const {
  ensureNativeRuntime,
  probeSucceeded,
  runtimeEnvironment,
} = require('../tools/native-runtime')
const { defaultOperations, runElectron } = require('../tools/run-electron')

test('native runtime probe recognizes only a clean zero exit', () => {
  assert.strictEqual(probeSucceeded({ status: 0, error: undefined }), true)
  assert.strictEqual(probeSucceeded({ status: 1 }), false)
  assert.strictEqual(probeSucceeded({ status: 0, error: new Error('spawn failed') }), false)
  assert.strictEqual(probeSucceeded(null), false)
})

test('native runtime environment selects Electron-as-Node without leaking it to Node', () => {
  assert.strictEqual(runtimeEnvironment('electron', {}).ELECTRON_RUN_AS_NODE, '1')
  const nodeEnvironment = runtimeEnvironment('node', {
    ELECTRON_RUN_AS_NODE: '1',
    KEEP: 'yes',
  })
  assert.strictEqual('ELECTRON_RUN_AS_NODE' in nodeEnvironment, false)
  assert.strictEqual(nodeEnvironment.KEEP, 'yes')
})

test('matching native runtime does not rebuild', () => {
  const calls = []
  const result = ensureNativeRuntime('node', {
    probe: (runtime) => { calls.push(`probe:${runtime}`); return { status: 0 } },
    rebuild: (runtime) => calls.push(`rebuild:${runtime}`),
  })
  assert.deepStrictEqual(result, { runtime: 'node', rebuilt: false })
  assert.deepStrictEqual(calls, ['probe:node'])
})

test('mismatched native runtime rebuilds once and re-probes', () => {
  const calls = []
  let probes = 0
  const result = ensureNativeRuntime('electron', {
    probe: (runtime) => {
      calls.push(`probe:${runtime}`)
      probes += 1
      return { status: probes === 1 ? 1 : 0 }
    },
    rebuild: (runtime) => calls.push(`rebuild:${runtime}`),
  })
  assert.deepStrictEqual(result, { runtime: 'electron', rebuilt: true })
  assert.deepStrictEqual(calls, ['probe:electron', 'rebuild:electron', 'probe:electron'])
})

test('native runtime rejects invalid targets and failed post-rebuild probes', () => {
  assert.throws(() => ensureNativeRuntime('browser', {}), /node or electron/)
  assert.throws(() => ensureNativeRuntime('electron', {
    probe: () => ({ status: 1 }),
    rebuild: () => {},
  }), /probe failed after rebuild/)
})

test('Electron runner establishes Electron ABI and restores Node ABI after exit', () => {
  const calls = []
  runElectron(['--smoke'], {
    ensure: (runtime) => calls.push(`ensure:${runtime}`),
    launch: (args) => calls.push(`launch:${args.join(',')}`),
  })
  assert.deepStrictEqual(calls, ['ensure:electron', 'launch:--smoke', 'ensure:node'])
})

test('Electron runner launches the interactive source window visibly', () => {
  let invocation = null
  defaultOperations('project-root', (command, args, options) => {
    invocation = { command, args, options }
    return { status: 0 }
  }, 'electron-runtime').launch(['--page=index'])
  assert.strictEqual(invocation.command, 'electron-runtime')
  assert.deepStrictEqual(invocation.args, ['.', '--page=index'])
  assert.strictEqual(invocation.options.cwd, 'project-root')
  assert.strictEqual(invocation.options.windowsHide, undefined)
  assert.strictEqual('ELECTRON_RUN_AS_NODE' in invocation.options.env, false)
})

test('Electron runner restores Node ABI after launch failure', () => {
  const calls = []
  assert.throws(() => runElectron([], {
    ensure: (runtime) => calls.push(`ensure:${runtime}`),
    launch: () => { calls.push('launch'); throw new Error('launch failed') },
  }), /launch failed/)
  assert.deepStrictEqual(calls, ['ensure:electron', 'launch', 'ensure:node'])
})

test('Electron runner reports launch and Node ABI restore failures together', () => {
  assert.throws(() => runElectron([], {
    ensure: (runtime) => {
      if (runtime === 'node') throw new Error('restore failed')
    },
    launch: () => { throw new Error('launch failed') },
  }), /launch failed; Node ABI restore failed: restore failed/)
})
