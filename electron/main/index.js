const { app, BrowserWindow, Menu, Notification, Tray, nativeImage, protocol, powerSaveBlocker, clipboard } = require('electron')
const path = require('node:path')
const fs = require('node:fs/promises')
const { registerIpc, disposeServices } = require('./ipc')
const { sanitizeErrorReason } = require('../services/api/pikpak-api-transport')
const { SettingsStore } = require('../services/persistence/settings-store')
const { createTransferPowerPolicy } = require('./transfer-power-policy')
const { registerMagnetProtocol } = require('./app-integrations')
const { IncomingIntentQueue, magnetFromArgv, normalizeMagnet } = require('../services/app/incoming-intent-queue')
const { torrentToMagnet } = require('../services/cloud/torrent-magnet')
const { createClipboardMagnetDetector } = require('./clipboard-magnet-detector')

protocol.registerSchemesAsPrivileged([{
  scheme: 'pikpak',
  privileges: {
    standard: true,
    secure: true,
    supportFetchAPI: true,
    corsEnabled: true,
    stream: true,
  },
}])

// Entry point for the PikPak Electron client. The window loads the Open Design
// login HTML while the preload exposes a narrow IPC bridge into Phase 1
// services.
let mainWindow = null
let tray = null
let shellSettings = null
const transferPowerPolicy = createTransferPowerPolicy({ powerSaveBlocker })
const incomingIntents = new IncomingIntentQueue()
const clipboardDetector = createClipboardMagnetDetector({ clipboard, onMagnet: (magnet) => { incomingIntents.add(magnet); showDesktopNotification({ title: 'PikPak', body: '检测到磁力链接，可创建云添加任务' }) } })
const singleInstance = typeof app.requestSingleInstanceLock === 'function' ? app.requestSingleInstanceLock() : true
if (!singleInstance) app.quit()
const enqueueIncoming = async (value) => {
  const magnet = normalizeMagnet(value)
  if (magnet) { incomingIntents.add(magnet); return true }
  if (typeof value === 'string' && /\.torrent$/i.test(value)) {
    try { incomingIntents.add(torrentToMagnet(await require('node:fs/promises').readFile(value))); return true } catch { showDesktopNotification({ title: 'PikPak', body: 'Torrent 文件无法处理' }); return false }
  }
  return false
}
void enqueueIncoming(magnetFromArgv(process.argv))
if (singleInstance && typeof app.on === 'function') {
  app.on('second-instance', (_event, argv) => { void enqueueIncoming(magnetFromArgv(argv)); showMainWindow() })
  app.on('open-url', (event, url) => { if (event && typeof event.preventDefault === 'function') event.preventDefault(); void enqueueIncoming(url); showMainWindow() })
  app.on('browser-window-focus', () => clipboardDetector.inspect())
}

function minimizeToTrayEnabled() {
  try {
    if (!shellSettings) shellSettings = new SettingsStore()
    return shellSettings.preferences().minimizeToTray !== false
  } catch {
    return true
  }
}

function createTray() {
  if (tray && !tray.isDestroyed()) return tray
  const iconPath = path.join(__dirname, '..', 'build', 'icon.ico')
  const icon = nativeImage.createFromPath(iconPath)
  tray = new Tray(icon.isEmpty() ? nativeImage.createEmpty() : icon)
  tray.setToolTip('PikPak')
  tray.setContextMenu(Menu.buildFromTemplate([
    { label: '显示 PikPak', click: () => showMainWindow() },
    { type: 'separator' },
    { label: '退出', click: () => app.quit() },
  ]))
  tray.on('click', () => showMainWindow())
  return tray
}

function showMainWindow() {
  if (!mainWindow || mainWindow.isDestroyed()) {
    mainWindow = createWindow()
  }
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.show()
    mainWindow.focus()
  }
}

function showDesktopNotification(message) {
  if (!message || typeof Notification !== 'function') return
  try {
    const notification = new Notification({
      title: String(message.title || 'PikPak').slice(0, 80),
      body: String(message.body || '').slice(0, 240),
    })
    notification.show()
  } catch {
    /* Notifications are best effort and must not affect transfer state. */
  }
}

