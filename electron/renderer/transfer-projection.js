'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakTransferProjection = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  function validRevision(value) {
    return Number.isSafeInteger(value) && value >= 0
  }

  function validSnapshot(message) {
    return !!message && message.kind === 'snapshot' && validRevision(message.revision) &&
      Array.isArray(message.entries)
  }

  function validDelta(message) {
    return !!message && message.kind === 'delta' && validRevision(message.revision) &&
      Array.isArray(message.upserts) && Array.isArray(message.removedIds)
  }

  function createTransferProjection(options = {}) {
    const requestSnapshot = typeof options.requestSnapshot === 'function'
      ? options.requestSnapshot
      : async () => ({ kind: 'snapshot', revision: 0, entries: [] })
    const onChange = typeof options.onChange === 'function' ? options.onChange : () => {}
    const onRender = typeof options.onRender === 'function' ? options.onRender : () => {}
    const onError = typeof options.onError === 'function' ? options.onError : () => {}
    const isVisible = typeof options.isVisible === 'function' ? options.isVisible : () => true
    let projection = new Map()
    let revision = 0
    let initialized = false
    let dirty = false
    let buffered = []
    let resyncPromise = null
    let followupNeeded = false

    const entries = () => [...projection.values()].map((entry) => ({ ...entry }))

    function notify() {
      const current = entries()
      onChange(current, revision)
      if (isVisible()) {
        dirty = false
        onRender(current, revision)
      } else {
        dirty = true
      }
    }

    function applyDelta(message) {
      if (message.revision <= revision) return true
      if (message.revision !== revision + 1) return false
      for (const id of message.removedIds) projection.delete(String(id || ''))
      for (const entry of message.upserts) {
        const id = String(entry && entry.id || '')
        if (!id) continue
        projection.set(id, { ...(projection.get(id) || {}), ...entry, id })
      }
      revision = message.revision
      notify()
      return true
    }

    function drainBuffered() {
      const ordered = buffered
        .filter(validDelta)
        .sort((left, right) => left.revision - right.revision)
      buffered = []
      for (const message of ordered) {
        if (message.revision <= revision) continue
        if (!applyDelta(message)) buffered.push(message)
      }
      followupNeeded = buffered.some((message) => message.revision > revision + 1)
    }

    function applySnapshot(message) {
      if (!validSnapshot(message) || (initialized && message.revision < revision)) {
        throw new Error('transfer snapshot is invalid or stale')
      }
      const next = new Map()
      for (const entry of message.entries) {
        const id = String(entry && entry.id || '')
        if (id) next.set(id, { ...entry, id })
      }
      projection = next
      revision = message.revision
      initialized = true
      notify()
      drainBuffered()
    }

    function synchronize() {
      if (resyncPromise) return resyncPromise
      followupNeeded = false
      const currentRevision = revision
      const pending = Promise.resolve()
        .then(() => requestSnapshot())
        .then((message) => applySnapshot(message))
        .catch((error) => {
          onError(error)
          throw error
        })
        .finally(() => {
          if (resyncPromise !== pending) return
          resyncPromise = null
          if (followupNeeded && revision > currentRevision) queueMicrotask(() => synchronize().catch(() => {}))
        })
      resyncPromise = pending
      return pending
    }

    function receive(message) {
      if (!validDelta(message)) return false
      if (!initialized || resyncPromise) {
        buffered.push(message)
        return true
      }
      if (message.revision <= revision) return true
      if (!applyDelta(message)) {
        buffered.push(message)
        synchronize().catch(() => {})
      }
      return true
    }

    function render() {
      if (!initialized || !dirty) return false
      dirty = false
      onRender(entries(), revision)
      return true
    }

    function status() {
      return { revision, initialized, resyncing: !!resyncPromise, buffered: buffered.length, dirty }
    }

    return { receive, synchronize, render, entries, status }
  }

  return { createTransferProjection, validSnapshot, validDelta }
})
