'use strict'

const { app } = require('electron')
const { MpvController } = require('../services/player/mpv-controller')

app.whenReady().then(() => {
  const controller = new MpvController()
  try {
    console.log(`MPV_ELECTRON:available=${controller.available()}`)
  } finally {
    controller.dispose()
    app.quit()
  }
}).catch((err) => {
  console.error(`MPV_ELECTRON:error=${err && err.message ? err.message : String(err)}`)
  app.exit(1)
})
