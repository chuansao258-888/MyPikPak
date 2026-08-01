const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const { execFileSync } = require('node:child_process')
const vm = require('node:vm')
const test = require('node:test')

const root = path.join(__dirname, '..')
const renderer = path.join(root, 'renderer')
const locales = ['zh-CN', 'en-US', 'zh-TW', 'ja-JP']

function loadI18n(fixtures, failLocale = '') {
  const listeners = {}
  const document = {
    readyState: 'complete',
    documentElement: {},
    querySelector: () => null,
    querySelectorAll: () => [],
    addEventListener: (name, handler) => { listeners[name] = handler },
    dispatchEvent: () => true
  }
  const sandbox = {
    window: null,
    document,
    Event: class Event { constructor(type) { this.type = type } },
    fetch: async (url) => {
      const locale = String(url).split('/').pop().replace(/\.json$/, '')
      if (locale === failLocale) throw new Error('fixture_load_failed')
      return { ok: true, json: async () => fixtures[locale] || {} }
    }
  }
  sandbox.window = sandbox
  vm.runInNewContext(fs.readFileSync(path.join(renderer, 'i18n.js'), 'utf8'), sandbox, { filename: 'i18n.js' })
  return sandbox.window.PikPakI18n
}

test('PHASE-08 checker and all locale key sets pass', () => {
  const output = execFileSync(process.execPath, [path.join(root, 'tools', 'check-i18n.js')], { encoding: 'utf8' })
  assert.match(output, /i18n PASS: 4 locales, \d+ keys/)
  const sets = locales.map(locale => Object.keys(JSON.parse(fs.readFileSync(path.join(renderer, 'locales', `${locale}.json`), 'utf8'))).sort())
  for (const set of sets.slice(1)) assert.deepEqual(set, sets[0])
})

test('t falls back to zh-CN, interpolates values, and never returns a missing key', async () => {
  const fixtures = {
    'zh-CN': { greeting: '你好，{name}', fallbackOnly: '仅简体中文' },
    'en-US': { greeting: 'Hello, {name}' },
    'zh-TW': { greeting: '你好，{name}' },
    'ja-JP': { greeting: 'こんにちは、{name}' }
  }
  const i18n = loadI18n(fixtures)
  await i18n.setLanguage('en-US')
  assert.equal(i18n.t('greeting', { name: '<Ada>' }), 'Hello, <Ada>')
  assert.equal(i18n.t('fallbackOnly'), '仅简体中文')
  assert.equal(i18n.t('missing.key'), '')
  await i18n.setLanguage('not-a-locale')
  assert.equal(i18n.getLanguage(), 'zh-CN')
})

test('a failed non-fallback locale still becomes ready with the fallback dictionary', async () => {
  const i18n = loadI18n({ 'zh-CN': { label: '标签' } }, 'en-US')
  await i18n.setLanguage('en-US')
  assert.equal(i18n.isReady(), true)
  assert.equal(i18n.t('label'), '标签')
})

test('applyDom updates text and multiple attributes without navigation', async () => {
  const fixtures = { 'zh-CN': { label: '标签', title: '标题' }, 'en-US': { label: 'Label', title: 'Title' } }
  const i18n = loadI18n(fixtures)
  await i18n.setLanguage('en-US')
  const textNode = { attrs: { 'data-i18n': 'label' }, getAttribute(name) { return this.attrs[name] }, setAttribute() {}, textContent: '' }
  const attrNode = {
    attrs: { 'data-i18n-attr': 'title:title;aria-label:title' },
    setAttribute(name, value) { this.attrs[name] = value },
    getAttribute(name) { return this.attrs[name] }
  }
  const rootNode = {
    querySelectorAll(selector) { return selector === '[data-i18n]' ? [textNode] : [attrNode] },
    documentElement: {}
  }
  i18n.applyDom(rootNode)
  assert.equal(textNode.textContent, 'Label')
  assert.equal(attrNode.attrs.title, 'Title')
  assert.equal(attrNode.attrs['aria-label'], 'Title')
})

