const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { DownloadJob, buildFailoverUrls } = require('../services/transfers/download-job')

function tempPath(name) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-download-'))
  return path.join(dir, name)
}

function response(status, body, headers = {}) {
  const lower = Object.fromEntries(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), v]))
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: { get: (name) => lower[String(name).toLowerCase()] || '' },
    body: typeof body === 'string' || Buffer.isBuffer(body) ? [Buffer.from(body)] : body,
  }
}

function runJob(job) {
  return new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })
}

function failJob(job) {
  return new Promise((resolve, reject) => {
    job.on('finished', () => reject(new Error('download unexpectedly finished')))
    job.on('failed', resolve)
    job.start()
  })
}

function openWith(overrides = {}) {
  return async (filePath, flags) => {
    const handle = await fs.promises.open(filePath, flags)
    return {
      write: overrides.write
        ? (buffer, offset, length, position) => overrides.write(handle, buffer, offset, length, position)
        : (...args) => handle.write(...args),
      stat: () => handle.stat(),
      close: overrides.close ? () => overrides.close(handle) : () => handle.close(),
    }
  }
}

async function waitUntil(predicate) {
  for (let index = 0; index < 100; index += 1) {
    if (predicate()) return
    await new Promise((resolve) => setTimeout(resolve, 2))
  }
  throw new Error('condition was not reached')
}

test('buildFailoverUrls expands PikPak CDN shards across backup domains', () => {
  const urls = buildFailoverUrls('https://dl-a10b-0859.mypikpak.com/path/file.bin?x=1')
  assert.strictEqual(urls[0].toString(), 'https://dl-a10b-0859.mypikpak.com/path/file.bin?x=1')
  assert.ok(urls.some((url) => url.hostname === 'dl-z01a-0027.pickpackapp.com'))
  assert.strictEqual(new Set(urls.map((url) => url.toString())).size, urls.length)
})

test('buildResumeRequest includes a Range header when a part file exists', () => {
  const dest = tempPath('movie.mkv')
  fs.writeFileSync(`${dest}.part`, 'abc')
  const job = new DownloadJob('f1', 'https://example.com/movie.mkv', dest)

  const req = job.buildResumeRequest()

  assert.strictEqual(req.headers.Range, 'bytes=3-')
  assert.strictEqual(req.headers.Accept, '*/*')
})

test('download writes the response to .part and finalizes the file', async () => {
  const dest = tempPath('movie.mkv')
  const calls = []
  const job = new DownloadJob('f1', 'https://example.com/movie.mkv', dest, {
    transport: async (url, opts) => {
      calls.push({ url, headers: opts.headers })
      return response(200, 'hello', { 'content-length': '5' })
    },
  })
  const progress = []
  const phases = []
  job.on('progress', (done, total) => progress.push([done, total]))
  job.on('phase', (phase) => phases.push(phase))

  const finalPath = await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(finalPath, dest)
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'hello')
  assert.strictEqual(fs.existsSync(`${dest}.part`), false)
  assert.deepStrictEqual(progress.at(-1), [5, 5])
  assert.strictEqual(calls.length, 1)
  assert.deepStrictEqual(phases, ['connecting', 'transferring'])
})

test('download accepts an Electron-compatible web response stream', async () => {
  const dest = tempPath('web-stream.bin')
  const chunks = [Buffer.from('he'), Buffer.from('llo')]
  const body = {
    getReader() {
      return {
        async read() {
          return chunks.length ? { done: false, value: chunks.shift() } : { done: true }
        },
        releaseLock() {},
      }
    },
  }
  const job = new DownloadJob('f1', 'https://example.com/web-stream.bin', dest, {
    transport: async () => response(200, body, { 'content-length': '5' }),
  })

  await runJob(job)

  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'hello')
})

test('download resets an existing part when a resumed request returns 200', async () => {
  const dest = tempPath('movie.mkv')
  fs.writeFileSync(`${dest}.part`, 'old')
  const job = new DownloadJob('f1', 'https://example.com/movie.mkv', dest, {
    transport: async (url, opts) => {
      assert.strictEqual(opts.headers.Range, 'bytes=3-')
      return response(200, 'new', { 'content-length': '3' })
    },
  })

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'new')
})

