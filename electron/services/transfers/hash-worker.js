'use strict'

const { parentPort, workerData } = require('node:worker_threads')
const { calculateUploadHashes } = require('./upload-hash')

try {
  parentPort.postMessage({ ok: true, value: calculateUploadHashes(workerData.filePath) })
} catch (error) {
  parentPort.postMessage({ ok: false, error: error && error.message ? error.message : 'upload hashing failed' })
}
