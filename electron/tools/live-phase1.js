'use strict'

// Live Phase 1 verification harness. Reads credentials from the process
// environment, performs a real password login, verifies the in-memory token
// store was populated, then fetches the first drive page. Never prints
// credentials, access tokens, refresh tokens, or request bodies.

const { AuthManager } = require('../services/api/auth-manager')
const { PikPakClient } = require('../services/api/pikpak-client')
const { MemoryTokenStore } = require('../services/persistence/memory-token-store')
const { generateDeviceId } = require('../services/persistence/device-id')

function readEnv() {
  return {
    user: process.env.PIKPAK_USERNAME || process.env.PIKPAK_USER || '',
    pass: process.env.PIKPAK_PASSWORD || process.env.PIKPAK_PASS || '',
    deviceId: process.env.PIKPAK_DEVICE_ID || '',
  }
}

function usage() {
  console.log('LIVE_PHASE1:missing-env')
  console.log('Set PIKPAK_USERNAME and PIKPAK_PASSWORD, then run npm run verify:live:phase1')
}

async function main() {
  const env = readEnv()
  if (!env.user || !env.pass) {
    usage()
    process.exitCode = 1
    return
  }

  const store = new MemoryTokenStore()
  const auth = new AuthManager(store)
  auth.setDeviceId(env.deviceId || generateDeviceId())
  const client = new PikPakClient(auth, store)

  console.log('LIVE_PHASE1:login=start')
  await client.login(env.user, env.pass)
  const tokenSet = store.load()
  if (!tokenSet || !tokenSet.access || !tokenSet.refresh) {
    throw new Error('login succeeded but in-memory token store was not populated')
  }
  console.log('LIVE_PHASE1:login=ok')
  console.log(`LIVE_PHASE1:token-store=ok accessExpiresAt=${tokenSet.accessExpiresAt} refreshExpiresAt=${tokenSet.refreshExpiresAt}`)

  console.log('LIVE_PHASE1:list=start')
  const page = await client.listFiles('', '')
  console.log(`LIVE_PHASE1:list=ok files=${page.files.length} nextPageToken=${page.nextPageToken ? 'present' : 'empty'}`)
}

main().catch((err) => {
  const code = err && err.code ? ` code=${err.code}` : ''
  const reason = err && err.message ? err.message : String(err)
  console.log(`LIVE_PHASE1:fail${code} reason=${reason}`)
  process.exitCode = 1
})
