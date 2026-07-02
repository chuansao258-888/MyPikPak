const test = require('node:test')
const assert = require('node:assert')
const { sign } = require('../services/api/captcha-signer')

// Ported verbatim from tests/test_captcha_sign.cpp. This is the migration's
// #1 correctness gate: the Node signer must reproduce the C++ golden vector
// byte-for-byte. If this fails, every live PikPak request fails the captcha.

test('golden vector matches the C++ signer byte-for-byte', () => {
  // salt order/strings + accumulator construction copied from CaptchaSigner.cpp
  assert.strictEqual(
    sign(
      'YNxGb9QS2hGV9uK1PjJRYgYGQ',
      '0.0.1',
      'mypikpak.com',
      'wdi10.abcdef0123456789abcdef0123456789',
      '1700000000000'
    ),
    '1.e042659def522639c5d347210f3bb8ca'
  )
})

test('result is always prefixed with "1."', () => {
  assert.ok(sign('a', 'b', 'c', 'd', '1').startsWith('1.'))
})

test('output is 34 chars: "1." + 32 hex', () => {
  const out = sign('a', 'b', 'c', 'd', '1')
  assert.strictEqual(out.length, 34)
  assert.match(out.slice(2), /^[0-9a-f]{32}$/)
})

test('empty inputs still produce a deterministic, well-formed sign', () => {
  const out = sign('', '', '', '', '')
  assert.strictEqual(out.slice(2).length, 32)
  assert.match(out.slice(2), /^[0-9a-f]{32}$/)
})