test('all five pages load i18n before page behavior and renderer has no CJK outside comments', () => {
  for (const page of ['index.html', 'login.html', 'start.html', 'settings.html', 'media-viewer.html']) {
    const source = fs.readFileSync(path.join(renderer, page), 'utf8')
    assert.match(source, /<script src="i18n\.js"><\/script>/)
  }
  for (const entry of ['index.html', 'login.html', 'start.html', 'settings.html', 'media-viewer.html', 'bridge.js', 'media-viewer.js']) {
    const source = fs.readFileSync(path.join(renderer, entry), 'utf8')
      .replace(/<!--[\s\S]*?-->/g, '')
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/(^|\s)\/\/[^\r\n]*/g, '$1')
    assert.doesNotMatch(source, /[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]/, entry)
  }
})

test('HTML parser-sensitive title and option nodes carry i18n directly', () => {
  for (const name of ['index.html', 'login.html', 'start.html', 'settings.html', 'media-viewer.html']) {
    const html = fs.readFileSync(path.join(renderer, name), 'utf8')
    assert.doesNotMatch(html, /<(?:title|option)[^>]*>\s*<span\s+data-i18n=/i, name)
    assert.match(html, /<title[^>]*data-i18n=/i, name)
  }
  const settings = fs.readFileSync(path.join(renderer, 'settings.html'), 'utf8')
  assert.match(settings, /<option[^>]*data-i18n=/i)
})

test('bridge waits for locale readiness and redraws dynamic labels after languagechange', () => {
  const bridge = fs.readFileSync(path.join(renderer, 'bridge.js'), 'utf8')
  assert.match(bridge, /PikPakI18n\.isReady\(\)/)
  assert.match(bridge, /addEventListener\('languagechange',[\s\S]*setMode\(state\.mode\)/)
  const viewer = fs.readFileSync(path.join(renderer, 'media-viewer.js'), 'utf8')
  assert.match(viewer, /PikPakI18n\.isReady\(\)/)
  assert.match(viewer, /addEventListener\('languagechange',[\s\S]*renderFilmstrip\(\)/)
  const i18nSource = fs.readFileSync(path.join(renderer, 'i18n.js'), 'utf8')
  assert.match(i18nSource, /root\.dispatchEvent\(new root\.Event\('languagechange'\)\)/)
  assert.doesNotMatch(i18nSource, /document\.dispatchEvent\(new root\.Event\('languagechange'\)\)/)
})

test('bridge i18n fallback is scoped inside its IIFE and cannot be invoked as an object', () => {
  const bridge = fs.readFileSync(path.join(renderer, 'bridge.js'), 'utf8')
  assert.doesNotMatch(bridge, /^const __i18nRuntime[\s\S]*\n\n\(function \(\) \{/)
  assert.match(bridge, /'use strict';\s*\(function \(\) \{\s*const __i18nRuntime/)
})

test('checker catches locale parity and hardcoded CJK mutations', () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-i18n-'))
  try {
    fs.cpSync(renderer, temp, { recursive: true })
    const checker = path.join(root, 'tools', 'check-i18n.js')
    const run = () => execFileSync(process.execPath, [checker], { env: { ...process.env, I18N_RENDERER_ROOT: temp }, encoding: 'utf8' })
    run()
    const enPath = path.join(temp, 'locales', 'en-US.json')
    const en = JSON.parse(fs.readFileSync(enPath, 'utf8'))
    delete en[Object.keys(en)[0]]
    fs.writeFileSync(enPath, JSON.stringify(en))
    assert.throws(run, /key parity mismatch/)
    fs.cpSync(path.join(renderer, 'locales', 'en-US.json'), enPath)
    const startPath = path.join(temp, 'start.html')
    fs.appendFileSync(startPath, '<span>checker mutation 中文</span>')
    assert.throws(run, /hardcoded CJK remains/)
  } finally {
    fs.rmSync(temp, { recursive: true, force: true })
  }
})
