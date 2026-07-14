'use strict'

// Destructive live compatibility gate for CLOUD-PHASE-02. It creates one
// public, non-secret URL task and removes both the task record and any returned
// cloud file. Output is deliberately limited to status/count/cleanup metadata.

const { randomBytes } = require('node:crypto')
const path = require('node:path')
const fs = require('node:fs')
const { app, net } = require('electron')
const { AuthManager } = require('../services/api/auth-manager')
const { PikPakClient } = require('../services/api/pikpak-client')
const { sanitizeErrorReason } = require('../services/api/pikpak-api-transport')
const { TokenStore } = require('../services/persistence/token-store')
const { SettingsStore } = require('../services/persistence/settings-store')

const FIXTURE_BASE = 'https://raw.githubusercontent.com/electron/electron/main/LICENSE'

async function run() {
  // The development client intentionally stores app data under the historical
  // lowercase root while safeStorage remains bound to Electron's real PikPak
  // userData directory (and its Local State encryption key).
  if (!process.env.PIKPAK_ELECTRON_DATA_DIR) {
    process.env.PIKPAK_ELECTRON_DATA_DIR = path.join(app.getPath('appData'), 'pikpak-electron')
  }
  const tokenStore = new TokenStore()
  const auth = new AuthManager(tokenStore, { fetch: net.fetch })
  auth.setDeviceId(new SettingsStore().deviceId())
  const client = new PikPakClient(auth, tokenStore, { fetch: net.fetch })
  if (!auth.tokens || (!auth.hasValidAccessToken() && auth.isRefreshExpired())) {
    console.log(`LIVE_PHASE2:session-store file=${fs.existsSync(path.join(process.env.PIKPAK_ELECTRON_DATA_DIR, 'tokens.json')) ? 'present' : 'missing'} encryption=${tokenStore._codec ? 'available' : 'unavailable'} token=${auth.tokens ? 'expired' : 'unreadable'}`)
    throw liveError('saved session is unavailable', 'live_session_unavailable')
  }

  let taskId = ''
  let fileId = ''
  let taskCleanup = 'not-needed'
  let fileCleanup = 'not-needed'
  let primaryError = null
  try {
    console.log('LIVE_PHASE2:session=ok')
    const before = await client.listTasks()
    const beforeIds = new Set(before.tasks.map((task) => task.id).filter(Boolean))
    console.log(`LIVE_PHASE2:baseline=ok count=${before.tasks.length}`)

    const suffix = randomBytes(8).toString('hex')
    const created = await client.offlineAdd(FIXTURE_BASE + '?pikpak_phase2=' + suffix, '')
    taskId = String(created.taskId || '')
    fileId = String(created.fileId || '')
    console.log(`LIVE_PHASE2:create=ok task=${Boolean(taskId) ? 'present' : 'pending'} file=${Boolean(fileId) ? 'present' : 'pending'}`)

    const after = await client.listTasks()
    const candidates = after.tasks.filter((task) =>
      (taskId && task.id === taskId) ||
      (fileId && task.fileId === fileId) ||
      (!taskId && !beforeIds.has(task.id))
    )
    if (!taskId && candidates.length === 1) taskId = candidates[0].id
    if (!fileId && candidates.length === 1) fileId = candidates[0].fileId || ''
    if (!taskId || candidates.length !== 1) {
      throw liveError('created task could not be identified uniquely', 'live_task_not_observed')
    }
    console.log(`LIVE_PHASE2:observe=ok count=${after.tasks.length} matched=1`)
  } catch (error) {
    primaryError = error
  } finally {
    if (taskId) {
      try {
        await client.deleteTask(taskId)
        taskCleanup = 'ok'
      } catch {
        taskCleanup = 'failed'
      }
    }
    if (fileId) {
      try {
        await client.trashFile(fileId)
        fileCleanup = 'ok'
      } catch {
        fileCleanup = 'failed'
      }
    }
    console.log(`LIVE_PHASE2:cleanup task=${taskCleanup} file=${fileCleanup}`)
  }

  if (primaryError) throw primaryError
  if (taskCleanup !== 'ok' || (fileId && fileCleanup !== 'ok')) {
    throw liveError('live fixture cleanup failed', 'live_cleanup_failed')
  }
  console.log('LIVE_PHASE2:pass')
}

function liveError(message, code) {
  const error = new Error(message)
  error.code = code
  return error
}

async function execute() {
  try {
    await run()
    app.exit(0)
  } catch (error) {
    const code = String(error && error.code || 'live_phase2_failed').replace(/[^a-zA-Z0-9_-]/g, '').slice(0, 80)
    const reason = sanitizeErrorReason(error && error.message, 'live Phase 2 gate failed')
    console.log(`LIVE_PHASE2:fail code=${code} reason=${reason}`)
    app.exit(1)
  }
}

if (require.main === module) app.whenReady().then(execute)

module.exports = { run, execute }
