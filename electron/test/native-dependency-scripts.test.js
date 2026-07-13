const test = require('node:test')
const assert = require('node:assert/strict')
const path = require('node:path')

const pkg = require(path.join('..', 'package.json'))

test('Electron dependency rebuild force-switches better-sqlite3 to the pinned runtime ABI', () => {
  assert.strictEqual(pkg.devDependencies['@electron/rebuild'], '4.0.4')
  assert.match(pkg.scripts['rebuild:electron-deps'], /electron-builder install-app-deps/)
  assert.match(pkg.scripts['rebuild:electron-deps'], /electron-rebuild -f -w better-sqlite3 -v 42\.5\.0/)
})