function createWindow() {
  const win = new BrowserWindow({
    width: 1280,
    height: 800,
    minWidth: 960,
    minHeight: 640,
    backgroundColor: '#17181b', // oklch(21% 0.006 264) — matches the design tokens
    title: 'PikPak',
    webPreferences: {
      preload: path.join(__dirname, '..', 'preload', 'index.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  })
  mainWindow = win
  win.on('close', (event) => {
    if (!shutdownStarted && minimizeToTrayEnabled()) {
      event.preventDefault()
      win.hide()
    }
  })
  win.on('closed', () => { if (mainWindow === win) mainWindow = null })

  const pageArg = process.argv.find((arg) => arg.startsWith('--page='))
  const page = pageArg ? pageArg.slice('--page='.length) : 'login'
  win._pikpakSmokePage = page
  const smoke = process.argv.includes('--smoke')
  // Must be installed before loadURL, otherwise a failure during initial parse
  // or preload never reaches the tracker and the run reports success.
  if (smoke) installSmokeFailureTracker(win)
  win.loadURL(rendererUrl(`${page}.html`, smoke ? { smoke: '1' } : null))
  return win
}

function installSmokeFailureTracker(win) {
  const failures = []
  win._pikpakSmokeFailures = failures
  const record = (kind, detail) => {
    const safeDetail = sanitizeErrorReason(detail, 'renderer error')
    failures.push(`${kind}:${safeDetail}`)
    smokeLine(`SMOKE:error=${kind}:${safeDetail}`)
  }
  const recordFatal = (kind, detail) => {
    record(kind, detail)
    // A failed initial navigation or destroyed renderer never reaches
    // did-finish-load, so it needs to own smoke completion as well.
    finishSmoke(win)
  }
  win.webContents.on('console-message', (details) => {
    // Electron 42 supplies a typed event object. Only an `error` severity is a
    // smoke failure; warnings are diagnostic and must not flip the exit code.
    if (details && details.level === 'error') record('console', details.message)
  })
  win.webContents.on('did-fail-load', (_event, code, description) => {
    recordFatal('did-fail-load', `${code} ${description}`)
  })
  win.webContents.on('preload-error', (_event, preloadPath, error) => {
    recordFatal('preload-error', error && error.message ? error.message : String(error))
  })
  win.webContents.on('render-process-gone', (_event, details) => {
    recordFatal('render-process-gone', (details && details.reason) || 'unknown')
  })
}

function rendererUrl(file, query) {
  const base = `pikpak://app/${encodeURIComponent(file)}`
  if (!query) return base
  const search = new URLSearchParams(query).toString()
  return search ? `${base}?${search}` : base
}

function registerRendererProtocol() {
  const root = path.resolve(__dirname, '..', 'renderer')
  protocol.handle('pikpak', async (request) => {
    try {
      const url = new URL(request.url)
      const pathname = decodeURIComponent(url.pathname || '/login.html').replace(/^\/+/, '')
      const filePath = path.resolve(root, pathname || 'login.html')
      if (!filePath.startsWith(root + path.sep)) {
        return new Response('not found', { status: 404 })
      }
      const body = await fs.readFile(filePath)
      return new Response(body, {
        headers: {
          'Content-Type': mimeType(filePath),
          'Content-Security-Policy': [
            "default-src 'self'",
            "script-src 'self' 'unsafe-inline'",
            "style-src 'self' 'unsafe-inline'",
            "img-src 'self' data: https:",
            "connect-src 'self' https:",
            "font-src 'self' data:",
            "media-src 'self' https: blob:",
            "worker-src 'self' blob:",
          ].join('; '),
        },
      })
    } catch {
      return new Response('not found', { status: 404 })
    }
  })
}

function mimeType(filePath) {
  const ext = path.extname(filePath).toLowerCase()
  if (ext === '.html') return 'text/html; charset=utf-8'
  if (ext === '.js') return 'text/javascript; charset=utf-8'
  if (ext === '.css') return 'text/css; charset=utf-8'
  if (ext === '.svg') return 'image/svg+xml'
  if (ext === '.png') return 'image/png'
  if (ext === '.jpg' || ext === '.jpeg') return 'image/jpeg'
  if (ext === '.webp') return 'image/webp'
  return 'application/octet-stream'
}

// Smoke mode (--smoke): load the page, round-trip one IPC call through the
// preload bridge, report, and quit. Add --probe to also verify the Phase 1
// service registry without credentials, or --player-probe to render a local
// generated video frame through the player IPC path.
function runSmoke(win) {
  win.show()
  // Wait for the compositor to actually paint a frame, not just parse the
  // DOM, otherwise capturePage() can fail with UnknownVizError.
  win.webContents.on('did-finish-load', () => {
    setTimeout(() => {
      smokeProbe(win, {
        probeServices: process.argv.includes('--probe'),
        probePlayer: process.argv.includes('--player-probe'),
      }).catch((err) => {
        // A swallowed rejection here is what previously let a broken smoke run
        // exit zero. Record it instead.
        smokeFail(win, `probe:${err && err.message ? err.message : err}`)
        finishSmoke(win)
      })
    }, 600)
  })
}

function smokeFail(win, detail) {
  const safeDetail = sanitizeErrorReason(detail, 'smoke probe failed')
  const failures = (win && win._pikpakSmokeFailures) || []
  failures.push(safeDetail)
  if (win) win._pikpakSmokeFailures = failures
  smokeLine(`SMOKE:error=${safeDetail}`)
}

// Errors can still arrive after the probe body finishes, so settle briefly
// before freezing the verdict.
function finishSmoke(win, settleMs = 150) {
  if (!win || win._pikpakSmokeFinishScheduled) return
  win._pikpakSmokeFinishScheduled = true
  setTimeout(() => {
    const failures = (win && win._pikpakSmokeFailures) || []
    const code = failures.length ? 1 : 0
    if (code) smokeLine(`SMOKE:fail=${failures.length} renderer error(s)`)
    else smokeLine('SMOKE:ok')
    // app.quit() alone loses the code, so force it on will-quit. Registering
    // before quit keeps before-quit (disposeServices) in the sequence.
    app.once('will-quit', () => app.exit(code))
    app.quit()
  }, settleMs)
}

async function smokeProbe(win, options = {}) {
  try {
    const res = await win.webContents.executeJavaScript(
      "window.pikpak.invoke('smoke', 'ping')"
    )
    smokeLine(`SMOKE:ipc=${JSON.stringify(res)}`)
    if (options.probeServices) {
      // Probe the real service wiring without making a network request.
      // This proves AuthManager/TokenStore are live behind the router while
      // keeping live API validation as an explicit manual gate.
      const probe = await win.webContents.executeJavaScript(
        "window.pikpak.invoke('auth', 'status')"
      )
      smokeLine(`SMOKE:probe=${JSON.stringify(probe)}`)
      smokeLine(`SMOKE:sqlite=${JSON.stringify(probeSqliteRuntime())}`)
    }
    if (options.probePlayer) {
      const sample = makeSmokeVideo()
      if (sample) {
        const { pathToFileURL } = require('node:url')
        const playerProbe = await win.webContents.executeJavaScript(`
          (async () => {
            const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
            const safeInvoke = (...args) => {
              try {
                return Promise.resolve(window.pikpak.invoke(...args)).catch((err) => ({
                  ok: false,
                  reason: err && err.message ? err.message : String(err)
                }));
              } catch (err) {
                return Promise.resolve({
                  ok: false,
                  reason: err && err.message ? err.message : String(err)
                });
              }
            };
            const meta = {
              title: 'smoke-player.mp4',
              width: 160,
              height: 90,
              volume: 0,
            };
            let start = null;
            let sharedRequested = false;
            let sharedBuffer = null;
            if (typeof SharedArrayBuffer === 'function') {
              sharedBuffer = new SharedArrayBuffer(meta.width * meta.height * 4);
              const probe = await Promise.race([
                safeInvoke('player', 'probeSharedFrameBuffer', sharedBuffer),
                delay(1000).then(() => ({ ok: false, reason: 'shared probe timed out' }))
              ]);
              if (probe && probe.ok && probe.value && probe.value.supported) {
                sharedRequested = true;
                start = await Promise.race([
                  safeInvoke('player', 'start', ${JSON.stringify(pathToFileURL(sample).toString())}, {
                    ...meta,
                    sharedFrames: true,
                    frameBuffer: sharedBuffer
                  }),
                  delay(2500).then(() => ({ ok: false, reason: 'shared start timed out' }))
                ]);
                if (!start || !start.ok) sharedRequested = false;
              }
            }
            if (!start || !start.ok) {
              start = await safeInvoke('player', 'start', ${JSON.stringify(pathToFileURL(sample).toString())}, {
                ...meta,
                sharedFrames: false
              });
            }
            let frame = null;
            let pixels = null;
            let visible = false;
            for (let attempt = 0; attempt < 20; attempt += 1) {
              await delay(50);
              frame = await safeInvoke('player', 'renderFrame');
              const value = frame && frame.value;
              pixels = value && value.pixels;
              let bytes = value && value.shared && sharedBuffer instanceof SharedArrayBuffer ? new Uint8Array(sharedBuffer)
                : pixels instanceof Uint8Array ? pixels
                  : pixels instanceof ArrayBuffer ? new Uint8Array(pixels)
                    : pixels && pixels.type === 'Buffer' && Array.isArray(pixels.data) ? Uint8Array.from(pixels.data)
                      : Array.isArray(pixels) ? Uint8Array.from(pixels)
                        : new Uint8Array();
              for (let offset = 0; offset + 2 < bytes.length; offset += 4 * 17) {
                if (bytes[offset] + bytes[offset + 1] + bytes[offset + 2] > 48) {
                  visible = true;
                  break;
                }
              }
              if (visible) break;
            }
            await safeInvoke('player', 'stop');
            return {
              startOk: !!(start && start.ok),
              frameOk: !!(frame && frame.ok),
              shared: !!(frame && frame.value && frame.value.shared),
              sharedRequested,
              byteLength: frame && frame.value && frame.value.shared && sharedBuffer ? sharedBuffer.byteLength : (pixels && pixels.byteLength ? pixels.byteLength : (pixels && pixels.data ? pixels.data.length : 0)),
              visible
            };
          })()
        `)
        smokeLine(`SMOKE:player=${JSON.stringify(playerProbe)}`)
      } else {
        smokeLine('SMOKE:player=skipped ffmpeg unavailable')
      }
    }
    const fs = require('node:fs')
    const shot = path.join(smokeOutputDir(), `smoke-${win._pikpakSmokePage || 'login'}.png`)
    const img = await captureWhenReady(win)
    fs.mkdirSync(path.dirname(shot), { recursive: true })
    fs.writeFileSync(shot, img.toPNG())
    // The output path is local-only and need not be copied into terminal logs.
    smokeLine('SMOKE:shot=written')
  } catch (err) {
    smokeFail(win, `probe:${err && err.message ? err.message : err}`)
  } finally {
    finishSmoke(win)
  }
}

function smokeLine(line) {
  console.log(line)
  if (!process.env.PIKPAK_SMOKE_LOG) return
  try {
    const fs = require('node:fs')
    fs.mkdirSync(path.dirname(process.env.PIKPAK_SMOKE_LOG), { recursive: true })
    fs.appendFileSync(process.env.PIKPAK_SMOKE_LOG, `${line}\n`, 'utf8')
  } catch {
    /* Smoke logging must not change app behavior. */
  }
}

function probeSqliteRuntime() {
  const Database = require('better-sqlite3')
  const db = new Database(':memory:')
  try {
    const row = db.prepare('select 1 as value').get()
    if (!row || row.value !== 1) throw new Error('SQLite runtime query failed')
    return { ok: true, value: row.value }
  } finally {
    db.close()
  }
}

function smokeOutputDir() {
  if (process.env.PIKPAK_SMOKE_DIR) return process.env.PIKPAK_SMOKE_DIR
  if (app.isPackaged) return path.join(app.getPath('temp'), 'pikpak-electron-smoke')
  return path.join(__dirname, '..')
}

function makeSmokeVideo() {
  const { spawnSync } = require('node:child_process')
  const fs = require('node:fs')
  const os = require('node:os')
  const ffmpeg = spawnSync('ffmpeg', ['-version'], { encoding: 'utf8' })
  if (ffmpeg.status !== 0) return ''
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pikpak-player-smoke-'))
  const file = path.join(dir, 'sample.mp4')
  const out = spawnSync('ffmpeg', [
    '-y',
    '-v', 'error',
    '-f', 'lavfi',
    '-i', 'testsrc=size=160x90:rate=5',
    '-t', '1',
    '-pix_fmt', 'yuv420p',
    '-an',
    file,
  ], { encoding: 'utf8' })
  return out.status === 0 ? file : ''
}

// capturePage() can race the compositor and throw UnknownVizError before the
// first frame is produced. Retry briefly until a frame is available rather
// than relying on a single fixed delay.
async function captureWhenReady(win) {
  for (let i = 0; i < 20; i++) {
    try {
      return await win.webContents.capturePage()
    } catch {
      await new Promise((r) => setTimeout(r, 100))
    }
  }
  return win.webContents.capturePage()
}

app.whenReady().then(() => {
  Menu.setApplicationMenu(null)
  if (process.argv.includes('--live-phase2')) {
    require('../tools/live-phase2').execute()
    return
  }
  registerRendererProtocol()
  createTray()
  registerIpc({
    onNotification: showDesktopNotification,
    onTransferMessage: (message) => transferPowerPolicy.observe(message),
    consumeIncomingIntents: () => incomingIntents.drain(),
    applyRuntimePreference: (key, value) => {
      if (key === 'preventSleepDuringTransfer') transferPowerPolicy.setEnabled(value)
      if (key === 'magnetHandler') registerMagnetProtocol(app, value)
      if (key === 'clipboardMagnetDetect') clipboardDetector.setEnabled(value)
    },
  })
  const win = createWindow()
  if (process.argv.includes('--smoke')) runSmoke(win)

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow()
  })
})

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') app.quit()
})

let shutdownStarted = false
app.on('before-quit', (event) => {
  if (shutdownStarted) return
  event.preventDefault()
  shutdownStarted = true
  void disposeServices().finally(() => app.quit())
})
