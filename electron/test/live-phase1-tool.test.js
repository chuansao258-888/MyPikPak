const test = require('node:test')
const assert = require('node:assert')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

test('live Phase 1 verifier exits before network work when credentials are missing', () => {
  const env = { ...process.env }
  for (const key of ['PIKPAK_USERNAME', 'PIKPAK_USER', 'PIKPAK_PASSWORD', 'PIKPAK_PASS']) {
    delete env[key]
  }

  const script = path.join(__dirname, '..', 'tools', 'live-phase1.js')
  const res = spawnSync(process.execPath, [script], { env, encoding: 'utf8' })
  assert.strictEqual(res.status, 1)
  assert.match(res.stdout, /LIVE_PHASE1:missing-env/)
  assert.doesNotMatch(res.stdout + res.stderr, /access_token|refresh_token|Authorization|Bearer/)
})
