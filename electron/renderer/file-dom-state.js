'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakFileDomState = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  const fingerprints = new WeakMap()

  function releaseFileThumbnail(thumbnail, urlApi) {
    if (!thumbnail || typeof thumbnail.getAttribute !== 'function' || typeof thumbnail.removeAttribute !== 'function') return
    const src = thumbnail.getAttribute('src') || ''
    if (src.startsWith('blob:') && urlApi && typeof urlApi.revokeObjectURL === 'function') {
      try { urlApi.revokeObjectURL(src) } catch {}
    }
    thumbnail.removeAttribute('src')
  }

  function reconcileFileNodes(container, items, options = {}) {
    if (!container) return { created: 0, reused: 0, replaced: 0, removed: 0, moved: 0 }
    const keyFor = options.keyFor
    const fingerprintFor = options.fingerprintFor
    const createNode = options.createNode
    const disposeNode = typeof options.disposeNode === 'function' ? options.disposeNode : () => {}
    if (typeof keyFor !== 'function' || typeof fingerprintFor !== 'function' || typeof createNode !== 'function') {
      throw new Error('file reconciliation requires key, fingerprint, and node factories')
    }

    const desiredItems = []
    const desiredKeys = new Set()
    for (const item of Array.isArray(items) ? items : []) {
      const key = String(keyFor(item) || '')
      if (!key) continue
      if (desiredKeys.has(key)) throw new Error(`duplicate file key: ${key}`)
      desiredKeys.add(key)
      desiredItems.push({ item, key })
    }

    const existing = new Map()
    for (const node of Array.from(container.children || [])) {
      const key = String(node && node.dataset && node.dataset.fileId || '')
      if (key) existing.set(key, node)
    }

    const desired = []
    const createdNodes = new Set()
    let created = 0
    let reused = 0
    let replaced = 0
    for (const { item, key } of desiredItems) {
      const fingerprint = String(fingerprintFor(item, key))
      const current = existing.get(key) || null
      let node = current
      if (current && fingerprints.get(current) === fingerprint) {
        reused += 1
      } else {
        node = createNode(item, key, fingerprint)
        if (!node) throw new Error(`file renderer returned no node for ${key}`)
        if (!node.dataset) node.dataset = {}
        node.dataset.fileId = key
        fingerprints.set(node, fingerprint)
        if (current) {
          container.replaceChild(node, current)
          disposeNode(current)
          replaced += 1
        } else {
          created += 1
          createdNodes.add(node)
        }
      }
      existing.delete(key)
      desired.push(node)
    }

    let removed = 0
    for (const node of existing.values()) {
      container.removeChild(node)
      disposeNode(node)
      removed += 1
    }

    let moved = 0
    for (let index = 0; index < desired.length; index += 1) {
      const node = desired[index]
      const current = container.children[index] || null
      if (current !== node) {
        container.insertBefore(node, current)
        if (!createdNodes.has(node)) moved += 1
      }
    }
    return { created, reused, replaced, removed, moved }
  }

  return { reconcileFileNodes, releaseFileThumbnail }
})
