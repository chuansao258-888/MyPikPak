'use strict'

const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')

test('live Phase 2 verifier has a fixed public fixture, bounded output and finally cleanup', () => {
  const source = fs.readFileSync(path.join(__dirname, '..', 'tools', 'live-phase2.js'), 'utf8')
  assert.match(source, /raw\.githubusercontent\.com\/electron\/electron\/main\/LICENSE/)
  assert.match(source, /finally\s*\{[\s\S]*client\.deleteTask\(taskId\)[\s\S]*client\.trashFile\(fileId\)/)
  assert.match(source, /LIVE_PHASE2:cleanup task=/)
  assert.doesNotMatch(source, /\$\{(?:FIXTURE_BASE|suffix|taskId|fileId|accessToken|refreshToken)\}/)
})