test('download retries the next CDN failover URL after a retryable server error', async () => {
  const dest = tempPath('movie.mkv')
  const seen = []
  const phases = []
  const job = new DownloadJob('f1', 'https://dl-a10b-0859.mypikpak.com/movie.mkv', dest, {
    transport: async (url) => {
      seen.push(new URL(url).hostname)
      if (seen.length === 1) return response(503, '')
      return response(200, 'ok', { 'content-length': '2' })
    },
  })
  job.on('phase', (phase) => phases.push(phase))

  await new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
    job.start()
  })

  assert.deepStrictEqual(seen.slice(0, 2), ['dl-a10b-0859.mypikpak.com', 'dl-a10b-0859.mypikpak.net'])
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'ok')
  assert.deepStrictEqual(phases, ['connecting', 'retrying', 'connecting', 'transferring'])
})

test('truncated known-length download keeps .part and never creates the final file', async () => {
  const dest = tempPath('truncated.bin')
  const job = new DownloadJob('f1', 'https://example.com/truncated.bin', dest, {
    transport: async () => response(200, 'abc', { 'content-length': '5' }),
  })

  const reason = await failJob(job)

  assert.match(reason, /incomplete/i)
  assert.strictEqual(fs.existsSync(dest), false)
  assert.strictEqual(fs.readFileSync(`${dest}.part`, 'utf8'), 'abc')
})

test('a failed partial download can resume on the same job and destination', async () => {
  const dest = tempPath('retry-part.bin')
  let attempts = 0
  const job = new DownloadJob('f1', 'https://example.com/retry-part.bin', dest, {
    transport: async (_url, options) => {
      attempts += 1
      if (attempts === 1) return response(200, 'abc', { 'content-length': '6' })
      assert.strictEqual(options.headers.Range, 'bytes=3-')
      return response(206, 'def', {
        'content-length': '3',
        'content-range': 'bytes 3-5/6',
      })
    },
  })

  await failJob(job)
  const finished = new Promise((resolve, reject) => {
    job.on('finished', resolve)
    job.on('failed', reject)
  })
  job.resume()
  await finished

  assert.strictEqual(attempts, 2)
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'abcdef')
})

test('finalization never deletes a destination created while the download was running', async () => {
  const dest = tempPath('collision.bin')
  const job = new DownloadJob('f1', 'https://example.com/collision.bin', dest, {
    transport: async () => response(200, 'cloud', { 'content-length': '5' }),
  })
  job.on('progress', (done) => {
    if (done === 5 && !fs.existsSync(dest)) fs.writeFileSync(dest, 'local')
  })

  const reason = await failJob(job)

  assert.match(reason, /destination already exists/i)
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'local')
  assert.strictEqual(fs.readFileSync(`${dest}.part`, 'utf8'), 'cloud')
})

test('206 resume validates Content-Range and appends exactly the missing bytes', async () => {
  const dest = tempPath('resume.bin')
  fs.writeFileSync(`${dest}.part`, 'abc')
  const requests = []
  const job = new DownloadJob('f1', 'https://example.com/resume.bin', dest, {
    transport: async (_url, options) => {
      requests.push(options)
      return response(206, 'def', {
        'content-length': '3',
        'content-range': 'bytes 3-5/6',
      })
    },
  })

  await runJob(job)

  assert.strictEqual(requests[0].headers.Range, 'bytes=3-')
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'abcdef')
})

test('416 finalizes only when the existing part already matches the advertised total', async () => {
  const dest = tempPath('complete-part.bin')
  fs.writeFileSync(`${dest}.part`, 'abcdef')
  const job = new DownloadJob('f1', 'https://example.com/complete-part.bin', dest, {
    transport: async () => response(416, '', { 'content-range': 'bytes */6' }),
  })

  await runJob(job)

  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'abcdef')
  assert.strictEqual(fs.existsSync(`${dest}.part`), false)
})

test('a CDN body interruption resumes on failover without duplicating bytes', async () => {
  const dest = tempPath('interrupted.bin')
  const seen = []
  const job = new DownloadJob('f1', 'https://dl-a10b-0859.mypikpak.com/interrupted.bin', dest, {
    transport: async (url, options) => {
      seen.push({ host: new URL(url).hostname, range: options.headers.Range || '' })
      if (seen.length === 1) {
        return response(200, (async function * () {
          yield Buffer.from('abc')
          throw new Error('connection reset')
        })(), { 'content-length': '6' })
      }
      return response(206, 'def', {
        'content-length': '3',
        'content-range': 'bytes 3-5/6',
      })
    },
  })

  await runJob(job)

  assert.deepStrictEqual(seen.slice(0, 2), [
    { host: 'dl-a10b-0859.mypikpak.com', range: '' },
    { host: 'dl-a10b-0859.mypikpak.net', range: 'bytes=3-' },
  ])
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'abcdef')
})

