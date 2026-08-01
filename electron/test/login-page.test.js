const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')

test('login page routes provider buttons to OAuth instead of password submit', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'login.html'), 'utf8')
  // Google, Facebook, and Apple buttons bind to the generic provider-login
  // handler with constrained method keys; provider ids stay in Main.
  assert.match(html, /doProviderLogin\(document\.getElementById\('gLogin'\), 'google'/)
  assert.match(html, /doProviderLogin\(document\.getElementById\('facebookLogin'\), 'facebook'/)
  assert.match(html, /doProviderLogin\(document\.getElementById\('appleLogin'\), 'apple'/)
  assert.doesNotMatch(html, /'google\.com'|'facebook\.v2\.com'|'apple\.com'/)
  assert.match(html, /id="facebookLogin"/)
  assert.match(html, /id="appleLogin"/)
  // The provider-login handler calls the preload bridge, not the password submit.
  assert.match(html, /window\.pikpak\.loginWithProvider\(methodKey\)/)
  // Provider buttons must not fall back to the password submit handler.
  assert.doesNotMatch(html, /gLogin['"]\)\.addEventListener\('click', function\(\)\{ doLogin/)
  assert.doesNotMatch(html, /facebookLogin['"]\)\.addEventListener\('click', function\(\)\{ doLogin/)
  assert.doesNotMatch(html, /appleLogin['"]\)\.addEventListener\('click', function\(\)\{ doLogin/)
  // QR is present, WeChat is not.
  assert.match(html, /id="qrLogin"/)
  assert.match(html, /invoke\('auth', 'startQrLogin'\)/)
  assert.match(html, /invoke\('auth', 'pollQrLogin'/)
  assert.match(html, /invoke\('auth', 'cancelQrLogin'/)
  assert.match(html, /qrInterval = Math\.max\(1, Number\(res\.value\.interval/)
  assert.doesNotMatch(html, /qrInterval \+ 1/)
  assert.match(html, /qrAttemptId/)
  assert.doesNotMatch(html, /qrDeviceCode|value\.deviceCode/)
  assert.doesNotMatch(html, /id="wechatLogin"|>微信</)
})

test('password login accepts phone, email, or username and only rejects empty password locally', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'login.html'), 'utf8')
  assert.match(html, /<input type="text" id="email"/)
  assert.match(html, /id="email"[\s\S]*data-i18n/)
  assert.doesNotMatch(html, /pwd\.value\.length\s*<\s*6|密码至少 6 位/)
  assert.doesNotMatch(html, /localStorage[^\n]*(pwd|password)|sessionStorage[^\n]*(pwd|password)/i)
})

test('login page resumes a persisted local session before asking for credentials', () => {
  const html = fs.readFileSync(path.join(__dirname, '..', 'renderer', 'login.html'), 'utf8')
  assert.match(html, /async function resumeSavedSession\(\)/)
  assert.match(html, /invoke\('auth', 'status'\)/)
  assert.match(html, /value && value\.canResume/)
  assert.match(html, /window\.location\.href = 'index\.html'/)
  assert.match(html, /new URLSearchParams\(window\.location\.search\)\.get\('smoke'\) === '1'/)
})
