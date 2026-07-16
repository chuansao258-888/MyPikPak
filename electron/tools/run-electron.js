'use strict'

const childProcess = require('node:child_process')
const path = require('node:path')
const { ensureNativeRuntime, runtimeEnvironment } = require('./native-runtime')

const PROJECT_ROOT = path.resolve(__dirname, '..')

function combinedFailure(primaryError, restoreError) {
  return new Error(
    `${primaryError.message}; Node ABI restore failed: ${restoreError.message}`,
    { cause: primaryError }
  )
}

function defaultOperations(
  projectRoot = PROJECT_ROOT,
  spawnSync = childProcess.spawnSync,
  electron = require('electron')
) {
  return {
    ensure: (runtime) => ensureNativeRuntime(runtime),
    launch(args) {
      const result = spawnSync(electron, ['.', ...args], {
        cwd: projectRoot,
        env: runtimeEnvironment('node'),
        stdio: 'inherit',
      })
      if (result.error) throw result.error
      if (result.status !== 0) throw new Error(`Electron exited with code ${result.status}`)
    },
  }
}

function runElectron(args = [], operations = defaultOperations()) {
  let primaryError = null
  try {
    operations.ensure('electron')
    operations.launch(args)
  } catch (error) {
    primaryError = error
  }

  let restoreError = null
  try {
    operations.ensure('node')
  } catch (error) {
    restoreError = error
  }

  if (primaryError && restoreError) throw combinedFailure(primaryError, restoreError)
  if (primaryError) throw primaryError
  if (restoreError) throw restoreError
}

if (require.main === module) {
  try {
    runElectron(process.argv.slice(2))
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}

module.exports = { defaultOperations, runElectron }