test('rapid pause then resume restarts after the aborted request settles', async () => {
  const dest = tempPath('pause-resume.bin')
  let calls = 0
  let firstStarted
  const started = new Promise((resolve) => { firstStarted = resolve })
  const job = new DownloadJob('f1', 'https://example.com/pause-resume.bin', dest, {
    transport: async (_url, options) => {
      calls += 1
      if (calls === 1) {
        firstStarted()
        return new Promise((_resolve, reject) => {
          options.signal.addEventListener('abort', () => {
            const error = new Error('aborted')
            error.name = 'AbortError'
            reject(error)
          }, { once: true })
        })
      }
      return response(200, 'ok', { 'content-length': '2' })
    },
  })

  const finished = runJob(job)
  await started
  job.pause()
  job.resume()
  await finished

  assert.strictEqual(calls, 2)
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'ok')
})

test('download retries partial FileHandle writes and advances progress only after the full chunk', async () => {
  const dest = tempPath('partial-write.bin')
  const progress = []
  let writes = 0
  const job = new DownloadJob('f1', 'https://example.com/partial-write.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      write: async (handle, buffer, offset, length, position) => {
        writes += 1
        return handle.write(buffer, offset, Math.min(2, length), position)
      },
    }),
  })
  job.on('progress', (done, total) => progress.push([done, total]))

  await runJob(job)

  assert.ok(writes >= 3)
  assert.deepStrictEqual(progress, [[0, 5], [5, 5]])
  assert.strictEqual(fs.readFileSync(dest, 'utf8'), 'hello')
})

test('download rejects a zero-byte FileHandle write and preserves an unfinalized part', async () => {
  const dest = tempPath('zero-write.bin')
  let closed = false
  const job = new DownloadJob('f1', 'https://example.com/zero-write.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      write: async () => ({ bytesWritten: 0 }),
      close: async (handle) => { closed = true; await handle.close() },
    }),
  })

  const reason = await failJob(job)

  assert.match(reason, /zero bytes/i)
  assert.strictEqual(closed, true)
  assert.strictEqual(fs.existsSync(dest), false)
  assert.strictEqual(fs.statSync(`${dest}.part`).size, job.bytesDone())
})

test('download write rejection closes the FileHandle and never renames the part', async () => {
  const dest = tempPath('write-rejection.bin')
  let closed = false
  const job = new DownloadJob('f1', 'https://example.com/write-rejection.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      write: async () => { throw new Error('disk write rejected') },
      close: async (handle) => { closed = true; await handle.close() },
    }),
  })

  const reason = await failJob(job)

  assert.match(reason, /disk write rejected/i)
  assert.strictEqual(closed, true)
  assert.strictEqual(fs.existsSync(dest), false)
})

test('pause during an in-flight write waits for persistence, closes, and keeps done aligned to the part', async () => {
  const dest = tempPath('pause-write.bin')
  let releaseWrite
  let writeStarted
  const started = new Promise((resolve) => { writeStarted = resolve })
  const job = new DownloadJob('f1', 'https://example.com/pause-write.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      write: async (handle, buffer, offset, length, position) => {
        writeStarted()
        await new Promise((resolve) => { releaseWrite = resolve })
        return handle.write(buffer, offset, length, position)
      },
    }),
  })
  const paused = new Promise((resolve) => job.on('paused', resolve))
  job.start()
  await started

  job.pause()
  releaseWrite()
  await paused

  assert.strictEqual(fs.statSync(`${dest}.part`).size, 5)
  assert.strictEqual(job.bytesDone(), 5)
  assert.strictEqual(fs.existsSync(dest), false)
})

