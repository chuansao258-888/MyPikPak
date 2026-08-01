const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')

// Regression guards: the renderer must actually invoke the service routes that
// were previously renderer-unwired. Static checks (no DOM) so they run under
// plain node --test alongside the rest of the suite. Whitespace around commas
// is tolerated via \s* so both 'invoke('a','b')' and 'invoke('a', 'b')' match.

function read(file) {
  return fs.readFileSync(path.join(__dirname, '..', 'renderer', file), 'utf8')
}

function readRepo(...parts) {
  return fs.readFileSync(path.join(__dirname, '..', ...parts), 'utf8')
}

function primaryNavigation(html) {
  const zh = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'renderer', 'locales', 'zh-CN.json'), 'utf8'))
  const match = html.match(/<nav class="primary-nav"[\s\S]*?<\/nav>/)
  assert.ok(match, 'primary navigation is missing')
  return Array.from(match[0].matchAll(/<(button|a)[^>]*data-nav="([^"]+)"[^>]*>([\s\S]*?)<\/\1>/g)).map((entry) => ({
    mode: entry[2],
    label: entry[3].replace(/<[^>]+>/g, '').trim() || ((entry[3].match(/data-i18n="([^"]+)"/) || [])[1] && zh[(entry[3].match(/data-i18n="([^"]+)"/) || [])[1]]) || '',
  }))
}

test('workspace and Settings share the exact reviewed seven-item navigation contract', () => {
  const expected = [
    { mode: 'files', label: '全部文件' },
    { mode: 'recent', label: '最近添加' },
    { mode: 'trash', label: '回收站' },
    { mode: 'shares', label: '我的分享' },
    { mode: 'downloads', label: 'PC 上的下载' },
    { mode: 'history', label: '播放历史' },
    { mode: 'starred', label: '已加星标' },
  ]
  assert.deepStrictEqual(primaryNavigation(read('index.html')), expected)
  assert.deepStrictEqual(primaryNavigation(read('settings.html')), expected)
  assert.match(read('settings.html'), /class="nav-item active"[\s\S]*data-i18n="[^"]+"/)
  assert.match(read('index.html'), /@media \(max-width:1180px\)[\s\S]*\.app\{grid-template-columns:64px 1fr\}/)
  assert.match(read('settings.html'), /@media \(max-width:1180px\)[\s\S]*\.app\{grid-template-columns:64px 1fr\}/)
})

test('startup routing, real collections, history, and secondary transfer tabs are wired', () => {
  const html = read('index.html')
  const settings = read('settings.html')
  const js = read('bridge.js')
  const contentStart = html.indexOf('<div class="content" id="content">')
  const contentEnd = html.indexOf('</section>', contentStart)
  const collectionPanel = html.indexOf('id="panel-collection"')
  assert.match(js, /PRIMARY_MODES = new Set\(\['files', 'recent', 'trash', 'shares', 'downloads', 'history', 'starred'\]\)/)
  assert.match(js, /const params = new URLSearchParams\(window\.location\.search\)[\s\S]*const queryMode = params\.get\('mode'\)/)
  assert.match(js, /invoke\('search', mode, 100, offset\)/)
  assert.match(js, /invoke\('history', 'list'\)/)
  assert.match(js, /invoke\('history', 'clear'\)/)
  assert.ok(contentStart >= 0 && collectionPanel > contentStart && collectionPanel < contentEnd,
    'recent/starred collection panel must be owned by the main content region')
  assert.match(html, /data-transfer-tab="downloads"/)
  assert.match(html, /data-transfer-tab="uploads"/)
  assert.match(html, /data-transfer-tab="offline"/)
  assert.doesNotMatch(html, /data-nav="tasks"|data-nav="transfers"/)
  for (const mode of ['files', 'recent', 'trash', 'shares', 'downloads', 'history', 'starred']) {
    assert.match(settings, new RegExp(`<option value="${mode}"[^>]*data-i18n=`))
  }
  assert.doesNotMatch(settings, /option value="(?:tasks|last)"|playHistoryClearedAt/)
  assert.doesNotMatch(html, /design-demo-script|const NAVPANEL=|let FILES=\{/)
})

test('starred DTOs render the same accessible filled accent marker across file surfaces', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  assert.match(js, /aria-label="\$\{__i18nRuntime\.t\("[^"]+"\)\}" title="\$\{__i18nRuntime\.t\("[^"]+"\)\}"/)
  assert.match(js, /function patchStarredInMemory\(fileId, starred\)/)
  assert.match(js, /state\.collectionFiles = state\.collectionFiles\.filter/)
  assert.match(html, /\.tile \.star \.icon,\.list-row \.star-i\{fill:currentColor;stroke:currentColor\}/)
  assert.match(html, /\.list-row \.star-i\{color:var\(--accent\)\}/)
})

