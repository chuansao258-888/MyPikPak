'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakRequestState = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  function responseIsCurrent(ticket, current) {
    return !!ticket && !!current &&
      ticket.generation === current.generation &&
      String(ticket.viewKey || '') === String(current.viewKey || '')
  }

  function uniqueNewFiles(existing, incoming) {
    const known = new Set((existing || []).map((file) => file && file.id).filter(Boolean))
    return (incoming || []).filter((file) => {
      if (!file || !file.id || known.has(file.id)) return false
      known.add(file.id)
      return true
    })
  }

  return { responseIsCurrent, uniqueNewFiles }
})
