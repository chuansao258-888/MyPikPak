'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakConfirmDialogState = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  function normalizeOption(option) {
    if (!option || typeof option !== 'object') return null
    const key = String(option.key || '').trim()
    if (!key) return null
    return {
      key,
      label: String(option.label || ''),
      // Linked destructive options are always opt-in. A caller cannot ship one
      // pre-checked, so an accidental Enter can never widen the blast radius.
      checked: false,
    }
  }

  function normalizeSpec(spec) {
    if (!spec || typeof spec !== 'object') return null
    const title = String(spec.title || '').trim()
    if (!title) return null
    const seen = new Set()
    const options = (Array.isArray(spec.options) ? spec.options : [])
      .map(normalizeOption)
      .filter((option) => {
        if (!option || seen.has(option.key)) return false
        seen.add(option.key)
        return true
      })
    return {
      title,
      body: String(spec.body || ''),
      confirmLabel: String(spec.confirmLabel || '确定'),
      cancelLabel: String(spec.cancelLabel || '取消'),
      danger: spec.danger !== false,
      options,
    }
  }

  function optionValues(spec) {
    const values = {}
    for (const option of spec.options) values[option.key] = option.checked
    return values
  }

  // One controller owns the single confirm dialog. `request` resolves per call
  // so a caller can never receive another caller's answer, and a second request
  // is rejected while one is pending rather than silently replacing it.
  function createConfirmController(options = {}) {
    const onChange = typeof options.onChange === 'function' ? options.onChange : () => {}
    let pending = null

    function isPending() {
      return !!pending
    }

    function current() {
      return pending ? { ...pending.spec, options: pending.spec.options.map((o) => ({ ...o })) } : null
    }

    function request(spec) {
      const normalized = normalizeSpec(spec)
      if (!normalized) return Promise.resolve(null)
      if (pending) return Promise.resolve(null)
      return new Promise((resolve) => {
        pending = { spec: normalized, resolve }
        onChange(current())
      })
    }

    function toggleOption(key) {
      if (!pending) return false
      const option = pending.spec.options.find((item) => item.key === String(key || ''))
      if (!option) return false
      option.checked = !option.checked
      onChange(current())
      return option.checked
    }

    function settle(result) {
      if (!pending) return false
      const { resolve } = pending
      pending = null
      onChange(null)
      resolve(result)
      return true
    }

    function confirm() {
      if (!pending) return false
      return settle({ confirmed: true, options: optionValues(pending.spec) })
    }

    function cancel() {
      if (!pending) return false
      return settle({ confirmed: false, options: optionValues(pending.spec) })
    }

    return { request, toggleOption, confirm, cancel, isPending, current }
  }

  return { createConfirmController, normalizeSpec }
})
