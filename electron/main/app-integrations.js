'use strict'

function registerMagnetProtocol(app, enabled) {
  if (!app || typeof app.setAsDefaultProtocolClient !== 'function') return false
  try { return !!(enabled ? app.setAsDefaultProtocolClient('magnet') : app.removeAsDefaultProtocolClient && app.removeAsDefaultProtocolClient('magnet')) } catch { return false }
}

function magnetProtocolStatus(app) {
  if (!app || typeof app.isDefaultProtocolClient !== 'function') return false
  try { return !!app.isDefaultProtocolClient('magnet') } catch { return false }
}

function sourceFolderName(source, mapping = {}) {
  const key = String(source || '').trim().toLowerCase()
  const fixed = { telegram: 'My Telegram', tiktok: 'My TikTok', x: 'My X', twitter: 'My X', facebook: 'My Facebook', youtube: 'My YouTube', pornhub: 'My Pornhub', upload: 'My Upload', share: 'My Share', ...mapping }
  return fixed[key] || 'My PikPak'
}

function normalizePlayerWindowSize(value) {
  const sizes = { small: { width: 960, height: 600 }, default: { width: 1280, height: 800 }, large: { width: 1600, height: 1000 } }
  return sizes[String(value || '')] || sizes.default
}

module.exports = { registerMagnetProtocol, magnetProtocolStatus, sourceFolderName, normalizePlayerWindowSize }
