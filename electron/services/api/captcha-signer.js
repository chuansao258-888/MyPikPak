'use strict'

// Port of src/api/CaptchaSigner.cpp. Produces the PikPak captcha sign:
//   "1." + 13-salt MD5 reduce over (clientId + clientVersion + packageName + deviceId + timestamp)
// Each step appends a salt then MD5-hexes the accumulator. This is the #1
// correctness gate for the migration: the Node output must match the C++
// golden vector byte-for-byte before any live request is attempted.

const { createHash } = require('node:crypto')

// Order and exact strings copied verbatim from CaptchaSigner.cpp.
const SALTS = [
  '9hu568ewOyLK',
  'C+EboQwRb5',
  'Zz+XSNbqXUoS9CM4bQCgu0Xqxm',
  'oCvALgM9/1YSHmKuWAm',
  '5A9v4YGBpllRRV72',
  'trlNnY2',
  'Nfppg5axIduxNlzT1raDBCRs',
  's8ouq1wBZo3mPHXCzUNU/nPx0RDnE',
  'iwO7aGMq84',
  'Rw/tr8BXmgJhFpKKxSDM+ZFiQl',
  'C3xWOx8awWOZvrMRsu790Hp5Gx/9IEZ',
  '+a5MIDd7gFWC',
  'B/l4W5BEX+ZcfE+P0lbvZXpVaRkE',
]

function md5hex(s) {
  return createHash('md5').update(s, 'utf8').digest('hex')
}

function sign(clientId, clientVersion, packageName, deviceId, timestamp) {
  let acc = clientId + clientVersion + packageName + deviceId + timestamp
  for (const salt of SALTS) {
    acc = md5hex(acc + salt)
  }
  return '1.' + acc
}

module.exports = { sign, SALTS }