test('bridge.js invokes the dedicated search service for cloud-wide search', () => {
  const js = read('bridge.js')
  assert.match(js, /invoke\('search',\s*'query'/)
  assert.match(js, /invoke\('search',\s*'status'/)
  assert.match(js, /invoke\('search',\s*'rebuild'/)
  assert.match(js, /invoke\('search',\s*'cancel'/)
  assert.match(js, /state\.searchResults/)
  assert.match(js, /searchRequestGeneration/)
  assert.match(js, /searchPageInFlight/)
})

test('bridge.js invokes client.refreshMedias on player error', () => {
  const js = read('bridge.js')
  assert.match(js, /invoke\('client',\s*'refreshMedias'/)
})

test('index.html sidebar account quota remains the only capacity display', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  assert.match(html, /id="sidebarStorageText"/)
  assert.match(html, /id="sidebarStorageStatus"/)
  assert.match(html, /id="sidebarStorageBar"/)
  assert.match(html, /class="storage-icon"/)
  assert.doesNotMatch(html, /quota-chip|topQuotaText|topQuotaBar/)
  assert.doesNotMatch(js, /topQuotaText|topQuotaBar/)
  assert.match(html, /id="sidebarVipPill"/)
  assert.match(html, /id="sidebarVipExpiry"/)
  assert.doesNotMatch(html, /id="ring-bar"/)
  assert.doesNotMatch(js, /#ring-bar/)
  assert.doesNotMatch(html, /2\.8 TB/)
  assert.doesNotMatch(html, /6&nbsp;TB/)
  assert.doesNotMatch(html, /剩余 3\.2 TB/)
  assert.match(js, /function loadAccountSummary\(\)/)
  assert.match(js, /invoke\('client',\s*'loadAccountInfo'\)/)
  assert.match(js, /function updateAccountSummary\(info\)/)
  assert.match(js, /loadAccountSummary\(\)/)
})

test('settings.html loads real account info via loadAccountInfo', () => {
  const html = read('settings.html')
  assert.match(html, /checked\('client',\s*'loadAccountInfo'/)
  assert.match(html, /id="storageText"/)
  assert.match(html, /id="storageBar"/)
  assert.match(html, /class="storage-icon"/)
  assert.match(html, /id="vipExpiry"/)
  assert.match(html, /id="accountName"/)
  assert.match(html, /id="accountEmail"/)
  assert.match(html, /id="accountNameValue"/)
  assert.match(html, /id="accountEmailValue"/)
  assert.match(html, /id="sidebarUserName"/)
  assert.match(html, /var displayName = v\.name \|\| v\.email \|\| v\.phoneNumber/)
  assert.match(html, /while\(n >= 1024 && i < units\.length - 1\)/)
  assert.match(html, /function storageRatio\(used, total\)/)
  assert.match(html, /storageStatus\.textContent = [\s\S]*PikPakI18n\.t/)
  assert.match(html, /storageBar\.style\.width = \(ratio \* 100\) \+ '%'/)
  assert.doesNotMatch(html, /id="storageRing"/)
  assert.doesNotMatch(html, /stroke-dashoffset="119\.4"/)
  assert.match(html, /new Date\(value\)/)
  assert.doesNotMatch(html, />林先生</)
  assert.doesNotMatch(html, /lin\.dev@gmail\.com/)
  assert.doesNotMatch(html, /2026-12-31/)
  assert.doesNotMatch(html, />2\.8 \/ 6 TB</)
  assert.doesNotMatch(html, />VIP 已开通</)
  assert.doesNotMatch(html, /n\/1e12/)
  assert.doesNotMatch(html, /n\/1e9/)
  assert.doesNotMatch(html, /n\/1e6/)
  assert.doesNotMatch(html, /n\/1e3/)
})

test('settings.html logout calls auth.logout before navigating', () => {
  const html = read('settings.html')
  assert.match(html, /invoke\('auth',\s*'logout'/)
})

test('settings.html persists preferences and settings actions through IPC', () => {
  const html = read('settings.html')
  assert.match(html, /checked\('settings',\s*'get'\)/)
  assert.match(html, /checked\('settings',\s*'set',\s*key,\s*value\)/)
  assert.match(html, /checked\('settings',\s*'chooseDownloadDirectory'\)/)
  assert.match(html, /checked\('settings',\s*'clearCache'\)/)
  assert.match(html, /checked\('settings',\s*'openOfficialPage',\s*page\)/)
  assert.match(html, /data-setting="theme"/)
  assert.match(html, /data-setting="downloadConcurrency"/)
  assert.match(html, /data-setting="defaultQuality"/)
  assert.match(html, /data-setting="notifyDownloadComplete"/)
  assert.match(html, /data-setting="notifyCloudFail"/)
  assert.doesNotMatch(html, /data-setting="(?:autoSync|syncWifiOnly|hideSharedFilenames|encryptOfflineTasks)"/)
  assert.match(html, /id="downloadPathText"/)
  assert.match(html, /id="cacheMeter"/)
  assert.match(html, /id="versionText"/)
  assert.match(html, /data-official-page="billing"/)
  assert.match(html, /data-official-page="account"/)
  assert.match(html, /data-official-page="security"/)
  assert.match(html, /data-official-page="devices"/)
  assert.match(html, /data-official-page="userAgreement"/)
  assert.match(html, /data-official-page="privacyPolicy"/)
  assert.doesNotMatch(html, /id="renewBtn"[^>]*data-unavailable/)
  assert.doesNotMatch(html, /id="changeEmailBtn"[^>]*data-unavailable/)
  assert.doesNotMatch(html, /id="changePasswordBtn"[^>]*data-unavailable/)
  assert.doesNotMatch(html, /id="devicesBtn"[^>]*data-unavailable/)
  assert.match(html, /data-unavailable/)
})

test('unimplemented download throttling settings are visibly unavailable', () => {
  const html = read('settings.html')
  assert.match(html, /data-setting="downloadSpeedLimit" disabled aria-disabled="true"/)
  assert.match(html, /data-setting="downloadLimitOnWifiOnly" disabled aria-disabled="true"/)
  assert.match(html, /data-setting="downloadSpeedLimit"[\s\S]*data-i18n/)
  assert.match(html, /data-setting="downloadLimitOnWifiOnly"[\s\S]*data-i18n/)
})

test('transfer renderer subscribes before snapshot and updates keyed rows from deltas', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  const projectionScript = html.indexOf('transfer-projection.js')
  const domScript = html.indexOf('transfer-dom-state.js')
  const bridgeScript = html.indexOf('bridge.js')
  const subscribe = js.indexOf('window.pikpak.onTransferMessage')
  const synchronize = js.indexOf('transferProjection.synchronize()', subscribe)

  assert.ok(projectionScript >= 0 && domScript > projectionScript && bridgeScript > domScript)
  assert.ok(subscribe >= 0 && synchronize > subscribe, 'delta subscription must precede the initial snapshot')
  assert.match(js, /createTransferProjection\(/)
  assert.match(js, /reconcileTransferHtml\(surface\.rows, transfers/)
  assert.match(js, /isVisible: transferSurfaceVisible/)
  assert.doesNotMatch(js, /onTransfersChanged|pikpak:transfers-changed/)
  assert.doesNotMatch(js, /state\.transfers\s*=\s*\(snapshots/)
})

test('offline transfer tab stays outside local transfer DOM visibility', () => {
  const js = read('bridge.js')
  assert.match(js, /function localTransferSurfaceVisible\(\)[\s\S]*state\.mode === 'downloads' && state\.transferTab !== 'offline'/)
  assert.match(js, /function transferSurfaceVisible\(\)[\s\S]*localTransferSurfaceVisible\(\) \|\| state\.transferFloatOpen/)
  assert.match(js, /onRender: \(\) => \{\s*if \(localTransferSurfaceVisible\(\)\) renderTransfers\(\)\s*else if \(state\.transferFloatOpen\) renderTransferFloat\(\)/)
  assert.match(js, /state\.transferTab = button\.dataset\.transferTab[\s\S]*else if \(!transferProjection \|\| !transferProjection\.render\(\)\) renderTransfers\(\)/)
})

test('settings service routes have renderer IPC entry points', () => {
  const html = read('settings.html')
  for (const method of ['get', 'set', 'chooseDownloadDirectory', 'clearCache', 'openOfficialPage']) {
    assert.match(html, new RegExp(`checked\\('settings',\\s*'${method}'`))
  }
})

test('smoke login load is marked so saved-session redirect stays disabled', () => {
  const js = readRepo('main', 'index.js')
  assert.match(js, /const smoke = process\.argv\.includes\('--smoke'\)/)
  assert.match(js, /rendererUrl\(`\$\{page\}\.html`, smoke \? \{ smoke: '1' \} : null\)/)
})

test('the smoke failure tracker is installed before the page starts loading', () => {
  const js = readRepo('main', 'index.js')
  const install = js.indexOf('installSmokeFailureTracker(win)')
  const load = js.indexOf('win.loadURL(')
  assert.ok(install > 0 && load > 0, 'both the tracker install and loadURL must exist')
  // A tracker installed after loadURL misses parse-time and preload failures.
  assert.ok(install < load, 'installSmokeFailureTracker must run before loadURL')
})

test('smoke treats only the Electron error severity as a failure so warnings do not fail a run', () => {
  const js = readRepo('main', 'index.js')
  assert.match(js, /details\.level === 'error'/)
  assert.doesNotMatch(js, /level >= 2/)
})

test('smoke records renderer failures instead of silently swallowing them', () => {
  const js = readRepo('main', 'index.js')
  for (const event of ['did-fail-load', 'preload-error', 'render-process-gone']) {
    assert.match(js, new RegExp(`'${event}'`))
  }
  assert.match(js, /const recordFatal = \(kind, detail\) => \{[\s\S]*finishSmoke\(win\)/)
  assert.match(js, /if \(!win \|\| win\._pikpakSmokeFinishScheduled\) return/)
  // The old `.catch(() => {})` is what let a broken run exit zero.
  assert.doesNotMatch(js, /\.catch\(\(\) => \{\}\), 600\)/)
  // app.quit() alone drops the code, so the verdict is forced on will-quit.
  assert.match(js, /app\.once\('will-quit', \(\) => app\.exit\(code\)\)/)
})

test('smoke diagnostics redact error details and do not log the local screenshot path', () => {
  const js = readRepo('main', 'index.js')
  assert.match(js, /sanitizeErrorReason\(detail, 'renderer error'\)/)
  assert.match(js, /SMOKE:shot=written/)
  assert.doesNotMatch(js, /SMOKE:shot=\$\{shot\}/)
})


test('bridge.js invokes player.available at startup', () => {
  const js = read('bridge.js')
  assert.match(js, /invoke\('player',\s*'available'/)
})

test('bridge.js invokes player.snapshot at startup', () => {
  const js = read('bridge.js')
  assert.match(js, /invoke\('player',\s*'snapshot'/)
})

test('workspace has a global transfer floating bar', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  const helper = read('transfer-center-state.js')
  assert.match(html, /id="transferFloatChip"/)
  assert.match(html, /id="transferFloat"/)
  assert.match(html, /class="transfer-float"/)
  assert.match(html, /data-transfer-float-tab="cloud"/)
  assert.match(html, /data-transfer-float-tab="upload"/)
  assert.match(html, /data-transfer-float-tab="completed"/)
  assert.match(html, /id="tfDownCount"/)
  assert.match(html, /id="tfUpCount"/)
  assert.match(html, /id="tfDoneCount"/)
  assert.match(html, /\.transfer-float-chip\{[^}]*width:64px;height:64px[^}]*background:var\(--surface-2\)/)
  assert.match(html, /\.transfer-float\{[^}]*width:min\(680px,calc\(100vw - 24px\)\)[^}]*height:min\(520px,calc\(100vh - 24px\)\)[^}]*background:var\(--surface\)/)
  assert.match(html, /\.tf-tabs\{[^}]*background:var\(--surface-2\)/)
  assert.match(html, /\.tf-tab\.active\{[^}]*background:var\(--accent-soft\)[^}]*color:var\(--accent-hi\)/)
  assert.match(html, /id="transferFloatChipCount"[\s\S]*i-transfer/)
  assert.match(html, /id="transferFloatRefresh"[\s\S]*i-refresh/)
  assert.match(html, /id="transferFloatDelete"[\s\S]*i-trash/)
  assert.match(html, /id="transferFloatCollapse"[\s\S]*i-chev-down/)
  assert.ok(html.indexOf('transfer-center-state.js') < html.indexOf('bridge.js'))
  assert.match(js, /transferFloatOpen: false/)
  assert.match(js, /transferFloatTab: 'cloud'/)
  assert.match(js, /buildTransferCenterModel\(state\.tasks, state\.transfers\)/)
  assert.match(js, /visibleTransferRows\(rows, state\.transferFloatLimits\[tab\]\)/)
  assert.match(js, /nextTransferRowLimit\(state\.transferFloatLimits\[tab\], count\)/)
  assert.match(js, /function renderTransferFloat\(\)/)
  assert.match(js, /tf-empty-art/)
  assert.match(js, /transferFloatChip\.onclick = \(\) =>/)
  assert.match(js, /button\.dataset\.transferFloatTab/)
  assert.match(js, /invoke\('cloud', 'listActiveTasks'\)/)
  assert.match(js, /setTimeout\([\s\S]*10000\)/)
  assert.match(js, /if \(state\.taskRefreshInFlight\)[\s\S]*state\.taskRefreshPendingFull = true/)
  assert.match(js, /mergeActiveCloudSnapshot\(state\.tasks, tasks\)/)
  assert.match(js, /invalidateActiveTaskRefresh\(\)/)
  assert.match(js, /invoke\('cloud', 'clearTasks'\)[\s\S]*invoke\('transfers', 'clearFinished'\)/)
  assert.match(js, /function refreshSelectedTransferFloatTab\(\)[\s\S]*tab === 'upload'[\s\S]*loadTransfers\(\)[\s\S]*tab === 'completed'[\s\S]*Promise\.all\(\[refreshCloudTasks\('full',[\s\S]*loadTransfers\(\)/)
  assert.match(js, /transferFloatRefresh\.onclick = \(\) => \{ void refreshSelectedTransferFloatTab\(\) \}/)
  assert.match(js, /更多失败任务|__i18nRuntime\.t/)
  assert.match(js, /__i18nRuntime\.t/)
  assert.doesNotMatch(`${html}\n${js}`, /Cloud Download|No Cloud Download Task|No Upload Task|Transfer Complete|Delete All/)
  assert.doesNotMatch(helper, /window\.location|window\.pikpak/)
  const transferCss = html.slice(html.indexOf('/* global transfer float */'), html.indexOf('.share-tabs'))
  const cloudCss = html.slice(html.indexOf('.cloud-dialog{'), html.indexOf('/* player overlay'))
  assert.doesNotMatch(transferCss, /background:#fff|color:#171a21|#f4f5f8|#e0e9ff/)
  assert.doesNotMatch(cloudCss, /background:#fff|color:#20242c|background:#f4f5f7/)
  const cloudDialogHtml = html.slice(html.indexOf('id="dlg-cloud-download"'), html.indexOf('id="dlg-move"'))
  assert.match(cloudDialogHtml, /id="cloudClose"[\s\S]*<svg[\s\S]*#i-x/)
  assert.doesNotMatch(cloudDialogHtml, />×<|>⌄</)
  assert.match(transferCss, /\.tf-close:focus-visible/)
  assert.match(cloudCss, /\.cloud-x:focus-visible,[\s\S]*\.cloud-submit:focus-visible/)
  assert.doesNotMatch(js, /t\.size|class="tf-tail"/)
})

test('full and floating transfer views share every public transfer state label', () => {
  const js = read('bridge.js')
  for (const state of ['running', 'paused', 'finished', 'failed', 'canceled']) {
    assert.match(js, new RegExp(`stateName === '${state}'`))
  }
  assert.match(js, /transferFloatRowHtml[\s\S]*transferStateMeta\(item\.state\)/)
  assert.match(js, /function transferRowHtml\(t\)[\s\S]*transferStateMeta\(t\.state\)/)
  assert.match(js, /\['queued', 'running', 'paused'\]\.includes\(t\.state\)/)
})

test('failed transfers expose retry through the existing resume IPC', () => {
  const js = read('bridge.js')
  assert.match(js, /\['running', 'paused', 'failed'\]\.includes\(t\.state\)/)
  assert.match(js, /t\.state === 'failed' \? __i18nRuntime\.t/)
  assert.match(js, /item\.state === 'running' \? 'pause' : 'resume'/)
})

test('local transfer controls avoid page busy and resynchronize the projection', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  const handler = js.slice(js.indexOf('function ensureLocalTransferSurface'), js.indexOf('function renderTransfers'))
  assert.match(html, /<script src="transfer-control\.js"><\/script>[\s\S]*<script src="bridge\.js"><\/script>/)
  assert.match(js, /createTransferControlRunner\(\{[\s\S]*transferProjection\.synchronize\(\)/)
  assert.match(handler, /transferControlRunner\.run\(method, item\.id, message\)/)
  // Cancel still routes through the control runner; it is now gated on a confirm.
  assert.match(handler, /transferControlRunner\.run\('cancel', id, __i18nRuntime\.t/)
  assert.doesNotMatch(handler, /setBusy/)
  assert.match(js, /transferControlRunner\.isPending\(t\.id\)/)
  assert.match(js, /disabled aria-busy="true"/)
  assert.match(js, /transferControlRunner\.hasPending\(\)/)
  assert.match(js, /状态刷新失败|__i18nRuntime\.t/)
})

test('transfer record deletion reports a completed mutation even when its refresh fails', () => {
  const js = read('bridge.js')
  const fn = js.slice(js.indexOf('async function removeTransferRecord'), js.indexOf('function renderTransfers'))
  assert.match(fn, /const res = await invoke\('transfers', 'remove', id, \{ deleteLocalFile \}\)/)
  assert.match(fn, /try \{[\s\S]*transferProjection\.synchronize\(\)[\s\S]*\} catch \(err\) \{[\s\S]*__i18nRuntime\.t/)
  assert.match(fn, /toast\(message, !value\.localFileError\)/)
})

test('workspace download uses the PikPakClient string URL contract', () => {
  const js = read('bridge.js')
  assert.match(js, /const directUrl = typeof resolved === 'string' \? resolved : resolved\.url/)
  assert.match(js, /invoke\('transfers', 'downloadUrl', file\.id, file\.name, directUrl\)/)
  assert.doesNotMatch(js, /downloadUrl', file\.id, file\.name, resolved\.url/)
})

test('media files open in a dedicated viewer window', () => {
  const bridge = read('bridge.js')
  const preload = readRepo('preload', 'index.js')
  const ipc = readRepo('main', 'ipc.js')
  assert.match(preload, /openMediaViewer:\s*\(file,\s*playlist\)\s*=>\s*ipcRenderer\.invoke\('pikpak:open-media-viewer',\s*file,\s*playlist\)/)
  assert.match(preload, /resizeMediaViewer:\s*\(size\)\s*=>\s*ipcRenderer\.invoke\('pikpak:resize-media-viewer'/)
  assert.match(preload, /loadCloudSubtitle:\s*\(subtitleFileId,\s*subtitleName,\s*expectedMediaFileId\)/)
  assert.match(preload, /ipcRenderer\.invoke\('pikpak:load-cloud-subtitle',\s*subtitleFileId,\s*subtitleName,\s*expectedMediaFileId\)/)
  assert.match(ipc, /ipcMain\.handle\('pikpak:open-media-viewer'/)
  assert.match(ipc, /openMediaViewer\([\s\S]{0,180}BrowserWindow\.fromWebContents\(event\.sender\),[\s\S]{0,80}file,[\s\S]{0,80}playlist,/)
  assert.match(ipc, /ipcMain\.handle\('pikpak:resize-media-viewer'/)
  assert.match(ipc, /ipcMain\.handle\('pikpak:load-cloud-subtitle'/)
  assert.match(bridge, /function isImage\(file\)/)
  assert.match(bridge, /function isVideo\(file\)/)
  assert.match(bridge, /function openMediaWindow\(file\)/)
  assert.match(bridge, /if \(isImage\(file\) \|\| isVideo\(file\)\) \{\s*openMediaWindow\(file\)/)
  assert.match(bridge, /const mediaItems = \(state\.mode === 'files' \? filteredFiles\(\) : activeList\(\)\)/)
  assert.match(bridge, /openMediaViewer\(file,\s*mediaItems\)/)
})

test('media viewer resolves images and videos from PikPak APIs', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  assert.match(html, /id="imageView"/)
  assert.match(html, /id="videoCanvas"/)
  assert.match(html, /id="imageMoreBtn"/)
  assert.match(html, /id="qualitySelect"/)
  assert.match(html, /id="prevMediaBtn"/)
  assert.match(html, /id="nextMediaBtn"/)
  assert.match(html, /id="filmstrip"/)
  assert.match(html, /id="thumbTrack"/)
  assert.match(html, /player-canvas\.js/)
  assert.match(js, /invoke\('client',\s*'resolveFileUrl',\s*media\.id\)/)
  assert.match(js, /invoke\('client',\s*'getMedias',\s*media\.id\)/)
  assert.match(js, /if \(options\.length\) return options/)
  assert.match(js, /invoke\('player',\s*'start'/)
  assert.match(js, /invoke\('player',\s*'renderFrame'/)
  assert.match(js, /invoke\('player',\s*'stop'/)
  assert.match(js, /window\.pikpak\.onPlayerEvent\(handlePlayerEvent\)/)
  assert.match(js, /async function showImage\(isCurrent\)/)
  assert.match(js, /async function showVideo\(isCurrent\)/)
})

test('media viewer supports previous next navigation and thumbnails', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  assert.match(html, /\.filmstrip\{/)
  assert.match(html, /\.thumb-item/)
  assert.match(html, /\.nav-arrow/)
  assert.match(html, /\.nav-arrow\{[^}]*display:flex[^}]*align-items:center[^}]*justify-content:center/)
  assert.match(html, /id="prevMediaIcon"/)
  assert.match(html, /id="nextMediaIcon"/)
  assert.match(html, /id="thumbPrevIcon"/)
  assert.match(html, /id="thumbNextIcon"/)
  assert.match(html, /<script src="request-state\.js"><\/script>/)
  assert.match(js, /function initializeGallery\(payload\)/)
  assert.match(js, /function renderFilmstrip\(\)/)
  assert.match(js, /data-gallery-index/)
  assert.match(js, /function updateGalleryButtons\(\)/)
  assert.match(js, /async function goMedia\(delta\)/)
  assert.match(js, /function openGalleryIndex\(index\)/)
  assert.match(js, /runMediaSwitch\(async \(\{ ticket, isCurrent \}\) =>/)
  assert.match(js, /if \(!isCurrent\(\)\) return/)
  assert.match(js, /runMediaSwitch\.isCurrent\(context\.ticket\)/)
  assert.match(js, /scheduleVideoFrame\(context\)/)
  assert.match(js, /restartCurrentVideo\(\{\}, context\)/)
  assert.match(js, /createImageResourceCache\(\{[\s\S]*limit:\s*IMAGE_RESOURCE_CACHE_LIMIT/)
  assert.match(js, /const resource = await imageResources\.load\(fileId/)
  assert.match(js, /function preloadAdjacentImages\(\)/)
  assert.match(js, /for \(const delta of \[-1, 1\]\)/)
  assert.match(js, /function activateImageResource\(resource\)/)
  assert.match(js, /image = resource\.preloader/)
  assert.match(js, /imageResources\.clear\(\)/)
  assert.doesNotMatch(js, /async function resolveImageUrl\(\)/)
  assert.doesNotMatch(js, /image\.src = resource\.url/)
  assert.doesNotMatch(js, /state\.loadId/)
  assert.match(js, /\$\('#prevMediaBtn'\)\.onclick = \(\) => goMedia\(-1\)/)
  assert.match(js, /\$\('#nextMediaBtn'\)\.onclick = \(\) => goMedia\(1\)/)
})

test('image viewer supports mouse zoom and panning', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  assert.match(html, /\.image-scroll\.can-pan\{cursor:grab/)
  assert.match(html, /\.image-scroll\.dragging\{cursor:grabbing/)
  assert.match(html, /\.stage\{[^}]*bottom:var\(--preview-bar-height\)[^}]*background:#000/)
  assert.match(html, /\.image\{[^}]*position:absolute[^}]*z-index:1/)
  assert.match(html, /\.image\.fit\{[^}]*width:100%[^}]*height:100%[^}]*object-fit:contain/)
  assert.match(html, /\.image\.zoomed\{[^}]*position:relative/)
  assert.match(js, /function zoomImageAt\(factor,\s*clientX,\s*clientY\)/)
  assert.match(js, /function setViewerMode\(mediaType\)/)
  assert.match(js, /viewer\.classList\.toggle\('image-active'/)
  assert.doesNotMatch(js, /resizeWindowToMedia/)
  assert.doesNotMatch(js, /resizeWindowToImage/)
  assert.match(js, /imageScroll\.onwheel = handleImageWheel/)
  assert.match(js, /event\.deltaY < 0 \? 1\.15 : 1 \/ 1\.15/)
  assert.match(js, /imageScroll\.onpointerdown = beginImagePan/)
  assert.match(js, /event\.target\.closest\('button,input,select,\[role="button"\],\[data-interactive\]'\)/)
  assert.match(js, /imageScroll\.scrollLeft = drag\.scrollLeft - \(event\.clientX - drag\.startX\)/)
  assert.match(js, /imageScroll\.ondblclick = \(event\) =>/)
})

test('file surfaces use keyed reconciliation, delegated events, and lazy thumbnails', () => {
  const html = readRepo('renderer', 'index.html')
  const js = readRepo('renderer', 'bridge.js')
  assert.match(html, /<script src="file-dom-state\.js"><\/script>/)
  assert.match(html, /\.list-row\{[^}]*content-visibility:auto/)
  assert.match(js, /reconcileFileNodes\(surface\.items, list/)
  assert.match(js, /function bindFileSurfaceEvents\(area\)/)
  assert.match(js, /surface\.itemsById\.get\(row\.dataset\.fileId\)/)
  assert.match(js, /loading="lazy" decoding="async"/)
  assert.match(js, /area\.addEventListener\('error',[\s\S]*fileThumbnail[\s\S]*releaseFileThumbnail\(thumbnail, window\.URL\)[\s\S]*true\)/)
  assert.match(js, /uniqueNewFiles\(\[\], \(page\.files \|\| \[\]\)\.map\(normalizeFile\)\)/)
  assert.match(js, /disconnectFileSurfaceObserver\(surface\)/)
  assert.match(js, /releaseFileThumbnail\(thumbnail, window\.URL\)/)
  assert.doesNotMatch(js, /function bindFileRows\(area, list\)/)
  assert.doesNotMatch(js, /const file = list\.find\(\(f\) => f\.id === el\.dataset\.fileId\)/)
  assert.doesNotMatch(js, /area\.innerHTML = state\.layout === 'grid'/)
})

test('image wheel queues one frame and does not read layout after writing image size', () => {
  const js = readRepo('renderer', 'media-viewer.js')
  assert.match(js, /imageWheelZoom\.queue\(/)
  assert.match(js, /createWheelZoomScheduler\(/)
  assert.doesNotMatch(js, /const after = image\.getBoundingClientRect\(\)/)
  assert.match(js, /imageWheelZoom\.cancel\(\)/)
})

test('media viewer cloud subtitle picker, centered filmstrip and SVG controls are wired', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  assert.match(html, /id="subtitleCloudBtn"[^>]*>[\s\S]*data-i18n=/)
  assert.doesNotMatch(html, /subtitleCloudBtn" disabled|暂不可用/)
  for (const id of ['cloudSubtitlePicker', 'cloudSubtitleBack', 'cloudSubtitleList', 'cloudSubtitleMore', 'cloudSubtitleCancel']) {
    assert.match(html, new RegExp(`id="${id}"`))
  }
  assert.match(js, /window\.pikpak\.loadCloudSubtitle\(entry\.id,\s*entry\.name,\s*context\.fileId\)/)
  assert.match(js, /CLOUD_PICKER_MAX_PAGES\s*=\s*100/)
  assert.match(js, /CLOUD_PICKER_MAX_ROWS\s*=\s*10000/)
  assert.match(js, /aria-current/)
  assert.match(js, /scrollIntoView\(\{\s*inline:\s*'center',\s*block:\s*'nearest',\s*behavior:\s*'auto'\s*\}\)/)
  assert.match(html, /\.thumb-scroll::before,.thumb-scroll::after/)
  for (const glyph of ['♧', '⋮', '☷', '▶', '↻', '⛶']) assert.doesNotMatch(html, new RegExp(glyph))
  for (const id of ['pinBtn', 'imageMoreBtn', 'videoSettingsBtn', 'centerPlayBtn', 'imageRotateBtn', 'imageFullBtn']) {
    assert.match(html, new RegExp(`id="${id}"[^>]*>[\\s\\S]{0,400}<svg`))
  }
})

test('media viewer action icons and fullscreen filmstrip transaction stay wired', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  for (const id of ['playBtn', 'settingsBtn', 'fullBtn']) {
    const match = html.match(new RegExp(`<button[^>]*id="${id}"[^>]*>[\\s\\S]*?<\\/button>`))
    assert.ok(match, `${id} is missing`)
    assert.match(match[0], /class="[^"]*player-action-icon/)
    assert.match(match[0], /aria-label="[^"]+"|data-i18n-attr="[^"]+/)
    assert.match(match[0], /<svg[^>]*aria-hidden="true"/)
    const visibleText = match[0].replace(/<svg[\s\S]*?<\/svg>/, '').replace(/<[^>]+>/g, '').trim()
    assert.strictEqual(visibleText, '', `${id} must not retain a visible text label`)
  }
  assert.match(html, /id="playStateIcon"/)
  assert.match(html, /id="videoFullscreenIcon"/)
  assert.match(html, /id="imageFullscreenIcon"/)
  assert.match(js, /function nextFullscreenFilmstripState\(/)
  assert.match(js, /function setFilmstripOpen\(/)
  assert.match(js, /function syncFullscreenUi\(/)
  assert.match(js, /document\.addEventListener\('fullscreenchange', syncFullscreenUi\)/)
  assert.match(js, /if \(document\.fullscreenElement\) return/)
  assert.doesNotMatch(js, /\$\('#playBtn'\)\.textContent/)
  assert.match(js, /\$\('#videoCanvas'\)\.onclick = toggleVideo/)
})

test('global theme tokens and enlarged collapse targets stay wired across renderer pages', () => {
  const theme = read('theme.css')
  const services = readRepo('services', 'index.js')
  const settingsStore = readRepo('services', 'persistence', 'settings-store.js')
  const index = read('index.html')
  const settings = read('settings.html')
  const login = read('login.html')
  const start = read('start.html')
  const media = read('media-viewer.html')

  for (const html of [index, settings, login, start, media]) {
    assert.match(html, /<link rel="stylesheet" href="theme\.css"\s*\/?>/)
  }
  assert.match(theme, /color-scheme:\s*dark/)
  assert.match(theme, /@media\s*\(prefers-color-scheme:\s*light\)/)
  assert.match(theme, /color-scheme:\s*light/)
  assert.match(services, /electron\.nativeTheme\.themeSource = themeSource/)
  assert.match(services, /applyRuntimePreference\('theme', initialPreferences\.theme\)/)
  assert.match(settingsStore, /theme:\s*new Set\(\['dark', 'light', 'system'\]\)/)
  assert.doesNotMatch(settings, /body\[data-theme="light"\]|function applyTheme\(/)
  assert.match(index, /\.crumb-collapse\{[^}]*height:40px[^}]*min-width:52px/)
  assert.match(media, /\.preview-counter\{[^}]*top:-40px[^}]*height:40px[^}]*min-width:96px/)
  assert.match(media, /\.popup\{[^}]*background:var\(--surface-2\)[^}]*color:var\(--fg\)/)
})

test('media filmstrip stays black and keeps the complete counter above video controls', () => {
  const html = read('media-viewer.html')
  const filmstrip = html.match(/\.filmstrip\{([^}]*)\}/)
  const bottom = html.match(/\.bottom\{([^}]*)\}/)
  const top = html.match(/\.top\{([^}]*)\}/)
  const popup = html.match(/\.popup\{([^}]*)\}/)

  assert.ok(filmstrip && bottom && top && popup)
  assert.match(filmstrip[1], /z-index:18/)
  assert.match(filmstrip[1], /background:#000/)
  assert.match(filmstrip[1], /color:#fff/)
  assert.doesNotMatch(filmstrip[1], /var\(--(?:surface|fg|border|accent)/)
  assert.match(bottom[1], /z-index:15/)
  assert.match(top[1], /z-index:20/)
  assert.match(popup[1], /z-index:25/)
  assert.match(html, /\.thumb-nav\{[^}]*color:rgba\(255,255,255,/)
  assert.match(html, /\.preview-counter\{[^}]*width:96px[^}]*min-width:96px/)
})

test('media preview counter is one shared borderless glass full-button target', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  const style = html.match(/\.preview-counter\{([^}]*)\}/)

  assert.ok(style, 'preview counter style is present')
  assert.match(style[1], /display:flex/)
  assert.match(style[1], /width:96px/)
  assert.match(style[1], /height:40px/)
  assert.match(style[1], /border:0/)
  assert.match(style[1], /background:rgba\(0,0,0,/)
  assert.match(style[1], /-webkit-backdrop-filter:blur\(/)
  assert.match(style[1], /(?:^|;)backdrop-filter:blur\(/)
  assert.match(style[1], /box-shadow:none/)
  assert.match(style[1], /color:#fff/)
  assert.doesNotMatch(style[1], /var\(--(?:surface|fg|border|accent)/)
  assert.match(html, /\.preview-counter:after\{[^}]*pointer-events:none/)
  assert.match(html, /\.viewer\.preview-counter-hidden \.preview-counter\{[^}]*opacity:0[^}]*visibility:hidden[^}]*pointer-events:none/)
  assert.match(html, /<button[^>]*id="mediaCounter"[^>]*type="button"[^>]*>1 \/ 1<\/button>/)
  assert.strictEqual((html.match(/id="mediaCounter"/g) || []).length, 1)
  assert.doesNotMatch(html, /\.(?:image|video)-active [^{]*\.preview-counter/)
  assert.strictEqual((js.match(/mediaCounter\.onclick\s*=/g) || []).length, 1)
  assert.match(js, /createIdleVisibilityController\(\{[\s\S]*delay:\s*3000/)
  assert.match(js, /document\.addEventListener\('pointermove', showPreviewCounter\)/)
  assert.match(js, /document\.addEventListener\('focusin', showPreviewCounter\)/)
  assert.match(js, /document\.addEventListener\('wheel', showPreviewCounter/)
  assert.match(js, /previewCounterVisibility\.dispose\(\)/)
})

test('breadcrumb collapse keeps its full target without a persistent box', () => {
  const html = read('index.html')
  const style = html.match(/\.crumb-collapse\{([^}]*)\}/)

  assert.ok(style, 'breadcrumb collapse style is present')
  assert.match(style[1], /height:40px/)
  assert.match(style[1], /min-width:52px/)
  assert.match(style[1], /border:0/)
  assert.match(style[1], /background:transparent/)
  assert.match(style[1], /box-shadow:none/)
  assert.match(html, /\.crumb-collapse:focus-visible\{[^}]*outline:2px solid var\(--accent\)[^}]*box-shadow:none/)
})

test('desktop windows do not expose Electron default application menus', () => {
  const main = readRepo('main', 'index.js')
  assert.match(main, /const \{ app, BrowserWindow, Menu, Notification, Tray, nativeImage, protocol(?:, powerSaveBlocker)?(?:, clipboard)? \} = require\('electron'\)/)
  assert.match(main, /Menu\.setApplicationMenu\(null\)/)
})

test('orderly application shutdown disposes Main-owned services', () => {
  const main = readRepo('main', 'index.js')
  const ipc = readRepo('main', 'ipc.js')
  assert.match(main, /app\.on\('before-quit',[\s\S]*disposeServices\(\)/)
  const disposer = ipc.match(/function disposeServices\(\) \{[\s\S]*?\n\}/)
  assert.ok(disposer)
  assert.doesNotMatch(disposer[0], /services\s*=\s*null/)
})

test('media viewer follows the official overlay layout and keeps controls interactive', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  assert.match(html, /--preview-bar-height:88px/)
  assert.match(html, /\.stage\{[^}]*position:absolute[^}]*bottom:var\(--preview-bar-height\)[^}]*overflow:hidden/)
  assert.match(html, /\.nav-arrow\{[^}]*top:50%[^}]*transform:translateY\(-50%\)[^}]*width:56px[^}]*height:56px[^}]*border-radius:50%/)
  assert.doesNotMatch(html, /top:calc\(50%[^}]*preview-bar-height/)
  assert.match(html, /\.filmstrip\{[^}]*height:var\(--preview-bar-height\)[^}]*background:#000/)
  assert.match(html, /\.thumb-item\{[^}]*width:84px[^}]*height:84px/)
  assert.match(html, /\.preview-counter\{[^}]*top:-40px[^}]*height:40px/)
  assert.match(html, /\.bottom\{[^}]*bottom:var\(--preview-bar-height\)[^}]*background:linear-gradient/)
  assert.match(html, /\.viewer\.video-active \.bottom\{display:flex\}/)
  assert.match(html, /id="centerPlayBtn"/)
  assert.match(html, /id="settingsPanel"/)
  assert.match(html, /id="subtitleLocalBtn"/)
  assert.match(html, /id="audioTrackSelect"/)
  assert.match(html, /id="endPolicyList"/)
  assert.match(html, /id="hardwareAcceleration"/)
  assert.match(html, /id="pinBtn"/)
  assert.match(html, /id="imageRotateBtn"/)
  assert.match(html, /\.video-controls \.player-action-icon:disabled\{[^}]*opacity:\.3/)
  assert.match(html, /\.video-player\{[^}]*z-index:1/)
  assert.match(html, /\.nav-arrow\{[^}]*z-index:12/)
  assert.match(js, /viewer\.classList\.toggle\('video-active'/)
  assert.match(js, /setVideoControlsEnabled\(true\)/)
  assert.match(js, /const VIDEO_SPEEDS = \[0\.5, 1, 1\.25, 1\.5, 2, 3\]/)
  assert.match(js, /setTimeout\([^)]*hideVideoChrome|scheduleVideoChromeHide/)
  assert.match(js, /document\.addEventListener\('focusout', \(\) => setTimeout\(scheduleVideoChromeHide, 0\)\)/)
  assert.match(js, /active\.closest\('\.bottom,#settingsPanel'\)/)
  assert.match(js, /window\.pikpak\.loadSubtitle\(\)/)
  assert.match(js, /window\.pikpak\.setMediaViewerAlwaysOnTop/)
  assert.match(js, /const recovery = await invoke\('player', 'snapshot'\)/)
  assert.match(js, /recovery\.value\.active/)
  assert.match(js, /setVideoControlsEnabled\(false\)[\s\S]*resetVideoCanvas\(\)[\s\S]*showError/)
  assert.match(js, /speedSelect\.value = String\(state\.video\.speed\)/)
  assert.match(js, /updateSubtitleUi\(\)[\s\S]*reportControlError/)
  assert.match(js, /updateAudioUi\(\)[\s\S]*reportControlError/)
  assert.doesNotMatch(js, /resizeWindowToMedia/)
  assert.doesNotMatch(js, /resizeWindowToVideo/)
  assert.doesNotMatch(html, /id="imageTools"/)
})

test('player seek knob uses pointer drag instead of native range mouse hit testing', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  assert.match(html, /\.player \.seek-wrap\{[^}]*touch-action:none/)
  assert.match(html, /\.player \.seek-wrap input\[type=range\]\{[^}]*pointer-events:none/)
  assert.match(js, /seekWrap\.onpointerdown = beginPlayerSeekPointer/)
  assert.match(js, /seekWrap\.onpointermove = movePlayerSeekPointer/)
  assert.match(js, /seekWrap\.onpointerup = endPlayerSeekPointer/)
  assert.match(js, /e\.target\.closest && e\.target\.closest\('#seekKnob'\)/)
  assert.match(js, /drag\.startPosition \+ \(\(e\.clientX - drag\.startX\) \/ width\) \* duration/)
})

test('bridge.js wires client.moveFile and client.copyFile via folder picker', () => {
  const js = read('bridge.js')
  assert.match(js, /'moveFile'/)
  assert.match(js, /'copyFile'/)
  assert.match(js, /pickFolder/)
})

test('bridge.js invokes client.shareSave via folder picker', () => {
  const js = read('bridge.js')
  assert.match(js, /invoke\('client',\s*'shareSave'/)
  assert.match(js, /await refreshFolderSnapshot\(dest\)/)
})

test('bridge.js restores folder list snapshots when navigating back', () => {
  const js = read('bridge.js')
  assert.match(js, /folderViews:\s*new Map\(\)/)
  assert.match(js, /function rememberFolderView\(/)
  assert.match(js, /function restoreFileScroll\(/)
  assert.match(js, /loadFiles\(\{\s*preferCache:\s*true\s*\}\)/)
  assert.match(js, /loadFiles\(\{\s*preferCache:\s*true,\s*resetScroll:\s*true\s*\}\)/)
})

test('folder and pagination responses are generation guarded and deduplicated', () => {
  const js = read('bridge.js')
  assert.match(js, /fileRequestGeneration/)
  assert.match(js, /filePageInFlight/)
  assert.match(js, /responseIsCurrent/)
  assert.match(js, /uniqueNewFiles/)
  assert.match(js, /uniqueNewFiles\(state\.files/)
  assert.match(read('index.html'), /<script src="request-state\.js"><\/script>/)
})

test('folder picker owns nested navigation, breadcrumb, and pagination', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  assert.match(html, /id="folderPickCrumb"/)
  assert.match(html, /id="folderPickMore"/)
  assert.match(html, /id="folderPickCurrent"/)
  assert.match(js, /data-folder-crumb/)
  assert.match(js, /loadPickerPage\(true\)/)
  assert.match(js, /pageInFlight/)
  assert.match(js, /file\.id !== excludedFolderId/)
  assert.match(html, /id="i-chev-r"/)
  assert.match(js, /icon\('chev-r'/)
  assert.doesNotMatch(js, /chev-right/)
  assert.match(js, /folderDialog\.onmousedown = onFolderBackdrop/)
  assert.match(js, /event\.target === folderDialog\) cancel\(\)/)
})

test('main file browser exposes collapsible breadcrumbs and one aligned sort menu', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  const helper = read('file-browser-controls-state.js')
  const helperScript = html.indexOf('<script src="file-browser-controls-state.js"></script>')
  const bridgeScript = html.indexOf('<script src="bridge.js"></script>')

  assert.match(html, /id="crumbWrap"[\s\S]*id="crumb"[\s\S]*id="crumbMenu"[^>]*role="menu"/)
  assert.match(html, /id="sortWrap"[\s\S]*id="sortBtn"[^>]*aria-haspopup="menu"[^>]*aria-expanded="false"[\s\S]*id="sortMenu"[^>]*role="menu"/)
  assert.match(html, /\.browser-menu \.menu-item\{display:grid;grid-template-columns:24px minmax\(0,1fr\) 42px/)
  assert.ok(helperScript >= 0 && helperScript < bridgeScript, 'file browser helper must load before bridge.js')
  assert.match(helper, /const SORT_OPTIONS = Object\.freeze\(\[/)
  assert.match(js, /window\.PikPakFileBrowserControlsState/)
  assert.match(js, /splitBreadcrumbs\(state\.crumbs\)/)
  assert.match(js, /function navigateToCrumb\(index\)/)
  assert.match(js, /data-sort-order/)
  assert.match(js, /data-folder-first/)
  assert.match(js, /sortOrder:\s*'modifiedDesc'/)
  assert.match(js, /folderFirst:\s*true/)
  assert.match(js, /if \(event\.key === 'Escape'\) closeFileBrowserMenus\(\)/)
  assert.doesNotMatch(js, /const choices = \[[\s\S]*\['modified', '修改时间'\]/)
})

test('successful mutations are not reported as failed when only the reload fails', () => {
  const js = read('bridge.js')
  assert.match(js, /toast\(`\$\{__i18nRuntime\.t\("[^"]+"\)\}，\$\{__i18nRuntime\.t\("[^"]+"\)\}：/)
  assert.match(js, /value = await checked\(action\)/)
  assert.match(js, /return value/)
})

test('bridge.js parses share links before opening and saving shares', () => {
  const js = read('bridge.js')
  assert.match(js, /function extractShareIdFromLink\(/)
  assert.match(js, /function extractSharePassCodeFromLink\(/)
  assert.match(js, /const shareInput = shareInputFromFields/)
  assert.match(js, /invoke\('client',\s*'shareGet',\s*opened\.id,\s*opened\.pass/)
  assert.match(js, /toast\(__i18nRuntime\.t\("[^"]+"\), false\)/)
  assert.match(js, /selectedIds:\s*new Set\(\)/)
  assert.match(js, /data-share-more/)
  assert.doesNotMatch(js, /\},\s*loadShares,\s*'已打开分享'/)
})

test('share parser retains file ids for shareSave', () => {
  const helpers = fs.readFileSync(path.join(__dirname, '..', 'services', 'api', 'pikpak-helpers.js'), 'utf8')
  assert.match(helpers, /share\.fileIds/)
})

test('user-facing service routes have renderer or main IPC entry points', () => {
  const source = [
    readRepo('renderer', 'bridge.js'),
    readRepo('renderer', 'login.html'),
    readRepo('renderer', 'settings.html'),
    readRepo('main', 'index.js'),
    readRepo('main', 'ipc.js'),
    readRepo('preload', 'index.js'),
  ].join('\n')
  const routes = {
    auth: ['status', 'login', 'logout', 'startProviderLogin', 'completeProviderLogin', 'startQrLogin', 'pollQrLogin'],
    client: [
      'listFiles', 'listTrash', 'createFolder', 'renameFile',
      'moveFile', 'copyFile', 'starFile', 'trashFile', 'restoreFiles',
      'deleteFiles',
      'batchMove', 'batchCopy', 'batchStar', 'batchTrash', 'batchUntrash', 'batchDelete',
      'shareCreate', 'shareList', 'shareBatchDelete', 'shareGet', 'shareSave',
      'loadAccountInfo', 'resolveFileUrl', 'getMedias', 'refreshMedias',
    ],
    cloud: ['createLinks', 'listTasks', 'deleteTask', 'clearTasks'],
    search: ['status', 'rebuild', 'cancel', 'query', 'recent', 'starred'],
    history: ['list', 'clear'],
    transfers: [
      'list', 'pickDownloadDirectory', 'downloadUrl',
      'pause', 'resume', 'cancel', 'setDownloadDirectory',
    ],
    player: [
      'available', 'start', 'stop', 'snapshot', 'setPaused', 'seek',
      'setVolume', 'setSpeed', 'renderFrame', 'probeSharedFrameBuffer',
    ],
    settings: ['get', 'set', 'chooseDownloadDirectory', 'clearCache', 'openOfficialPage'],
  }
  for (const [moduleName, methods] of Object.entries(routes)) {
    for (const method of methods) {
      const invokePattern = new RegExp(`invoke\\('${moduleName}',\\s*'${method}'`)
      const servicePattern = new RegExp(`services\\.${moduleName}\\.${method}\\b`)
      const literalPattern = new RegExp(`['"]${method}['"]`)
      assert.ok(
        invokePattern.test(source) || servicePattern.test(source) || literalPattern.test(source),
        `${moduleName}.${method} has no renderer/main entry point`
      )
    }
  }
})

test('upload picker is a dedicated Main-owned multi-file or folder flow', () => {
  const html = readRepo('renderer', 'index.html')
  const renderer = readRepo('renderer', 'bridge.js')
  const preload = readRepo('preload', 'index.js')
  const main = readRepo('main', 'ipc.js')

  assert.match(html, /id="uploadFilesOption"[\s\S]*data-upload-kind="files"/)
  assert.match(html, /id="uploadFolderOption"[\s\S]*data-upload-kind="folder"/)
  assert.match(renderer, /window\.pikpak\.queueUploadSelection\(kind, state\.parentId\)/)
  assert.match(preload, /queueUploadSelection:[\s\S]*pikpak:queue-upload-selection/)
  assert.match(main, /pikpak:queue-upload-selection/)
  assert.doesNotMatch(renderer, /pickUploadFile|invoke\('transfers',\s*'uploadFile'/)
})

test('cloud download is a standalone action with one official-style Main-owned creation flow', () => {
  const html = read('index.html')
  const settings = read('settings.html')
  const js = read('bridge.js')
  const preload = readRepo('preload', 'index.js')
  assert.match(html, /id="cloudDownloadAction"[^>]*data-i18n-attr="[^"]*aria-label:[^"]+"/)
  assert.ok(html.indexOf('id="cloudDownloadAction"') < html.indexOf('<nav class="primary-nav"'))
  assert.match(settings, /class="cloud-action" href="index\.html\?action=cloud-download"/)
  assert.match(html, /id="dlg-cloud-download"[\s\S]*id="cloudLinks"[\s\S]*id="cloudChangeDestination"[\s\S]*id="cloudTorrentCreate"[\s\S]*id="cloudSubmit"/)
  assert.doesNotMatch(html, /id="taskInput"|id="addTaskBtn"|class="task-add"/)
  assert.match(js, /invoke\('cloud', 'createLinks', originalText, state\.cloudDialog\.destination\.id\)/)
  assert.match(js, /pickFolder\(__i18nRuntime\.t\("[^"]+"\), '', true\)/)
  assert.match(js, /params\.get\('action'\) === 'cloud-download'[\s\S]*params\.delete\('action'\)/)
  assert.match(js, /remainingCloudLines\(originalText, result \|\| \{\}\)/)
  assert.match(preload, /createCloudTaskFromTorrent:\s*\(parentId\)\s*=>[\s\S]*pikpak:create-cloud-task-from-torrent/)
})

test('orphaned Phase 0 files are removed', () => {
  const root = path.join(__dirname, '..')
  assert.strictEqual(fs.existsSync(path.join(root, 'login.html')), false, 'electron/login.html should be deleted')
  assert.strictEqual(fs.existsSync(path.join(root, 'tools', 'capture-page.js')), false, 'tools/capture-page.js should be deleted')
})
