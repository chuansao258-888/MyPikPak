const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const pkg = require(path.join('..', 'package.json'))
const {
  orchestratePackage,
  resolveNpmInvocation,
  successfulSqliteProbe,
  verifyPackagedRuntime,
} = require('../tools/package-electron')

test('packaging includes transfer hash worker runtime files', () => {
  const config = fs.readFileSync(path.join(__dirname, '..', 'electron-builder.yml'), 'utf8')
  assert.match(config, /^\s*- services\/\*\*\s*$/m)
  assert.ok(fs.existsSync(path.join(__dirname, '..', 'services', 'transfers', 'hash-worker.js')))
})

test('Electron dependency rebuild force-switches better-sqlite3 to the pinned runtime ABI', () => {
  assert.strictEqual(pkg.devDependencies['@electron/rebuild'], '4.0.4')
  assert.match(pkg.scripts['rebuild:electron-deps'], /electron-builder install-app-deps/)
  assert.match(pkg.scripts['rebuild:electron-deps'], /electron-rebuild -f -w better-sqlite3 -v 42\.5\.0/)
})

test('source app entry points establish native ABI through one runner', () => {
  assert.strictEqual(pkg.scripts.start, 'node tools/run-electron.js')
  assert.strictEqual(pkg.scripts.smoke, 'node tools/run-electron.js --smoke')
  assert.strictEqual(pkg.scripts['verify:live:phase2'], 'node tools/run-electron.js --live-phase2')
  assert.match(pkg.scripts.test, /^node tools\/native-runtime\.js node && /)
})

test('source SQLite smoke accepts only an exact successful query result', () => {
  assert.strictEqual(successfulSqliteProbe('SMOKE:sqlite={"ok":true,"value":1}\n'), true)
  assert.strictEqual(successfulSqliteProbe('SMOKE:sqlite={"ok":true,"value":2}\n'), false)
  assert.strictEqual(successfulSqliteProbe('SMOKE:sqlite={"ok":false,"value":1}\n'), false)
  assert.strictEqual(successfulSqliteProbe('SMOKE:ok\n'), false)
})

test('pack and dist use one orchestrator while builder cannot rewrite native dependencies', () => {
  const builder = fs.readFileSync(path.join(__dirname, '..', 'electron-builder.yml'), 'utf8')
  assert.strictEqual(pkg.scripts.pack, 'node tools/package-electron.js pack')
  assert.strictEqual(pkg.scripts.dist, 'node tools/package-electron.js dist')
  assert.match(builder, /^npmRebuild:\s*false\s*$/m)
})

test('package orchestration invokes npm through its JavaScript CLI', () => {
  const invocation = resolveNpmInvocation()
  assert.strictEqual(invocation.command, process.execPath)
  assert.match(invocation.args[0].replaceAll('\\', '/'), /\/npm\/bin\/npm-cli\.js$/)
})

test('package orchestration verifies the packaged runtime before restoring Node ABI', () => {
  const calls = []
  orchestratePackage('pack', {
    prepare: () => calls.push('prepare'),
    rebuildElectron: () => calls.push('electron'),
    build: (mode) => calls.push(`build:${mode}`),
    verify: () => calls.push('verify'),
    rebuildNode: () => calls.push('node'),
  })
  assert.deepStrictEqual(calls, ['prepare', 'electron', 'build:pack', 'verify', 'node'])
})

test('package orchestration restores Node ABI after any primary step fails', () => {
  for (const failedStep of ['prepare', 'rebuildElectron', 'build', 'verify']) {
    const calls = []
    const failure = new Error(`${failedStep} failed`)
    assert.throws(() => orchestratePackage('dist', {
      prepare: () => {
        calls.push('prepare')
        if (failedStep === 'prepare') throw failure
      },
      rebuildElectron: () => {
        calls.push('electron')
        if (failedStep === 'rebuildElectron') throw failure
      },
      build: () => {
        calls.push('build')
        if (failedStep === 'build') throw failure
      },
      verify: () => {
        calls.push('verify')
        if (failedStep === 'verify') throw failure
      },
      rebuildNode: () => calls.push('node'),
    }), (error) => error === failure)
    assert.strictEqual(calls.at(-1), 'node')
  }
})

test('package orchestration reports both the primary failure and Node restore failure', () => {
  assert.throws(() => orchestratePackage('pack', {
    prepare: () => {},
    rebuildElectron: () => {},
    build: () => { throw new Error('builder failed') },
    verify: () => {},
    rebuildNode: () => { throw new Error('node restore failed') },
  }), /builder failed[\s\S]*node restore failed/)
})

