'use strict'

function createTransferPowerPolicy(api = {}) {
  let enabled = false
  const activeIds = new Set()
  let blockerId = null
  const blocker = api.powerSaveBlocker
  const reconcile = () => {
    if (enabled && activeIds.size > 0 && blockerId == null && blocker && typeof blocker.start === 'function') blockerId = blocker.start('prevent-app-suspension')
    if ((!enabled || activeIds.size === 0) && blockerId != null && blocker && typeof blocker.stop === 'function') { blocker.stop(blockerId); blockerId = null }
  }
  return {
    setEnabled(value) { enabled = !!value; reconcile() },
    observe(message) {
      const snapshot = message && (message.snapshot || message.entry || message)
      if (!snapshot || !snapshot.id) return
      const states = new Set(['queued', 'running', 'transferring', 'hashing', 'probing'])
      if (states.has(String(snapshot.state || '').toLowerCase())) activeIds.add(String(snapshot.id))
      else activeIds.delete(String(snapshot.id))
      reconcile()
    },
    dispose() { activeIds.clear(); enabled = false; reconcile() },
    get active() { return activeIds.size },
  }
}

module.exports = { createTransferPowerPolicy }
