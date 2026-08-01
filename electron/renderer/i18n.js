(function (root) {
  'use strict'

  const SUPPORTED = ['zh-CN', 'en-US', 'zh-TW', 'ja-JP']
  const FALLBACK = 'zh-CN'
  const dictionaries = Object.create(null)
  let language = FALLBACK
  let ready = false
  let loading = null
  let requestId = 0

  function interpolate(value, params) {
    return String(value).replace(/\{([A-Za-z0-9_.-]+)\}/g, (match, name) => {
      if (!params || !Object.prototype.hasOwnProperty.call(params, name)) return match
      return String(params[name])
    })
  }

  function t(key, params) {
    const requested = dictionaries[language] || {}
    const fallback = dictionaries[FALLBACK] || {}
    const value = Object.prototype.hasOwnProperty.call(requested, key)
      ? requested[key]
      : fallback[key]
    if (value === undefined || value === null) return ''
    return interpolate(value, params)
  }

  function applyDom(rootNode) {
    if (!rootNode || typeof rootNode.querySelectorAll !== 'function') return
    const nodes = rootNode.querySelectorAll('[data-i18n]')
    Array.prototype.forEach.call(nodes, (node) => {
      node.textContent = t(node.getAttribute('data-i18n'))
    })
    const attrs = rootNode.querySelectorAll('[data-i18n-attr]')
    Array.prototype.forEach.call(attrs, (node) => {
      String(node.getAttribute('data-i18n-attr') || '').split(';').forEach((entry) => {
        const separator = entry.indexOf(':')
        if (separator <= 0) return
        const attr = entry.slice(0, separator)
        const key = entry.slice(separator + 1)
        node.setAttribute(attr, t(key))
      })
    })
    if (rootNode.documentElement) rootNode.documentElement.lang = language
  }

  async function loadLocale(next) {
    if (dictionaries[next]) return dictionaries[next]
    if (!root.fetch) return {}
    const response = await root.fetch(`locales/${encodeURIComponent(next)}.json`)
    if (!response || !response.ok) throw new Error(`locale_${next}_load_failed`)
    const dictionary = await response.json()
    dictionaries[next] = dictionary && typeof dictionary === 'object' ? dictionary : {}
    return dictionaries[next]
  }

  async function setLanguage(next) {
    const target = SUPPORTED.includes(next) ? next : FALLBACK
    const currentRequest = ++requestId
    language = target
    loading = (async () => {
      try {
        await loadLocale(FALLBACK)
        await loadLocale(target)
        if (currentRequest !== requestId) return language
        ready = true
      } catch (_) {
        if (!dictionaries[FALLBACK]) dictionaries[FALLBACK] = {}
        ready = true
      }
      if (currentRequest !== requestId) return language
      applyDom(root.document)
      if (typeof root.dispatchEvent === 'function') {
        root.dispatchEvent(new root.Event('languagechange'))
      }
      return language
    })()
    return loading
  }

  function init() {
    const select = root.document && root.document.querySelector('[data-setting="language"]')
    if (select) select.addEventListener('change', () => { void setLanguage(select.value) })
    const readSettings = root.pikpak && typeof root.pikpak.invoke === 'function'
      ? root.pikpak.invoke('settings', 'get').then(result => result && result.value && result.value.language).catch(() => null)
      : Promise.resolve(null)
    readSettings.then(value => {
      if (requestId) return
      return setLanguage(value || (select && select.value) || FALLBACK)
    })
  }

  root.PikPakI18n = Object.freeze({
    t,
    applyDom,
    setLanguage,
    getLanguage: () => language,
    isReady: () => ready,
    supported: SUPPORTED.slice()
  })

  if (root.document) {
    if (root.document.readyState === 'loading') root.document.addEventListener('DOMContentLoaded', init, { once: true })
    else init()
  }
})(window)
