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
  const match = html.match(/<nav class="primary-nav"[\s\S]*?<\/nav>/)
  assert.ok(match, 'primary navigation is missing')
  return Array.from(match[0].matchAll(/<(button|a)[^>]*data-nav="([^"]+)"[^>]*>([\s\S]*?)<\/\1>/g)).map((entry) => ({
    mode: entry[2],
    label: entry[3].replace(/<[^>]+>/g, '').trim(),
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
  assert.match(read('settings.html'), /class="nav-item active"[\s\S]*>设置<\/div>/)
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
  assert.match(js, /new URLSearchParams\(window\.location\.search\)\.get\('mode'\)/)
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
    assert.match(settings, new RegExp(`<option value="${mode}">`))
  }
  assert.doesNotMatch(settings, /option value="(?:tasks|last)"|playHistoryClearedAt/)
  assert.doesNotMatch(html, /design-demo-script|const NAVPANEL=|let FILES=\{/)
})

test('starred DTOs render the same accessible filled accent marker across file surfaces', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  assert.match(js, /aria-label="已加星标" title="已加星标"/)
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

test('index.html account quota widgets are refreshed from loadAccountInfo', () => {
  const html = read('index.html')
  const js = read('bridge.js')
  assert.match(html, /id="sidebarStorageText"/)
  assert.match(html, /id="sidebarStorageStatus"/)
  assert.match(html, /id="sidebarStorageBar"/)
  assert.match(html, /class="storage-icon"/)
  assert.match(html, /id="topQuotaText"/)
  assert.match(html, /id="topQuotaBar"/)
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
  assert.match(html, /剩余 ' \+ formatBytes\(remaining\) \+ ' · 已用 ' \+ percent \+ '%/)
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
  assert.match(html, /data-setting="autoSync"/)
  assert.match(html, /data-setting="hideSharedFilenames"/)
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

test('settings service routes have renderer IPC entry points', () => {
  const html = read('settings.html')
  for (const method of ['get', 'set', 'chooseDownloadDirectory', 'clearCache', 'openOfficialPage']) {
    assert.match(html, new RegExp(`checked\\('settings',\\s*'${method}'`))
  }
})

test('smoke login load is marked so saved-session redirect stays disabled', () => {
  const js = readRepo('main', 'index.js')
  assert.match(js, /process\.argv\.includes\('--smoke'\) \? \{ smoke: '1' \} : null/)
  assert.match(js, /rendererUrl\(`\$\{page\}\.html`, query\)/)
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
  assert.match(html, /id="transferFloatChip"/)
  assert.match(html, /id="transferFloat"/)
  assert.match(html, /class="transfer-float"/)
  assert.match(html, /data-transfer-float-tab="down"/)
  assert.match(html, /data-transfer-float-tab="up"/)
  assert.match(html, /data-transfer-float-tab="done"/)
  assert.match(html, /id="tfDownCount"/)
  assert.match(html, /id="tfUpCount"/)
  assert.match(html, /id="tfDoneCount"/)
  assert.match(html, /\.transfer-float\{[^}]*background:#fff/)
  assert.match(html, /\.tf-tabs\{[^}]*background:#f4f5f8/)
  assert.match(html, /\.tf-tab\.active\{background:#e0e9ff;color:#246cff/)
  assert.match(html, /id="transferFloatChipCount"[\s\S]*i-arrow-down/)
  assert.match(js, /transferFloatOpen: false/)
  assert.match(js, /transferFloatTab: 'down'/)
  assert.match(js, /function transferFloatGroups\(\)/)
  assert.match(js, /function transferFloatDetail\(t, tab\)/)
  assert.match(js, /function renderTransferFloat\(\)/)
  assert.match(js, /tf-empty-art/)
  assert.match(js, /tf-ava \$\{dirClass\}/)
  assert.match(js, /tab === 'done'\s*\?\s*''/)
  assert.match(js, /transferFloatChip\.onclick = \(\) =>/)
  assert.match(js, /button\.dataset\.transferFloatTab/)
  assert.match(js, /renderTransferFloatRows\(groups\[tab\] \|\| \[\], tab\)/)
})

test('full and floating transfer views share every public transfer state label', () => {
  const js = read('bridge.js')
  for (const state of ['running', 'paused', 'finished', 'failed', 'canceled']) {
    assert.match(js, new RegExp(`stateName === '${state}'`))
  }
  assert.match(js, /renderTransferFloatRows[\s\S]*transferStateMeta\(t\.state\)/)
  assert.match(js, /function renderTransfers\(\)[\s\S]*transferStateMeta\(t\.state\)/)
  assert.match(js, /\['queued', 'running', 'paused'\]\.includes\(t\.state\)/)
})

test('failed transfers expose retry through the existing resume IPC', () => {
  const js = read('bridge.js')
  assert.match(js, /\['running', 'paused', 'failed'\]\.includes\(t\.state\)/)
  assert.match(js, /t\.state === 'failed' \? '重试'/)
  assert.match(js, /item\.state === 'running' \? 'pause' : 'resume'/)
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
  assert.match(ipc, /ipcMain\.handle\('pikpak:open-media-viewer'/)
  assert.match(ipc, /openMediaViewer\(BrowserWindow\.fromWebContents\(event\.sender\),\s*file,\s*playlist\)/)
  assert.match(ipc, /ipcMain\.handle\('pikpak:resize-media-viewer'/)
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

test('desktop windows do not expose Electron default application menus', () => {
  const main = readRepo('main', 'index.js')
  assert.match(main, /const \{ app, BrowserWindow, Menu, protocol \} = require\('electron'\)/)
  assert.match(main, /Menu\.setApplicationMenu\(null\)/)
})

test('media viewer follows the official overlay layout and keeps controls interactive', () => {
  const html = read('media-viewer.html')
  const js = read('media-viewer.js')
  assert.match(html, /--preview-bar-height:88px/)
  assert.match(html, /\.stage\{[^}]*position:absolute[^}]*bottom:var\(--preview-bar-height\)[^}]*overflow:hidden/)
  assert.match(html, /\.nav-arrow\{[^}]*top:50%[^}]*transform:translateY\(-50%\)[^}]*width:56px[^}]*height:56px[^}]*border-radius:50%/)
  assert.doesNotMatch(html, /top:calc\(50%[^}]*preview-bar-height/)
  assert.match(html, /\.filmstrip\{[^}]*height:var\(--preview-bar-height\)[^}]*background:#292929/)
  assert.match(html, /\.thumb-item\{[^}]*width:84px[^}]*height:84px/)
  assert.match(html, /\.preview-counter\{[^}]*top:-28px[^}]*height:28px/)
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
  assert.match(html, /\.video-controls \.btn:disabled\{[^}]*opacity:\.3/)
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
})

test('successful mutations are not reported as failed when only the reload fails', () => {
  const js = read('bridge.js')
  assert.match(js, /toast\(`操作已成功，但刷新失败：/)
  assert.match(js, /value = await checked\(action\)/)
  assert.match(js, /return value/)
})

test('bridge.js parses share links before opening and saving shares', () => {
  const js = read('bridge.js')
  assert.match(js, /function extractShareIdFromLink\(/)
  assert.match(js, /function extractSharePassCodeFromLink\(/)
  assert.match(js, /const shareInput = shareInputFromFields/)
  assert.match(js, /invoke\('client',\s*'shareGet',\s*opened\.id,\s*opened\.pass/)
  assert.match(js, /请选择要保存的分享项目/)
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
      'deleteFiles', 'offlineAdd', 'listTasks', 'deleteTask', 'clearTasks',
      'shareCreate', 'shareList', 'shareBatchDelete', 'shareGet', 'shareSave',
      'loadAccountInfo', 'resolveFileUrl', 'getMedias', 'refreshMedias',
    ],
    search: ['status', 'rebuild', 'cancel', 'query', 'recent', 'starred'],
    history: ['list', 'clear'],
    transfers: [
      'list', 'pickUploadFile', 'pickDownloadDirectory', 'downloadUrl',
      'uploadFile', 'pause', 'resume', 'cancel', 'setDownloadDirectory',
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

test('orphaned Phase 0 files are removed', () => {
  const root = path.join(__dirname, '..')
  assert.strictEqual(fs.existsSync(path.join(root, 'login.html')), false, 'electron/login.html should be deleted')
  assert.strictEqual(fs.existsSync(path.join(root, 'tools', 'capture-page.js')), false, 'tools/capture-page.js should be deleted')
})
