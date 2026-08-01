'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakFileBrowserControlsState = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  const SORT_OPTIONS = Object.freeze([
    Object.freeze({ key: 'nameAsc', label: 'A-Z' }),
    Object.freeze({ key: 'nameDesc', label: 'Z-A' }),
    Object.freeze({ key: 'modifiedDesc', label: '更新' }),
    Object.freeze({ key: 'modifiedAsc', label: '更旧' }),
    Object.freeze({ key: 'sizeDesc', label: '更大' }),
    Object.freeze({ key: 'sizeAsc', label: '更小' }),
  ])
  const SORT_KEYS = new Set(SORT_OPTIONS.map((option) => option.key))
  const SERVER_SORTS = Object.freeze({
    nameAsc: Object.freeze({ sort: 'name', sort_direction: 'asc' }),
    nameDesc: Object.freeze({ sort: 'name', sort_direction: 'desc' }),
    modifiedDesc: Object.freeze({ sort: 'modifiedTime', sort_direction: 'desc' }),
    modifiedAsc: Object.freeze({ sort: 'modifiedTime', sort_direction: 'asc' }),
    sizeDesc: Object.freeze({ sort: 'size', sort_direction: 'desc' }),
    sizeAsc: Object.freeze({ sort: 'size', sort_direction: 'asc' }),
  })
  const nameCollator = new Intl.Collator('zh-CN', { numeric: true, sensitivity: 'base' })

  function splitBreadcrumbs(crumbs, inlineLimit = 2) {
    const items = Array.isArray(crumbs) ? crumbs : []
    const limit = Math.max(1, Number(inlineLimit) || 2)
    if (items.length <= limit) return { hidden: [], visible: items.slice() }
    const splitAt = items.length - limit
    return {
      hidden: items.slice(0, splitAt),
      visible: items.slice(splitAt),
    }
  }

  function isFolder(file) {
    return !!file && file.kind === 'drive#folder'
  }

  function safeNumber(value) {
    const number = Number(value)
    return Number.isFinite(number) ? number : 0
  }

  function compareByOrder(a, b, order) {
    if (order === 'nameAsc' || order === 'nameDesc') {
      const compared = nameCollator.compare(String((a && a.name) || ''), String((b && b.name) || ''))
      return order === 'nameDesc' ? -compared : compared
    }
    const field = order.startsWith('size') ? 'size' : 'modified'
    const compared = safeNumber(a && a[field]) - safeNumber(b && b[field])
    return order.endsWith('Desc') ? -compared : compared
  }

  function serverSortFor(order) {
    const value = SERVER_SORTS[order]
    return value ? { ...value } : null
  }

  function groupFoldersFirst(files, folderFirst = true) {
    const rows = (Array.isArray(files) ? files : []).map((file, index) => ({ file, index }))
    if (!folderFirst) return rows.sort((a, b) => a.index - b.index).map(({ file }) => file)
    return rows
      .sort((left, right) => (isFolder(left.file) === isFolder(right.file) ? left.index - right.index : (isFolder(left.file) ? -1 : 1)))
      .map(({ file }) => file)
  }

  function sortFiles(files, options = {}) {
    const folderFirst = options.folderFirst !== false
    if (options.serverSorted === true) return groupFoldersFirst(files, folderFirst)
    const order = SORT_KEYS.has(options.order) ? options.order : 'modifiedDesc'
    return (Array.isArray(files) ? files : [])
      .map((file, index) => ({ file, index }))
      .sort((left, right) => {
        if (folderFirst && isFolder(left.file) !== isFolder(right.file)) {
          return isFolder(left.file) ? -1 : 1
        }
        return compareByOrder(left.file, right.file, order) || left.index - right.index
      })
      .map(({ file }) => file)
  }

  return { SORT_OPTIONS, splitBreadcrumbs, serverSortFor, groupFoldersFirst, sortFiles }
})