test('cancel during an in-flight write closes after the write and never finalizes', async () => {
  const dest = tempPath('cancel-write.bin')
  let releaseWrite
  let writeStarted
  const started = new Promise((resolve) => { writeStarted = resolve })
  const job = new DownloadJob('f1', 'https://example.com/cancel-write.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      write: async (handle, buffer, offset, length, position) => {
        writeStarted()
        await new Promise((resolve) => { releaseWrite = resolve })
        return handle.write(buffer, offset, length, position)
      },
    }),
  })
  job.start()
  await started

  job.cancel()
  releaseWrite()
  await waitUntil(() => !job.running)

  assert.strictEqual(fs.statSync(`${dest}.part`).size, 5)
  assert.strictEqual(job.bytesDone(), 5)
  assert.strictEqual(fs.existsSync(dest), false)
})

test('download close failure preserves the part and blocks rename', async () => {
  const dest = tempPath('close-failure.bin')
  const job = new DownloadJob('f1', 'https://example.com/close-failure.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      close: async (handle) => { await handle.close(); throw new Error('close rejected') },
    }),
  })

  const reason = await failJob(job)

  assert.match(reason, /close rejected/i)
  assert.strictEqual(fs.existsSync(dest), false)
  assert.strictEqual(fs.readFileSync(`${dest}.part`, 'utf8'), 'hello')
})

test('download validates the part, closes it, and only then renames', async () => {
  const dest = tempPath('rename-order.bin')
  const order = []
  const job = new DownloadJob('f1', 'https://example.com/rename-order.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: async (filePath, flags) => {
      const handle = await fs.promises.open(filePath, flags)
      return {
        write: (...args) => handle.write(...args),
        stat: async () => { order.push('stat'); return handle.stat() },
        close: async () => { order.push('close'); await handle.close() },
      }
    },
    renameFile: (from, to) => { order.push('rename'); fs.renameSync(from, to) },
  })

  await runJob(job)

  assert.deepStrictEqual(order.slice(-3), ['stat', 'close', 'rename'])
})

test('pause during final part validation closes the handle and preserves the part', async () => {
  const dest = tempPath('pause-final-stat.bin')
  let releaseStat
  let statStarted
  let finished = false
  const started = new Promise((resolve) => { statStarted = resolve })
  const job = new DownloadJob('f1', 'https://example.com/pause-final-stat.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: async (filePath, flags) => {
      const handle = await fs.promises.open(filePath, flags)
      return {
        write: (...args) => handle.write(...args),
        stat: async () => {
          statStarted()
          await new Promise((resolve) => { releaseStat = resolve })
          return handle.stat()
        },
        close: () => handle.close(),
      }
    },
  })
  job.on('finished', () => { finished = true })
  job.start()
  await started

  job.pause()
  releaseStat()
  await waitUntil(() => !job.running)

  assert.strictEqual(finished, false)
  assert.strictEqual(fs.existsSync(dest), false)
  assert.strictEqual(fs.readFileSync(`${dest}.part`, 'utf8'), 'hello')
})

test('cancel during final handle close preserves the part and never renames', async () => {
  const dest = tempPath('cancel-final-close.bin')
  let releaseClose
  let closeStarted
  const started = new Promise((resolve) => { closeStarted = resolve })
  const job = new DownloadJob('f1', 'https://example.com/cancel-final-close.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      close: async (handle) => {
        closeStarted()
        await new Promise((resolve) => { releaseClose = resolve })
        await handle.close()
      },
    }),
  })
  job.start()
  await started

  job.cancel()
  releaseClose()
  await waitUntil(() => !job.running)

  assert.strictEqual(fs.existsSync(dest), false)
  assert.strictEqual(fs.readFileSync(`${dest}.part`, 'utf8'), 'hello')
})

test('a rejected close retains the handle for one final cleanup attempt', async () => {
  const dest = tempPath('close-retry.bin')
  let closeCalls = 0
  const job = new DownloadJob('f1', 'https://example.com/close-retry.bin', dest, {
    transport: async () => response(200, 'hello', { 'content-length': '5' }),
    openFile: openWith({
      close: async (handle) => {
        closeCalls += 1
        if (closeCalls === 1) throw new Error('first close rejected')
        await handle.close()
      },
    }),
  })

  const reason = await failJob(job)

  assert.match(reason, /first close rejected/i)
  assert.strictEqual(closeCalls, 2)
  assert.strictEqual(fs.existsSync(dest), false)
  assert.strictEqual(fs.readFileSync(`${dest}.part`, 'utf8'), 'hello')
})
