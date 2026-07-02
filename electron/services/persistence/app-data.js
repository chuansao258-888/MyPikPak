'use strict'

const path = require('node:path')

function appDataRoot() {
  if (process.env.PIKPAK_ELECTRON_DATA_DIR) return process.env.PIKPAK_ELECTRON_DATA_DIR
  try {
    const electron = require('electron')
    if (electron && electron.app && electron.app.isReady && electron.app.isReady()) {
      return electron.app.getPath('userData')
    }
  } catch {
    /* plain node tests */
  }
  const base = process.env.APPDATA || process.env.LOCALAPPDATA || process.cwd()
  return path.join(base, 'pikpak-electron')
}

module.exports = { appDataRoot }
