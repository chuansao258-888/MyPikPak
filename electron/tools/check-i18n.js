const fs = require('node:fs')
const path = require('node:path')

const renderer = process.env.I18N_RENDERER_ROOT || path.join(__dirname, '..', 'renderer')
const localeDir = path.join(renderer, 'locales')
const locales = ['zh-CN', 'en-US', 'zh-TW', 'ja-JP']
const cjk = /[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]/

function stripComments(source, extension) {
  if (extension === '.html') return source.replace(/<!--[\s\S]*?-->/g, '')
  return source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/[^\r\n]*/g, '$1')
}

const errors = []
const localeData = Object.create(null)
for (const locale of locales) {
  const file = path.join(localeDir, `${locale}.json`)
  try {
    localeData[locale] = JSON.parse(fs.readFileSync(file, 'utf8'))
  } catch (error) {
    errors.push(`${file}: invalid JSON (${error.message})`)
  }
}
const expected = localeData[locales[0]] ? Object.keys(localeData[locales[0]]).sort() : []
for (const locale of locales.slice(1)) {
  const actual = localeData[locale] ? Object.keys(localeData[locale]).sort() : []
  const missing = expected.filter(key => !actual.includes(key))
  const extra = actual.filter(key => !expected.includes(key))
  if (missing.length || extra.length) errors.push(`${locale}: key parity mismatch missing=${missing.join(',')} extra=${extra.join(',')}`)
}

for (const entry of fs.readdirSync(renderer)) {
  if (!['index.html', 'login.html', 'start.html', 'settings.html', 'media-viewer.html', 'bridge.js', 'media-viewer.js'].includes(entry)) continue
  const file = path.join(renderer, entry)
  const source = stripComments(fs.readFileSync(file, 'utf8'), path.extname(entry))
  if (cjk.test(source)) errors.push(`${file}: hardcoded CJK remains`)
}

if (errors.length) {
  console.error(errors.join('\n'))
  process.exitCode = 1
} else {
  console.log(`i18n PASS: ${locales.length} locales, ${expected.length} keys, no renderer CJK literals`)
}
