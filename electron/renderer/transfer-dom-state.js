'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakTransferDomState = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  function reconcileKeyedRows(container, items, options = {}) {
    if (!container) return { created: 0, replaced: 0, removed: 0 }
    const keyFor = options.keyFor
    const keyFromNode = options.keyFromNode
    const render = options.render
    if (typeof keyFor !== 'function' || typeof keyFromNode !== 'function' || typeof render !== 'function') {
      throw new Error('keyed row reconciliation requires key and render functions')
    }

    const existing = new Map()
    for (const node of Array.from(container.children || [])) existing.set(String(keyFromNode(node)), node)
    const desired = []
    let created = 0
    let replaced = 0
    for (const item of Array.isArray(items) ? items : []) {
      const key = String(keyFor(item))
      if (!key) continue
      const current = existing.get(key) || null
      const node = render(item, current, key)
      if (!node) throw new Error(`renderer returned no node for ${key}`)
      if (!current) created += 1
      else if (node !== current) {
        container.replaceChild(node, current)
        replaced += 1
      }
      existing.delete(key)
      desired.push(node)
    }

    let removed = 0
    for (const node of existing.values()) {
      container.removeChild(node)
      removed += 1
    }
    for (let index = 0; index < desired.length; index += 1) {
      const node = desired[index]
      const current = container.children[index] || null
      if (current !== node) container.insertBefore(node, current)
    }
    return { created, replaced, removed }
  }

  return { reconcileKeyedRows }
})
