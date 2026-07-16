'use strict'

const childProcess = require('node:child_process')
const path = require('node:path')
const { resolveNpmInvocation } = require('./package-electron')

const PROJECT_ROOT = path.resolve(__dirname, '..')
const RUNTIMES = new Set(['node', 'electron'])
const SQLITE_PROBE = [
  "const Database = require('better-sqlite3')",
  "const db = new Database(':memory:')",
  "try {",
  "  const row = db.prepare('select 1 as value').get()",
  "  if (!row || row.value !== 1) process.exitCode = 1",
  "} finally { db.close() }",
].join(';')

function runtimeEnvironment(runtime, environment = process.env) {
  const next = { ...environment }
  if (runtime === 'electron') next.ELECTRON_RUN_AS_NODE = '1'
  else delete next.ELECTRON_RUN_AS_NODE
  return next
}

function defaultOperations(projectRoot = PROJECT_ROOT) {
  const npm = resolveNpmInvocation()
  const electron = require('electron')
  return {
    probe(runtime) {
      const command = runtime === 'electron' ? electron : process.execPath
      return childProcess.spawnSync(command, ['-e', SQLITE_PROBE], {
        cwd: projectRoot,
        env: runtimeEnvironment(runtime),
        stdio: 'ignore',
        windowsHide: true,
      })
    },
    rebuild(runtime) {
      const script = runtime === 'electron' ? 'rebuild:electron-deps' : 'rebuild:node-deps'
      const result = childProcess.spawnSync(npm.command, [...npm.args, 'run', script], {
        cwd: projectRoot,
        env: process.env,
        stdio: 'inherit',
        windowsHide: true,
      })
      if (result.error) throw result.error
      if (result.status !== 0) throw new Error(`${runtime} native dependency rebuild failed`)
    },
  }
}

function probeSucceeded(result) {
  return !!result && !result.error && result.status === 0
}

function ensureNativeRuntime(runtime, operations = defaultOperations()) {
  if (!RUNTIMES.has(runtime)) throw new Error('native runtime must be node or electron')
  if (probeSucceeded(operations.probe(runtime))) return { runtime, rebuilt: false }
  operations.rebuild(runtime)
  if (!probeSucceeded(operations.probe(runtime))) {
    throw new Error(`${runtime} native dependency probe failed after rebuild`)
  }
  return { runtime, rebuilt: true }
}

if (require.main === module) {
  try {
    ensureNativeRuntime(process.argv[2])
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}

module.exports = {
  SQLITE_PROBE,
  ensureNativeRuntime,
  probeSucceeded,
  runtimeEnvironment,
}
