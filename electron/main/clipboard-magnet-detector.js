'use strict'

const { normalizeMagnet } = require('../services/app/incoming-intent-queue')

function createClipboardMagnetDetector(options = {}) {
  const clipboard = options.clipboard
  const onMagnet = typeof options.onMagnet === 'function' ? options.onMagnet : () => {}
  let enabled = false
  let last = ''
  return {
    setEnabled(value) { enabled = !!value; if (!enabled) last = '' },
    inspect() {
      if (!enabled || !clipboard || typeof clipboard.readText !== 'function') return ''
      let text = ''
      try { text = clipboard.readText() } catch { return '' }
      const magnet = normalizeMagnet(text)
      if (!magnet || magnet === last) return ''
      last = magnet
      onMagnet(magnet)
      return magnet
    },
    reset() { last = '' },
  }
}

module.exports = { createClipboardMagnetDetector }
