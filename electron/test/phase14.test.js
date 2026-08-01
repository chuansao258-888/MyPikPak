const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const test = require('node:test')

test('official external pages are fixed allowlist entries', () => {
  const { OFFICIAL_PAGES } = require('../services')
  assert.match(OFFICIAL_PAGES.feedback, /^https:\/\//)
  assert.match(OFFICIAL_PAGES.telegramBot, /^https:\/\//)
  assert.equal(Object.prototype.hasOwnProperty.call(OFFICIAL_PAGES, 'arbitrary'), false)
})

test('media viewer consumes quality/subtitle/autoplay preferences and external route', () => {
  const viewer = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'media-viewer.js'), 'utf8')
  const settings = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'settings.html'), 'utf8')
  const services = fs.readFileSync(path.join(__dirname, '..', 'services', 'index.js'), 'utf8')
  assert.match(viewer, /defaultQuality/)
  assert.match(viewer, /defaultSubtitle/)
  assert.match(viewer, /autoPlayNext/)
  assert.match(viewer, /openExternal/)
  assert.match(viewer, /function selectQualityOption\(options, desired\)/)
  assert.match(viewer, /Math\.abs\(left\.score - target\)/)
  assert.match(viewer, /window\.pikpak\.writeClipboard\(url\)/)
  for (const page of ['membership', 'redeem', 'feedback', 'telegramBot']) {
    assert.match(settings, new RegExp(`data-official-page="${page}"`))
  }
  assert.match(services, /allowed = new Set\(\['mpv', 'vlc'\]\)/)
})
