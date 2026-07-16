'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakTransferControl = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  const METHODS = new Set(['pause', 'resume', 'cancel'])

  function createTransferControlRunner(options = {}) {
    const execute = typeof options.execute === 'function'
      ? options.execute
      : async () => { throw new Error('transfer control is unavailable') }
    const synchronize = typeof options.synchronize === 'function'
      ? options.synchronize
      : async () => {}
    const onPendingChange = typeof options.onPendingChange === 'function'
      ? options.onPendingChange
      : () => {}
    const onSuccess = typeof options.onSuccess === 'function' ? options.onSuccess : () => {}
    const onError = typeof options.onError === 'function' ? options.onError : () => {}
    const onRefreshError = typeof options.onRefreshError === 'function'
      ? options.onRefreshError
      : () => {}
    const pending = new Set()

    function isPending(id) {
      return pending.has(String(id || ''))
    }

    function hasPending() {
      return pending.size > 0
    }

    async function run(method, id, successMessage) {
      const transferId = String(id || '')
      if (!METHODS.has(method) || !transferId || pending.has(transferId)) return false
      pending.add(transferId)
      onPendingChange(transferId, true)
      try {
        try {
          await execute(method, transferId)
        } catch (error) {
          onError(error)
          return false
        }
        try {
          await synchronize()
          onSuccess(successMessage)
        } catch (error) {
          onRefreshError(error, successMessage)
        }
        return true
      } finally {
        pending.delete(transferId)
        onPendingChange(transferId, false)
      }
    }

    return { hasPending, isPending, run }
  }

  return { createTransferControlRunner }
})
