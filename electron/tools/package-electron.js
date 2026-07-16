'use strict'

const childProcess = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const PROJECT_ROOT = path.resolve(__dirname, '..')

function resolveNpmInvocation() {
  const candidates = [
    process.env.npm_execpath,
    path.join(path.dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js'),
  ].filter(Boolean)
  const npmCli = candidates.find((candidate) => fs.existsSync(candidate))
  if (!npmCli) throw new Error('npm CLI is unavailable')
  return { command: process.execPath, args: [npmCli] }
}

function runCommand(command, args, projectRoot = PROJECT_ROOT) {
  const result = childProcess.spawnSync(command, args, {
    cwd: projectRoot,
    env: process.env,
    stdio: 'inherit',
    windowsHide: true,
  })
  if (result.error) throw result.error
  if (result.status !== 0) {
    throw new Error(`package command failed with exit code ${result.status}`)
  }
}

function defaultOperations(projectRoot = PROJECT_ROOT) {
  const npm = resolveNpmInvocation()
  const builderCli = path.join(
    projectRoot,
    'node_modules',
    'electron-builder',
    'out',
    'cli',
    'cli.js'
  )
  return {
    prepare: () => runCommand(npm.command, [...npm.args, 'run', 'prepare:mpv'], projectRoot),
    rebuildElectron: () => runCommand(npm.command, [...npm.args, 'run', 'rebuild:electron-deps'], projectRoot),
    build: (mode) => runCommand(process.execPath, [builderCli, ...(mode === 'pack' ? ['--dir'] : [])], projectRoot),
    verify: () => verifyPackagedRuntime({ projectRoot }),
    rebuildNode: () => runCommand(npm.command, [...npm.args, 'run', 'rebuild:node-deps'], projectRoot),
  }
}

function combinedFailure(primaryError, restoreError) {
  const error = new Error(
    `${primaryError.message}; Node ABI restore failed: ${restoreError.message}`,
    { cause: primaryError }
  )
  error.code = 'package_and_node_restore_failed'
  return error
}

function orchestratePackage(mode, operations = defaultOperations()) {
  if (mode !== 'pack' && mode !== 'dist') {
    throw new Error('package mode must be pack or dist')
  }

  let primaryError = null
  try {
    operations.prepare()
    operations.rebuildElectron()
    operations.build(mode)
    operations.verify()
  } catch (error) {
    primaryError = error
  }

  let restoreError = null
  try {
    operations.rebuildNode()
  } catch (error) {
    restoreError = error
  }

  if (primaryError && restoreError) throw combinedFailure(primaryError, restoreError)
  if (primaryError) throw primaryError
  if (restoreError) throw restoreError
}

function successfulServiceProbe(log) {
  const match = String(log || '').match(/^SMOKE:probe=(.+)$/m)
  if (!match) return false
  try {
    const result = JSON.parse(match[1])
    return !!(result && result.ok === true)
  } catch {
    return false
  }
}

function successfulSqliteProbe(log) {
  const match = String(log || '').match(/^SMOKE:sqlite=(.+)$/m)
  if (!match) return false
  try {
    const result = JSON.parse(match[1])
    return !!(result && result.ok === true && result.value === 1)
  } catch {
    return false
  }
}

function packagedSqliteProbeSource() {
  return `'use strict'\n` +
    `const fs = require('node:fs')\n` +
    `const Database = require(process.argv[2])\n` +
    `const db = new Database(':memory:', { nativeBinding: process.argv[3] })\n` +
    `try {\n` +
    `  const row = db.prepare('select 1 as value').get()\n` +
    `  if (!row || row.value !== 1) throw new Error('SQLite query returned an unexpected result')\n` +
    `  fs.writeFileSync(process.env.PIKPAK_SQLITE_PROBE_LOG, 'PACKAGED_SQLITE:ok\\n', 'utf8')\n` +
    `} finally {\n` +
    `  db.close()\n` +
    `}\n`
}

function verifyPackagedRuntime(options = {}) {
  const projectRoot = options.projectRoot || PROJECT_ROOT
  const spawnSync = options.spawnSync || childProcess.spawnSync
  const executable = path.join(projectRoot, 'dist', 'win-unpacked', 'PikPak.exe')
  if (!fs.existsSync(executable)) throw new Error('packaged runtime executable is missing')

  const probeDir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-packaged-smoke-'))
  const logPath = path.join(probeDir, 'smoke.log')
  const sqliteLogPath = path.join(probeDir, 'sqlite.log')
  const sqliteProbePath = path.join(probeDir, 'probe-packaged-sqlite.js')
  const userDataDir = path.join(probeDir, 'user-data')
  const screenshotDir = path.join(probeDir, 'screenshots')
  const sqlitePackageRoot = path.join(projectRoot, 'node_modules', 'better-sqlite3')
  const packagedNativeBinding = path.join(
    projectRoot,
    'dist',
    'win-unpacked',
    'resources',
    'app.asar.unpacked',
    'node_modules',
    'better-sqlite3',
    'build',
    'Release',
    'better_sqlite3.node'
  )
  try {
    const result = spawnSync(executable, [
      '--smoke',
      '--page=index',
      '--probe',
      `--user-data-dir=${userDataDir}`,
    ], {
      cwd: projectRoot,
      env: {
        ...process.env,
        PIKPAK_SMOKE_LOG: logPath,
        PIKPAK_SMOKE_DIR: screenshotDir,
      },
      encoding: 'utf8',
      timeout: 60000,
      windowsHide: true,
    })
    if (result.error) throw new Error('packaged runtime smoke could not start', { cause: result.error })
    if (result.status !== 0) {
      throw new Error(`packaged runtime smoke exited with code ${result.status}`)
    }
    const log = fs.existsSync(logPath) ? fs.readFileSync(logPath, 'utf8') : ''
    if (!/^SMOKE:ok\s*$/m.test(log) || /^SMOKE:fail=/m.test(log)) {
      throw new Error('packaged runtime smoke did not report SMOKE:ok')
    }
    if (!successfulServiceProbe(log)) {
      throw new Error('packaged runtime smoke did not report a successful service probe')
    }
    if (!successfulSqliteProbe(log)) {
      throw new Error('packaged runtime smoke did not report a successful SQLite probe')
    }
    if (!fs.existsSync(packagedNativeBinding)) {
      throw new Error('packaged SQLite native binding is missing')
    }
    fs.writeFileSync(sqliteProbePath, packagedSqliteProbeSource(), 'utf8')
    const sqliteResult = spawnSync(executable, [
      sqliteProbePath,
      sqlitePackageRoot,
      packagedNativeBinding,
    ], {
      cwd: projectRoot,
      env: {
        ...process.env,
        ELECTRON_RUN_AS_NODE: '1',
        PIKPAK_SMOKE_LOG: logPath,
        PIKPAK_SQLITE_PROBE_LOG: sqliteLogPath,
      },
      encoding: 'utf8',
      timeout: 60000,
      windowsHide: true,
    })
    if (sqliteResult.error) {
      throw new Error('packaged SQLite probe could not start', { cause: sqliteResult.error })
    }
    if (sqliteResult.status !== 0) {
      throw new Error(`packaged SQLite probe exited with code ${sqliteResult.status}`)
    }
    const sqliteLog = fs.existsSync(sqliteLogPath) ? fs.readFileSync(sqliteLogPath, 'utf8') : ''
    if (!/^PACKAGED_SQLITE:ok\s*$/m.test(sqliteLog)) {
      throw new Error('packaged SQLite probe did not report success')
    }
  } finally {
    fs.rmSync(probeDir, { recursive: true, force: true })
  }
}

if (require.main === module) {
  try {
    orchestratePackage(process.argv[2])
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}

module.exports = {
  orchestratePackage,
  resolveNpmInvocation,
  successfulSqliteProbe,
  verifyPackagedRuntime,
}