test('packaged runtime verifier requires app IPC and exact packaged SQLite probes', () => {
  const projectRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-package-test-'))
  const executable = path.join(projectRoot, 'dist', 'win-unpacked', 'PikPak.exe')
  const nativeBinding = path.join(projectRoot, 'dist', 'win-unpacked', 'resources', 'app.asar.unpacked', 'node_modules', 'better-sqlite3', 'build', 'Release', 'better_sqlite3.node')
  fs.mkdirSync(path.dirname(executable), { recursive: true })
  fs.mkdirSync(path.dirname(nativeBinding), { recursive: true })
  fs.writeFileSync(executable, '')
  fs.writeFileSync(nativeBinding, '')
  let probeDir = ''
  const calls = []
  try {
    verifyPackagedRuntime({
      projectRoot,
      spawnSync: (_command, commandArgs, options) => {
        calls.push({ commandArgs, options })
        probeDir = path.dirname(options.env.PIKPAK_SMOKE_LOG)
        if (options.env.ELECTRON_RUN_AS_NODE === '1') {
          assert.strictEqual(commandArgs.at(-1), nativeBinding)
          assert.match(fs.readFileSync(commandArgs[0], 'utf8'), /nativeBinding/)
          assert.match(fs.readFileSync(commandArgs[0], 'utf8'), /select 1 as value/i)
          fs.writeFileSync(options.env.PIKPAK_SQLITE_PROBE_LOG, 'PACKAGED_SQLITE:ok\n')
        } else {
          fs.writeFileSync(options.env.PIKPAK_SMOKE_LOG, 'SMOKE:ipc={"ok":false}\nSMOKE:probe={"ok":true,"value":{"signedIn":false}}\nSMOKE:sqlite={"ok":true,"value":1}\nSMOKE:ok\n')
        }
        return { status: 0, signal: null }
      },
    })
    assert.strictEqual(calls.length, 2)
    const appArgs = calls[0].commandArgs
    assert.ok(appArgs.includes('--smoke'))
    assert.ok(appArgs.includes('--page=index'))
    assert.ok(appArgs.includes('--probe'))
    assert.ok(appArgs.some((arg) => arg.startsWith('--user-data-dir=')))
    assert.strictEqual(calls[1].options.env.ELECTRON_RUN_AS_NODE, '1')
    assert.strictEqual(fs.existsSync(probeDir), false)
  } finally {
    fs.rmSync(projectRoot, { recursive: true, force: true })
  }
})

test('packaged runtime verifier rejects SMOKE:ok without a successful IPC probe', () => {
  const projectRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-package-test-'))
  const executable = path.join(projectRoot, 'dist', 'win-unpacked', 'PikPak.exe')
  fs.mkdirSync(path.dirname(executable), { recursive: true })
  fs.writeFileSync(executable, '')
  try {
    assert.throws(() => verifyPackagedRuntime({
      projectRoot,
      spawnSync: (_command, _args, options) => {
        fs.writeFileSync(options.env.PIKPAK_SMOKE_LOG, 'SMOKE:probe={"ok":false}\nSMOKE:ok\n')
        return { status: 0, signal: null }
      },
    }), /successful service probe/)
  } finally {
    fs.rmSync(projectRoot, { recursive: true, force: true })
  }
})

test('packaged runtime verifier rejects a missing SQLite query marker', () => {
  const projectRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-package-test-'))
  const executable = path.join(projectRoot, 'dist', 'win-unpacked', 'PikPak.exe')
  const nativeBinding = path.join(projectRoot, 'dist', 'win-unpacked', 'resources', 'app.asar.unpacked', 'node_modules', 'better-sqlite3', 'build', 'Release', 'better_sqlite3.node')
  fs.mkdirSync(path.dirname(executable), { recursive: true })
  fs.mkdirSync(path.dirname(nativeBinding), { recursive: true })
  fs.writeFileSync(executable, '')
  fs.writeFileSync(nativeBinding, '')
  try {
    assert.throws(() => verifyPackagedRuntime({
      projectRoot,
      spawnSync: (_command, _args, options) => {
        if (options.env.ELECTRON_RUN_AS_NODE !== '1') {
          fs.writeFileSync(options.env.PIKPAK_SMOKE_LOG, 'SMOKE:probe={"ok":true}\nSMOKE:sqlite={"ok":true,"value":1}\nSMOKE:ok\n')
        }
        return { status: 0, signal: null }
      },
    }), /SQLite probe did not report success/)
  } finally {
    fs.rmSync(projectRoot, { recursive: true, force: true })
  }
})

test('packaged runtime verifier rejects exit success without SMOKE:ok', () => {
  const projectRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-package-test-'))
  const executable = path.join(projectRoot, 'dist', 'win-unpacked', 'PikPak.exe')
  fs.mkdirSync(path.dirname(executable), { recursive: true })
  fs.writeFileSync(executable, '')
  try {
    assert.throws(() => verifyPackagedRuntime({
      projectRoot,
      spawnSync: (_command, _args, options) => {
        fs.writeFileSync(options.env.PIKPAK_SMOKE_LOG, 'SMOKE:fail=native dependency unavailable\n')
        return { status: 0, signal: null }
      },
    }), /packaged runtime smoke did not report SMOKE:ok/)
  } finally {
    fs.rmSync(projectRoot, { recursive: true, force: true })
  }
})

test('packaged runtime verifier cleans isolated data when the executable times out', () => {
  const projectRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-package-test-'))
  const executable = path.join(projectRoot, 'dist', 'win-unpacked', 'PikPak.exe')
  fs.mkdirSync(path.dirname(executable), { recursive: true })
  fs.writeFileSync(executable, '')
  let probeDir = ''
  try {
    assert.throws(() => verifyPackagedRuntime({
      projectRoot,
      spawnSync: (_command, _args, options) => {
        probeDir = path.dirname(options.env.PIKPAK_SMOKE_LOG)
        const error = new Error('timed out')
        error.code = 'ETIMEDOUT'
        return { error, status: null, signal: 'SIGTERM' }
      },
    }), /packaged runtime smoke could not start/)
    assert.strictEqual(fs.existsSync(probeDir), false)
  } finally {
    fs.rmSync(projectRoot, { recursive: true, force: true })
  }
})
