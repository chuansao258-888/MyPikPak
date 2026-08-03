'use strict';

(function () {
  const __i18nRuntime = typeof window !== 'undefined' && window.PikPakI18n
    ? window.PikPakI18n
    : { t: (key) => {
        try { return require('./locales/zh-CN.json')[key] || '' } catch (_) { return '' }
      } }
  const $ = (s, r = document) => r.querySelector(s)
  const $$ = (s, r = document) => Array.from(r.querySelectorAll(s))
  const icon = (id, cls = 'icon') => `<svg class="${cls}"><use href="#i-${id}"/></svg>`
  const { responseIsCurrent, uniqueNewFiles } = window.PikPakRequestState
  const {
    classifyCloudTask,
    buildTransferCenterModel,
    mergeActiveCloudSnapshot,
    visibleTransferRows,
    nextTransferRowLimit,
  } = window.PikPakTransferCenterState
  const { createTransferProjection } = window.PikPakTransferProjection
  const { reconcileKeyedRows } = window.PikPakTransferDomState
  const { createTransferControlRunner } = window.PikPakTransferControl
  const { createConfirmController } = window.PikPakConfirmDialogState
  const { reconcileFileNodes, releaseFileThumbnail } = window.PikPakFileDomState
  const {
    SORT_OPTIONS,
    splitBreadcrumbs,
    serverSortFor,
    sortFiles,
  } = window.PikPakFileBrowserControlsState
  const SORT_OPTION_ICONS = {
    nameAsc: 'arrow-down',
    nameDesc: 'up',
    modifiedDesc: 'history',
    modifiedAsc: 'clock',
    sizeDesc: 'download',
    sizeAsc: 'upload',
  }
  const PRIMARY_MODES = new Set(['files', 'recent', 'trash', 'shares', 'downloads', 'history', 'starred'])
  const MODE_LABEL_KEYS = {
    files: "copy.5bb6c29d6e3b", recent: "copy.4b04dbaa68d0", trash: "copy.64ea8751fba9", shares: "copy.93550e826516",
    downloads: "copy.cbb4eb088735", history: "copy.697e2e959c87", starred: "copy.603fa1ceb202",
  }
  const modeLabel = (mode) => __i18nRuntime.t(MODE_LABEL_KEYS[mode] || MODE_LABEL_KEYS.files)

  const state = {
    mode: 'files',
    parentId: '',
    crumbs: [{ id: '', name: __i18nRuntime.t("copy.5bb6c29d6e3b") }],
    files: [],
    folderViews: new Map(),
    trash: [],
    filesNextPage: '',
    trashNextPage: '',
    tasks: [],
    shares: [],
    transfers: [],
    selection: new Set(),
    selectionAnchor: null,
    layout: 'grid',
    query: '',
    searchResults: null,
    searchNextOffset: null,
    searchRequestGeneration: 0,
    searchPageInFlight: '',
    searchMessage: '',
    searchSource: '',
    searchFilters: { types: [], sources: [] },
    searchBusy: false,
    searchIndexStatus: null,
    collectionFiles: [],
    collectionNextOffset: null,
    collectionRequestGeneration: 0,
    collectionPageInFlight: '',
    collectionMessage: '',
    history: [],
    historyRequestGeneration: 0,
    fileRequestGeneration: 0,
    filePageInFlight: '',
    shareRequestGeneration: 0,
    phraseSupport: true,
    phraseCode: '',
    sortOrder: 'modifiedDesc',
    serverSortSupport: new Map(),
    sortFallbackNotified: new Set(),
    folderFirst: true,
    crumbMenuOpen: false,
    sortMenuOpen: false,
    uploadMenuOpen: false,
    uploadBusy: false,
    busy: false,
    transferFloatOpen: false,
    transferFloatTab: 'cloud',
    transferFloatLimits: { cloud: 100, upload: 100, completed: 100 },
    transferFloatClearBusy: false,
    taskRefreshGeneration: 0,
    taskRefreshInFlight: null,
    taskRefreshKind: '',
    taskRefreshPendingFull: false,
    taskRefreshLoaded: false,
    taskRefreshError: '',
    taskPollTimer: null,
    transferTab: 'downloads',
    openedShare: null,
    cloudDialog: {
      busy: false,
      destination: { id: '', name: __i18nRuntime.t("copy.3a8a35d6d968"), path: __i18nRuntime.t("copy.3a8a35d6d968") },
    },
    decompressGeneration: 0,
    decompressController: null,
    decompressRequestId: '',
   player: {
      file: null,
      media: null,
      playlist: [],
      playlistIndex: -1,
      quality: 'auto',
      qualityOptions: [],
      duration: 0,
      position: 0,
      paused: false,
      volume: 80,
     speed: 1,
     seeking: false,
     seekDrag: null,
     framePending: false,
      stopPromise: null,
      canvasPump: null,
      sharedFrameSupport: null,
    },
  }

  function esc(value) {
    return String(value == null ? '' : value).replace(/[&<>"]/g, (c) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;',
    })[c])
  }

  function invoke(moduleName, methodName, ...args) {
    if (!window.pikpak || typeof window.pikpak.invoke !== 'function') {
      return Promise.resolve({ ok: false, reason: 'IPC bridge unavailable' })
    }
    try {
      return Promise.resolve(window.pikpak.invoke(moduleName, methodName, ...args)).catch((err) => ({
        ok: false,
        reason: err && err.message ? err.message : String(err),
        ...(err && err.code ? { code: err.code } : {}),
      }))
    } catch (err) {
      return Promise.resolve({
        ok: false,
        reason: err && err.message ? err.message : String(err),
        ...(err && err.code ? { code: err.code } : {}),
      })
    }
  }

  function toast(message, ok = true) {
    const box = $('#toast')
    if (!box) return
    const msg = $('#toastMsg')
    const use = box.querySelector('use')
    if (msg) msg.textContent = message
    if (use) use.setAttribute('href', ok ? '#i-check' : '#i-x')
    box.classList.add('show')
    clearTimeout(toast._timer)
    toast._timer = setTimeout(() => box.classList.remove('show'), 2200)
  }

  function setBusy(on) {
    state.busy = on
    for (const id of ['refreshBtn', 'newFolderBtn', 'refreshTasksBtn', 'refreshSharesBtn']) {
      const el = $('#' + id)
      if (el) el.disabled = on
    }
    syncFileBrowserMenus()
  }
  let transferProjection = null
  let transferControlRunner = null
  const fileSurfaces = new Map()
  const boundFileAreas = new WeakSet()

  function normalizeFile(file) {
    const mime = file.mimeType || file.mime || ''
    return {
      id: file.id || '',
      parentId: file.parentId || file.parent_id || '',
      name: file.name || __i18nRuntime.t("copy.35563060dc88"),
      kind: file.kind || '',
      mimeType: mime,
      size: Number(file.size || 0),
      created: Number(file.created || file.createdTime || 0),
      modified: Number(file.modified || file.modifiedTime || 0),
      duration: Number(file.duration || file.durationSec || file.duration_secs || 0),
      starred: !!file.starred,
      thumbnailUrl: file.thumbnailUrl || '',
    }
  }

  function isFolder(file) {
    return file.kind === 'drive#folder'
  }

  function mediaTypeOf(file) {
    if (!file) return ''
    const mime = String(file.mimeType || '').toLowerCase()
    if (mime.startsWith('image/')) return 'image'
    if (mime.startsWith('video/')) return 'video'
    const name = String(file.name || '').toLowerCase()
    if (/\.(avif|bmp|gif|heic|heif|jpe?g|png|svg|tiff?|webp)$/.test(name)) return 'image'
    if (/\.(3gp|avi|flv|m2ts|m4v|mkv|mov|mp4|mpe?g|ogm|ogv|rmvb?|ts|webm|wmv)$/.test(name)) return 'video'
    return ''
  }

  function isArchive(file) {
    return /\.(zip|7z|rar|tar|gz|bz2|xz|iso)$/i.test(String(file && file.name || ''))
  }

  function isImage(file) {
    return mediaTypeOf(file) === 'image'
  }

  function isVideo(file) {
    return mediaTypeOf(file) === 'video'
  }

  function kindOf(file) {
    if (isFolder(file)) return 'folder'
    const mime = file.mimeType || ''
    if (isVideo(file)) return 'video'
    if (isImage(file)) return 'img'
    if (mime.startsWith('audio')) return 'audio'
    if (mime.includes('zip') || mime.includes('rar') || mime.includes('7z')) return 'zip'
    return 'doc'
  }

  function fileIcon(file) {
    const k = kindOf(file)
    if (k === 'video') return 'film'
    if (k === 'img') return 'image'
    if (k === 'audio') return 'music'
    return k
  }

  function fmtSize(value) {
    if (value == null || value === '' || Number.isNaN(Number(value))) return '—'
    if (Number(value) <= 0) return '0 B'
    const units = ['B', 'KB', 'MB', 'GB', 'TB']
    let n = Number(value)
    let i = 0
    while (n >= 1024 && i < units.length - 1) {
      n /= 1024
      i++
    }
    return `${n >= 100 || i === 0 ? Math.round(n) : n.toFixed(1)} ${units[i]}`
  }

  function fmtDur(seconds) {
    const total = Math.max(0, Math.floor(Number(seconds) || 0))
    const s = String(total % 60).padStart(2, '0')
    const m = Math.floor(total / 60) % 60
    const h = Math.floor(total / 3600)
    return h ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`
  }

  function fmtDate(value) {
    if (!value) return '—'
    const raw = String(value)
    const d = typeof value === 'number' || /^[0-9]+$/.test(raw)
      ? new Date(Number(value) > 1e12 ? Number(value) : Number(value) * 1000)
      : new Date(raw)
    if (Number.isNaN(d.getTime())) return '—'
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
  }

  function storageRatio(used, total) {
    const u = Math.max(0, Number(used) || 0)
    const t = Math.max(0, Number(total) || 0)
    if (!t) return 0
    return Math.max(0, Math.min(1, u / t))
  }

  function setWidth(el, pct) {
    if (el) el.style.width = `${Math.max(0, Math.min(100, pct))}%`
  }

  function updateAccountSummary(info) {
    if (!info) return
    const used = Number(info.used || 0)
    const total = Number(info.total || 0)
    const ratio = storageRatio(used, total)
    const percent = Math.round(ratio * 100)
    const usedText = fmtSize(used)
    const totalText = total > 0 ? fmtSize(total) : '—'
    const remaining = total > 0 ? Math.max(0, total - used) : 0
    const sidebarText = $('#sidebarStorageText')
    if (sidebarText) sidebarText.innerHTML = `${esc(usedText)} <span style="color:var(--muted);font-weight:400">/ ${esc(totalText)}</span>`
    const sidebarStatus = $('#sidebarStorageStatus')
    if (sidebarStatus) {
      sidebarStatus.textContent = total > 0
        ? `${__i18nRuntime.t("copy.f37c034a97bb")} ${fmtSize(remaining)} · ${__i18nRuntime.t("copy.4c9426f3cb50")} ${percent}%`
        : (info.vipActive ? __i18nRuntime.t("copy.d7a8ead14873") : __i18nRuntime.t("copy.9372d74a78d6"))
    }
    setWidth($('#sidebarStorageBar'), ratio * 100)
    const vipPill = $('#sidebarVipPill')
    if (vipPill) {
      let textNode = Array.from(vipPill.childNodes).find((node) => node.nodeType === 3)
      if (!textNode) {
        textNode = document.createTextNode('')
        vipPill.appendChild(textNode)
      }
      textNode.textContent = info.vipActive ? vipLabel(info) : __i18nRuntime.t("copy.a5c03b8b74ad")
    }
    const vipExpiry = $('#sidebarVipExpiry')
    if (vipExpiry) vipExpiry.textContent = info.vipActive ? `${fmtDate(info.vipExpiresAt)} ${__i18nRuntime.t("copy.8066e0f41f1f")}` : '—'
  }

  function vipLabel(info) {
    const type = String((info && info.vipType) || '').toLowerCase()
    if (type === 'platinum') return __i18nRuntime.t("copy.3edd2084fe6f")
    if (type === 'premium') return __i18nRuntime.t("copy.a8cef610e65f")
    return __i18nRuntime.t("copy.ddbe6ae9a2e2")
  }

  async function loadAccountSummary() {
    try {
      const info = await checked(() => invoke('client', 'loadAccountInfo'))
      updateAccountSummary(info)
    } catch {
      /* Account summary is decorative; file browsing should still load. */
    }
  }

  function filteredFiles() {
    const q = state.query.trim().toLowerCase()
    let out = state.files
    // Search is authoritative only from the last complete global-index generation.
    if (q) out = Array.isArray(state.searchResults) ? state.searchResults : []
    return sortFiles(out, {
      order: state.sortOrder,
      folderFirst: state.folderFirst,
      serverSorted: state.serverSortSupport.get(state.sortOrder) === true,
    })
  }

  function activeList() {
    if (state.mode === 'trash') return state.trash
    if (state.mode === 'recent' || state.mode === 'starred') return state.collectionFiles
    if (state.mode === 'history') return state.history.map(historyFile)
    return state.files
  }

  function folderViewKey(parentId) {
    return parentId || '__root__'
  }

  function fileScroller() {
    return $('#content') || document.scrollingElement || document.documentElement
  }

  function currentFileScrollTop() {
    const scroller = fileScroller()
    return scroller ? scroller.scrollTop : 0
  }

  function rememberFolderView(parentId = state.parentId, scrollTop = currentFileScrollTop()) {
    state.folderViews.set(folderViewKey(parentId), {
      files: state.files.slice(),
      filesNextPage: state.filesNextPage || '',
      scrollTop: Math.max(0, Number(scrollTop) || 0),
      sortOrder: state.sortOrder,
      serverSorted: state.serverSortSupport.get(state.sortOrder) === true,
    })
  }

  function restoreFileScroll(scrollTop) {
    const scroller = fileScroller()
    if (!scroller) return
    const y = Math.max(0, Number(scrollTop) || 0)
    requestAnimationFrame(() => {
      scroller.scrollTop = y
      setTimeout(() => { scroller.scrollTop = y }, 0)
    })
  }

  function applyFolderView(snapshot) {
    state.files = snapshot.files.slice()
    state.filesNextPage = snapshot.filesNextPage || ''
    if (snapshot && snapshot.sortOrder === state.sortOrder && typeof snapshot.serverSorted === 'boolean') {
      state.serverSortSupport.set(state.sortOrder, snapshot.serverSorted)
    }
    clearSelection(false)
    renderFiles()
    restoreFileScroll(snapshot.scrollTop)
  }

  async function refreshFolderSnapshot(parentId) {
    const { page, serverSorted } = await listFilesForSort(parentId, '')
    const snapshot = {
      files: uniqueNewFiles([], (page.files || []).map(normalizeFile)),
      filesNextPage: page.nextPageToken || '',
      scrollTop: 0,
      sortOrder: state.sortOrder,
      serverSorted,
    }
    state.folderViews.set(folderViewKey(parentId), snapshot)
    if (state.mode === 'files' && state.parentId === parentId && !state.query.trim()) {
      applyFolderView(snapshot)
    }
    return snapshot
  }

  function selectedFile() {
    if (state.selection.size !== 1) return null
    const id = state.selection.values().next().value
    return activeList().find((f) => f.id === id) || null
  }

  function clearSelection(render = true) {
    state.selection.clear()
    state.selectionAnchor = null
    if (render) renderActiveFileSurface()
  }

  function visibleSelectionItems() {
    if (state.mode === 'files') return filteredFiles()
    if (state.mode === 'trash' || state.mode === 'recent' || state.mode === 'starred') return activeList()
    return []
  }

  function selectedItems() {
    const selected = new Set(state.selection)
    return visibleSelectionItems().filter((file) => file && selected.has(file.id))
  }

  function setSelection(ids, anchor = null) {
    state.selection = new Set(ids.filter(Boolean))
    state.selectionAnchor = anchor || (state.selection.size ? Array.from(state.selection).at(-1) : null)
    renderActiveFileSurface()
  }

  function handleFileSelection(file, event, visible) {
    const id = String(file.id)
    const additive = !!(event.ctrlKey || event.metaKey)
    if (event.shiftKey && state.selectionAnchor && visible.some((item) => item.id === state.selectionAnchor)) {
      const start = visible.findIndex((item) => item.id === state.selectionAnchor)
      const end = visible.findIndex((item) => item.id === id)
      const lo = Math.min(start, end)
      const hi = Math.max(start, end)
      const range = visible.slice(lo, hi + 1).map((item) => item.id)
      setSelection(additive ? [...state.selection, ...range] : range, id)
      return
    }
    if (additive) {
      const next = new Set(state.selection)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      setSelection([...next], id)
      return
    }
    setSelection([id], id)
  }

  function renderSelectionToolbar() {
    const bar = $('#selectionToolbar')
    if (!bar) return
    const count = state.selection.size
    bar.hidden = count === 0
    const label = $('#selectionCount')
    if (label) label.textContent = `${__i18nRuntime.t("copy.f24ddc2bef8f")} ${count} ${__i18nRuntime.t("copy.64728a772742")}`
    $$('[data-selection-action]', bar).forEach((button) => { button.disabled = count === 0 })
  }

  function emptyHTML(iconId, title, body) {
    return `<div class="empty">${icon(iconId, 'icon eic')}<h3>${esc(title)}</h3><p>${esc(body)}</p></div>`
  }

  function syncFileBrowserMenus() {
    const crumbButton = $('#crumbCollapseBtn')
    const crumbMenu = $('#crumbMenu')
    const sortButton = $('#sortBtn')
    const sortMenu = $('#sortMenu')
    const uploadButton = $('#uploadBtn')
    const uploadMenu = $('#uploadMenu')
    const crumbOpen = state.mode === 'files' && state.crumbMenuOpen && !!crumbButton
    const sortOpen = state.mode === 'files' && state.sortMenuOpen && !!sortButton
    const uploadOpen = state.mode === 'files' && state.uploadMenuOpen && !state.uploadBusy && !!uploadButton
    if (crumbButton) crumbButton.setAttribute('aria-expanded', String(crumbOpen))
    if (crumbMenu) crumbMenu.hidden = !crumbOpen
    if (sortButton) sortButton.setAttribute('aria-expanded', String(sortOpen))
    if (sortMenu) sortMenu.hidden = !sortOpen
    if (uploadButton) {
      uploadButton.setAttribute('aria-expanded', String(uploadOpen))
      uploadButton.disabled = state.busy || state.uploadBusy
    }
    if (uploadMenu) uploadMenu.hidden = !uploadOpen
  }

  function closeFileBrowserMenus() {
    state.crumbMenuOpen = false
    state.sortMenuOpen = false
    state.uploadMenuOpen = false
    syncFileBrowserMenus()
  }

  function navigateToCrumb(index) {
    const target = Number(index)
    if (!Number.isInteger(target) || target < 0 || target >= state.crumbs.length - 1) return
    closeFileBrowserMenus()
    rememberFolderView()
    state.crumbs = state.crumbs.slice(0, target + 1)
    state.parentId = state.crumbs[state.crumbs.length - 1].id
    clearSelection(false)
    loadFiles({ preferCache: true })
  }

  function renderCrumbs() {
    const node = $('#crumb')
    const menu = $('#crumbMenu')
    if (!node || !menu) return
    const { hidden, visible } = splitBreadcrumbs(state.crumbs)
    if (!hidden.length) state.crumbMenuOpen = false
    const visibleStart = state.crumbs.length - visible.length
    const parts = []
    if (hidden.length) {
      parts.push(`<button class="crumb-collapse" id="crumbCollapseBtn" type="button" aria-haspopup="menu" aria-expanded="${state.crumbMenuOpen}" title="${__i18nRuntime.t("copy.8075857458a0")}"><span aria-hidden="true">…</span>${icon('chev-down', 'icon trigger-chevron')}</button>`)
      parts.push(icon('chev-r', 'icon sep'))
    }
    visible.forEach((crumb, offset) => {
      const index = visibleStart + offset
      const name = esc(crumb && crumb.name)
      if (index === state.crumbs.length - 1) {
        parts.push(`<span class="here" title="${name}" aria-current="page">${name}</span>`)
      } else {
        parts.push(`<button class="crumb-link" type="button" data-crumb="${index}" title="${name}">${name}</button>`)
        parts.push(icon('chev-r', 'icon sep'))
      }
    })
    node.innerHTML = parts.join('')
    menu.innerHTML = hidden.map((crumb, index) => {
      const name = esc(crumb && crumb.name)
      return `<button class="menu-item" type="button" role="menuitem" data-crumb="${index}" title="${name}">${icon('folder')}<span class="menu-label">${name}</span><span class="menu-tail">${icon('chev-r')}</span></button>`
    }).join('')
    $$('[data-crumb]', $('#crumbWrap')).forEach((button) => {
      button.onclick = () => navigateToCrumb(button.dataset.crumb)
    })
    const collapse = $('#crumbCollapseBtn')
    if (collapse) collapse.onclick = () => {
      state.crumbMenuOpen = !state.crumbMenuOpen
      state.sortMenuOpen = false
      state.uploadMenuOpen = false
      syncFileBrowserMenus()
    }
    syncFileBrowserMenus()
    const up = $('#upBtn')
    if (up) up.disabled = state.mode !== 'files' || state.crumbs.length <= 1
  }

  function renderSortMenu() {
    const menu = $('#sortMenu')
    const label = $('#sortLabel')
    if (!menu) return
    const selected = SORT_OPTIONS.find((option) => option.key === state.sortOrder) || SORT_OPTIONS[2]
    if (label) label.textContent = selected.label
    menu.innerHTML = SORT_OPTIONS.map((option) => {
      const active = option.key === selected.key
      return `<button class="menu-item${active ? ' selected' : ''}" type="button" role="menuitemradio" aria-checked="${active}" data-sort-order="${option.key}">${icon(SORT_OPTION_ICONS[option.key])}<span class="menu-label">${esc(option.label)}</span><span class="menu-tail">${active ? icon('check') : ''}</span></button>`
    }).join('') + `<div class="menu-divider" role="separator"></div><button class="menu-item" type="button" role="menuitemcheckbox" aria-checked="${state.folderFirst}" data-folder-first>${icon('folder')}<span class="menu-label">${__i18nRuntime.t("copy.5b2a55fe1e35")}</span><span class="menu-tail"><span class="menu-switch${state.folderFirst ? ' on' : ''}" aria-hidden="true"></span></span></button>`
    $$('[data-sort-order]', menu).forEach((button) => {
      button.onclick = () => {
        const nextOrder = button.dataset.sortOrder
        if (nextOrder === state.sortOrder) {
          state.sortMenuOpen = false
          syncFileBrowserMenus()
          return
        }
        state.sortOrder = nextOrder
        state.folderViews.delete(folderViewKey(state.parentId))
        state.sortMenuOpen = false
        renderSortMenu()
        if (state.mode === 'files' && !state.query.trim()) {
          loadFiles({ force: true, resetScroll: true })
        } else {
          renderActiveFileSurface()
        }
      }
    })
    const folderFirst = $('[data-folder-first]', menu)
    if (folderFirst) folderFirst.onclick = () => {
      state.folderFirst = !state.folderFirst
      renderSortMenu()
      renderActiveFileSurface()
    }
    syncFileBrowserMenus()
  }

  function renderBadges() {
    const files = $('[data-count="files"]')
    const trash = $('[data-count="trash"]')
    const tasks = $('[data-count="tasks"]')
    const transfers = $('[data-count="transfers"]')
    if (files) files.textContent = state.files.length ? String(state.files.length) : '—'
    if (trash) trash.textContent = state.trash.length ? String(state.trash.length) : '—'
    if (tasks) tasks.textContent = state.tasks.length ? String(state.tasks.length) : '—'
    const activeTransfers = state.transfers.filter((t) => t.state === 'running').length
    if (transfers) transfers.textContent = state.transfers.length ? String(activeTransfers) : '0'
  }

  function tileHTML(file) {
    const k = kindOf(file)
    const star = file.starred
      ? `<span class="star" role="img" aria-label="${__i18nRuntime.t("copy.603fa1ceb202")}" title="${__i18nRuntime.t("copy.603fa1ceb202")}">${icon('star')}</span>`
      : ''
    const placeholder = `<div class="ph">${icon(fileIcon(file), 'icon ic')}</div>`
    const thumb = file.thumbnailUrl
      ? `${placeholder}<img data-file-thumbnail src="${esc(file.thumbnailUrl)}" alt="" loading="lazy" decoding="async">`
      : placeholder
    const sub = isFolder(file)
      ? __i18nRuntime.t("copy.46ecac29102a")
      : `<span>${fmtSize(file.size)}</span><span class="dot"></span>${fmtDate(file.modified)}`
    return `<div class="tile ${state.selection.has(file.id) ? 'selected' : ''}" data-file-id="${esc(file.id)}">
      <div class="thumb ${k}">${star}${thumb}<button class="more" data-more>${icon('more', 'icon icon-sm')}</button></div>
      <div class="meta"><div class="name" title="${esc(file.name)}">${esc(file.name)}</div><div class="sub">${sub}</div></div>
    </div>`
  }

  function rowHTML(file) {
    const star = file.starred
      ? `<span class="star-marker" role="img" aria-label="${__i18nRuntime.t("copy.603fa1ceb202")}" title="${__i18nRuntime.t("copy.603fa1ceb202")}">${icon('star', 'icon icon-sm star-i')}</span>`
      : '<span style="color:var(--muted-2)">—</span>'
    return `<div class="list-row ${state.selection.has(file.id) ? 'selected' : ''}" data-file-id="${esc(file.id)}">
      <div class="lc1"><span class="mini ${isFolder(file) ? 'folder' : ''}">${icon(fileIcon(file), 'icon icon-sm')}</span><span class="ln">${esc(file.name)}</span></div>
      <div class="lc2">${isFolder(file) ? '—' : fmtSize(file.size)}</div>
      <div class="lc3">${fmtDate(file.modified)}</div>
      <div class="lc4">${star}</div>
      <div><button class="iconbtn" data-more>${icon('more')}</button></div>
    </div>`
  }

  function getFileSurface(area) {
    let surface = fileSurfaces.get(area)
    if (!surface) {
      surface = {
        layout: '',
        items: null,
        itemsById: new Map(),
        observer: null,
        sentinel: null,
      }
      fileSurfaces.set(area, surface)
    }
    return surface
  }

  function disconnectFileSurfaceObserver(surface) {
    if (!surface || !surface.observer) return
    surface.observer.disconnect()
    surface.observer = null
  }

  function disposeFileNode(node) {
    if (!node || typeof node.querySelectorAll !== 'function') return
    for (const thumbnail of Array.from(node.querySelectorAll('img'))) {
      releaseFileThumbnail(thumbnail, window.URL)
    }
  }

  function resetFileSurface(area, html = '') {
    const surface = getFileSurface(area)
    disconnectFileSurfaceObserver(surface)
    if (surface.items) {
      for (const node of Array.from(surface.items.children || [])) disposeFileNode(node)
    }
    surface.layout = ''
    surface.items = null
    surface.itemsById = new Map()
    surface.sentinel = null
    area.innerHTML = html
    return surface
  }

  function ensureFileSurfaceItems(area, layout) {
    const surface = getFileSurface(area)
    bindFileSurfaceEvents(area)
    if (surface.layout === layout && surface.items && surface.items.parentNode) return surface
    resetFileSurface(area)
    surface.layout = layout
    if (layout === 'grid') {
      surface.items = document.createElement('div')
      surface.items.className = 'grid'
      surface.items.dataset.fileItems = 'grid'
      area.appendChild(surface.items)
    } else {
      const head = elementFromHtml(__i18nRuntime.t("copy.d6efc62563ec"))
      surface.items = document.createElement('div')
      surface.items.className = 'file-item-rows'
      surface.items.dataset.fileItems = 'list'
      area.append(head, surface.items)
    }
    return surface
  }

  function reconcileFileSurface(area, list, layout) {
    const surface = ensureFileSurfaceItems(area, layout)
    const htmlFor = layout === 'grid' ? tileHTML : rowHTML
    reconcileFileNodes(surface.items, list, {
      keyFor: (file) => file.id,
      fingerprintFor: (file) => htmlFor(file),
      createNode: (file) => elementFromHtml(htmlFor(file)),
      disposeNode: disposeFileNode,
    })
    surface.itemsById = new Map(list.map((file) => [String(file.id), file]))
    return surface
  }

  function fileEventRow(area, event) {
    const target = event && event.target
    const row = target && typeof target.closest === 'function' ? target.closest('[data-file-id]') : null
    return row && area.contains(row) ? row : null
  }

  function fileMoreControl(area, fileId) {
    const row = $$('[data-file-id]', area).find((node) => String(node.dataset.fileId) === String(fileId))
    return row ? $('[data-more]', row) : null
  }

  function bindFileSurfaceEvents(area) {
    if (boundFileAreas.has(area)) return
    boundFileAreas.add(area)
    const fileFor = (row) => {
      const surface = getFileSurface(area)
      return surface.itemsById.get(row.dataset.fileId) || null
    }
    area.addEventListener('click', (event) => {
      const row = fileEventRow(area, event)
      if (!row) return
      const file = fileFor(row)
      if (!file) return
      const more = event.target.closest('[data-more]')
      if (more && state.selection.has(file.id)) renderSelectionToolbar()
      else handleFileSelection(file, event, visibleSelectionItems())
      if (more) {
        event.stopPropagation()
        openContext(event.clientX, event.clientY, file, fileMoreControl(area, file.id))
      }
    })
    area.addEventListener('dblclick', (event) => {
      const row = fileEventRow(area, event)
      const file = row && fileFor(row)
      if (file && !event.target.closest('[data-more]') && state.selection.size === 1) openFile(file)
    })
    area.addEventListener('contextmenu', (event) => {
      const row = fileEventRow(area, event)
      const file = row && fileFor(row)
      if (!file) return
      event.preventDefault()
      if (!state.selection.has(file.id)) handleFileSelection(file, event, visibleSelectionItems())
      openContext(event.clientX, event.clientY, file, fileMoreControl(area, file.id))
    })
    area.addEventListener('error', (event) => {
      const thumbnail = event.target
      if (!thumbnail || !thumbnail.dataset || !('fileThumbnail' in thumbnail.dataset) || !area.contains(thumbnail)) return
      releaseFileThumbnail(thumbnail, window.URL)
      thumbnail.remove()
    }, true)
  }

  function renderFileLoadMore(area, surface, options = {}) {
    disconnectFileSurfaceObserver(surface)
    if (surface.sentinel && surface.sentinel.parentNode) surface.sentinel.remove()
    surface.sentinel = null
    if (!options.hasNext || typeof options.load !== 'function') return
    const sentinel = document.createElement('div')
    sentinel.className = 'load-more'
    sentinel.innerHTML = `<button class="btn load-more-btn">${icon('download')}${__i18nRuntime.t("copy.3a0fab4978fb")}</button>`
    surface.sentinel = sentinel
    area.appendChild(sentinel)
    const button = $('.load-more-btn', sentinel)
    if (button) button.onclick = options.load
    if (options.auto && 'IntersectionObserver' in window) {
      surface.observer = new IntersectionObserver((entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return
        disconnectFileSurfaceObserver(surface)
        options.load()
      }, { rootMargin: '400px' })
      surface.observer.observe(sentinel)
    }
  }

  function renderFiles() {
    renderSelectionToolbar()
    renderCrumbs()
    renderBadges()
    const area = $('#fileArea')
    const count = $('#filesCount')
    if (!area) return
    const list = filteredFiles()
    if (count) count.textContent = state.busy ? __i18nRuntime.t("copy.1d08846f05c5") : `${list.length} ${__i18nRuntime.t("copy.64728a772742")}`
    if (state.busy) {
      resetFileSurface(area, emptyHTML('cloud', __i18nRuntime.t("copy.3667cb105a26"), __i18nRuntime.t("copy.97f04d2fee1b")))
      return
    }
    if (!list.length) {
      const searchBody = state.searchMessage || __i18nRuntime.t("copy.42fef6fbe4f3")
      resetFileSurface(area, emptyHTML(
        'inbox',
        state.searchBusy ? __i18nRuntime.t("copy.c80b60a84be8") : (state.query && state.searchMessage ? __i18nRuntime.t("copy.46af2417c4e9") : (state.query ? __i18nRuntime.t("copy.a4d86f59a374") : __i18nRuntime.t("copy.6d564b027a4c"))),
        state.searchBusy ? __i18nRuntime.t("copy.de1ce9df3aff") : (state.query ? searchBody : __i18nRuntime.t("copy.f3bf6f33e873"))
      ))
      return
    }
    const surface = reconcileFileSurface(area, list, state.layout)
    const previousSource = area.querySelector('[data-search-source]')
    if (previousSource) previousSource.remove()
    if (state.searchSource === 'local') {
      const banner = document.createElement('div')
      banner.dataset.searchSource = 'local'
      banner.className = 'search-source-banner'
      banner.textContent = state.searchMessage || __i18nRuntime.t("phase11.localSource")
      area.prepend(banner)
    }
    const searchMode = !!state.query.trim()
    const hasNextPage = searchMode ? state.searchNextOffset !== null : !!state.filesNextPage
    renderFileLoadMore(area, surface, {
      hasNext: hasNextPage,
      load: searchMode ? loadMoreSearch : loadMoreFiles,
      auto: true,
    })
  }

  function openFile(file) {
    if (isFolder(file)) {
      closeFileBrowserMenus()
      if (state.mode === 'files') rememberFolderView()
      state.parentId = file.id
      state.crumbs = state.mode === 'files'
        ? state.crumbs.concat({ id: file.id, name: file.name })
        : [{ id: '', name: __i18nRuntime.t("copy.5bb6c29d6e3b") }, { id: file.id, name: file.name }]
      clearSelection(false)
      state.query = ''
      const input = $('#searchInput')
      if (input) input.value = ''
      if (state.mode !== 'files') setMode('files')
      else loadFiles({ preferCache: true, resetScroll: true })
      return
    }
    if (isImage(file) || isVideo(file)) {
      openMediaWindow(file)
      return
    }
    if (isArchive(file)) {
      const generation = ++state.decompressGeneration
      if (state.decompressController) state.decompressController.abort()
      state.decompressController = new AbortController()
      const decompressRequestId = `${generation}-${Date.now()}`
      state.decompressRequestId = decompressRequestId
      invoke('cloud', 'decompressList', file.id, '').then((result) => {
        if (generation !== state.decompressGeneration) return
        if (!result || !result.ok) {
          toast(__i18nRuntime.t("phase10.archiveDownload"), true)
          queueDownload(file)
        } else {
          const entries = result.value && result.value.entries || []
          const box = $('#decompressEntries')
          if (box) box.innerHTML = entries.map(entry => `<label><input type="checkbox" data-decompress-index="${Number(entry.index)}" checked /> ${esc(entry.name)}</label>`).join('')
          const status = $('#decompressStatus'); if (status) status.textContent = `${entries.length} entries`
          const start = $('#decompressStart')
          if (start) start.onclick = () => invoke('cloud', 'decompressStart', file.id, $$('[data-decompress-index]:checked').map(input => Number(input.dataset.decompressIndex)), state.parentId).then(async (started) => {
            if (generation !== state.decompressGeneration) return
            if (!started || !started.ok) { toast(__i18nRuntime.t("phase13.error"), false); return }
            const progress = await invoke('cloud', 'decompressProgress', started.value && started.value.taskId || started.taskId, decompressRequestId)
            if (generation !== state.decompressGeneration) return
            toast(progress && progress.ok && progress.value && progress.value.state === 'COMPLETE' ? __i18nRuntime.t("phase13.started") : __i18nRuntime.t("phase13.error"), !!(progress && progress.ok))
          })
          openDialog('dlg-decompress')
        }
      })
      return
    }
    queueDownload(file)
  }

  async function showFileDetails(file) {
    if (!file || !file.id) return
    const result = await invoke('client', 'getFileDetail', file.id)
    const body = $('#fileDetailsBody')
    if (!result || !result.ok) {
      toast(__i18nRuntime.t("phase10.detailsError"), false)
      return
    }
    const detail = result.value || result
    if (body) body.innerHTML = [
      [__i18nRuntime.t("phase10.name"), detail.name], [__i18nRuntime.t("phase10.size"), fmtSize(detail.size)],
      [__i18nRuntime.t("phase10.type"), detail.mimeType || detail.kind], [__i18nRuntime.t("phase10.created"), detail.createdTime || detail.created],
      [__i18nRuntime.t("phase10.modified"), detail.modifiedTime || detail.modified], [__i18nRuntime.t("phase10.location"), detail.parentName || detail.parentId],
      [__i18nRuntime.t("phase10.source"), detail.source],
    ].map(([label, value]) => `<div class="detail"><b>${esc(label)}</b>: ${esc(value || '—')}</div>`).join('')
    openDialog('dlg-file-details')
  }

  async function openMediaWindow(file) {
    if (!file || !window.pikpak || typeof window.pikpak.openMediaViewer !== 'function') {
      toast(__i18nRuntime.t("copy.e2c3f7cad2de"), false)
      return
    }
    try {
      const mediaItems = (state.mode === 'files' ? filteredFiles() : activeList())
        .filter((item) => item && !isFolder(item) && (isImage(item) || isVideo(item)))
      if (!mediaItems.some((item) => item.id === file.id)) mediaItems.unshift(file)
      const result = await window.pikpak.openMediaViewer(file, mediaItems)
      if (!result || !result.ok) toast((result && result.reason) || __i18nRuntime.t("copy.aa5a3016351d"), false)
    } catch (err) {
      toast(err && err.message ? err.message : String(err), false)
    }
  }

  let downloadConfirmPending = null
  let downloadConfirmPath = ''

  function renderDownloadConfirm() {
    const overlay = $('#dlg-download-confirm')
    const pathNode = $('#downloadConfirmPath')
    if (pathNode) pathNode.textContent = downloadConfirmPath || __i18nRuntime.t("copy.b8d755809cd9")
    if (overlay) overlay.classList.toggle('show', !!downloadConfirmPending)
  }

  function requestDownloadConfirmation(downloadPath) {
    if (downloadConfirmPending) return Promise.resolve(null)
    downloadConfirmPath = String(downloadPath || '')
    renderDownloadConfirm()
    return new Promise((resolve) => {
      downloadConfirmPending = { resolve }
      renderDownloadConfirm()
    })
  }

  function settleDownloadConfirmation(answer) {
    if (!downloadConfirmPending) return
    const pending = downloadConfirmPending
    downloadConfirmPending = null
    renderDownloadConfirm()
    pending.resolve(answer)
  }

  async function queueDownload(file) {
    if (!file) return
    const result = await runMutation(async () => {
      const settings = await checked(() => invoke('settings', 'get'))
      let downloadPath = String(settings && settings.downloadPath || '')
      if (!downloadPath) {
        const chosen = await checked(() => invoke('transfers', 'pickDownloadDirectory'))
        if (chosen) await checked(() => invoke('transfers', 'setDownloadDirectory', chosen))
        downloadPath = String(chosen || '')
        if (!downloadPath) return { ok: false, reason: __i18nRuntime.t("copy.b8d755809cd9") }
      }
      const preferences = settings && settings.preferences ? settings.preferences : {}
      if (preferences.askDownloadPath !== false) {
        const answer = await requestDownloadConfirmation(downloadPath)
        if (!answer || !answer.confirmed) return { ok: false, reason: __i18nRuntime.t("copy.cc9633e93f9e") }
        if (answer.skip) await checked(() => invoke('settings', 'set', 'askDownloadPath', false))
      }
      if (isFolder(file)) {
        // Switch to the transfer surface before the Main walk starts so its
        // incremental entry deltas are visible while later files resolve.
        setMode('downloads')
        const result = await invoke('transfers', 'downloadFolder', file.id, file.name)
        if (!result || !result.ok) return result
        return result
      }
      const resolved = await checked(() => invoke('client', 'resolveFileUrl', file.id))
      const directUrl = typeof resolved === 'string' ? resolved : resolved.url
      return invoke('transfers', 'downloadUrl', file.id, file.name, directUrl)
    }, async () => {
      setMode('downloads')
    }, __i18nRuntime.t("copy.4beba62e3a8b"))
    const folderResult = result && result.failedCount ? result : null
    if (folderResult && folderResult.failedCount) {
      toast(`${__i18nRuntime.t("copy.7def193a1b27")} ${folderResult.queued || 0} ${__i18nRuntime.t("copy.6218629ae24a")}，${folderResult.failedCount} ${__i18nRuntime.t("copy.5ed0780c273f")}`, false)
    }
  }

  function renderTrash() {
    renderSelectionToolbar()
    renderBadges()
    const emptyTrashBtn = $('#emptyTrashBtn')
    // Nothing to empty means nothing to send; this also keeps deleteFiles([])
    // off the wire entirely.
    if (emptyTrashBtn) emptyTrashBtn.disabled = state.busy || (!state.trash.length && !state.trashNextPage)
    const area = $('#trashArea')
    if (!area) return
    if (state.busy) {
      area.innerHTML = emptyHTML('trash', __i18nRuntime.t("copy.3667cb105a26"), __i18nRuntime.t("copy.28b3c1a6f825"))
      return
    }
    if (!state.trash.length) {
      area.innerHTML = emptyHTML('trash', __i18nRuntime.t("copy.fecda037ea2a"), __i18nRuntime.t("copy.854b9db29b93"))
      return
    }
    area.innerHTML = `<div class="grid">${state.trash.map(tileHTML).join('')}</div>`
    bindTrashRows(area)
    if (state.trashNextPage) {
      const sentinel = document.createElement('div')
      sentinel.className = 'load-more'
      sentinel.innerHTML = `<button class="btn load-more-btn">${icon('download')}${__i18nRuntime.t("copy.3a0fab4978fb")}</button>`
      area.appendChild(sentinel)
      const btn = $('.load-more-btn', sentinel)
      if (btn) btn.onclick = loadMoreTrash
      if ('IntersectionObserver' in window) {
        const io = new IntersectionObserver((entries) => {
          if (entries.some((e) => e.isIntersecting)) {
            io.disconnect()
            loadMoreTrash()
          }
        }, { rootMargin: '400px' })
        io.observe(sentinel)
      }
    }
  }

  function bindTrashRows(area) {
    $$('[data-file-id]', area).forEach((el) => {
      const file = state.trash.find((f) => f.id === el.dataset.fileId)
      if (!file) return
      el.onclick = (e) => {
        const more = e.target.closest('[data-more]')
        if (more && state.selection.has(file.id)) renderSelectionToolbar()
        else handleFileSelection(file, e, state.trash)
        if (more) openContext(e.clientX + 8, e.clientY + 8, file, $('[data-more]', el))
      }
      el.oncontextmenu = (e) => {
        e.preventDefault()
        if (!state.selection.has(file.id)) handleFileSelection(file, e, state.trash)
        openContext(e.clientX, e.clientY, file, $('[data-more]', el))
      }
    })
  }

  function taskPhase(task) {
    const group = classifyCloudTask(task)
    if (group === 'completed') return ['s-done', __i18nRuntime.t("copy.e99b48a29bdf")]
    if (group === 'failed') return ['s-failed', __i18nRuntime.t("copy.3e3c8068bb0e")]
    if (task.phase === 'PHASE_TYPE_PAUSED') return ['s-paused', __i18nRuntime.t("copy.fcbae46bf890")]
    if (task.phase === 'PHASE_TYPE_RUNNING') return ['s-active', __i18nRuntime.t("copy.327d59b5bd11")]
    return ['s-queued', __i18nRuntime.t("copy.4dcbbcfa6154")]
  }

  function renderTasks() {
    renderBadges()
    const area = $('#tasksArea')
    if (!area) return
    if (state.taskRefreshInFlight && !state.taskRefreshLoaded) {
      area.innerHTML = emptyHTML('magnet', __i18nRuntime.t("copy.3667cb105a26"), __i18nRuntime.t("copy.ced47b4510e9"))
      return
    }
    if (!state.tasks.length) {
      area.innerHTML = emptyHTML(
        'magnet',
        state.taskRefreshError ? __i18nRuntime.t("copy.0148a093f951") : __i18nRuntime.t("copy.be6cc4829768"),
        state.taskRefreshError || __i18nRuntime.t("copy.aaa139147cd1")
      )
      return
    }
    area.innerHTML = state.tasks.map((task) => {
      const [cls, label] = taskPhase(task)
      const pct = Math.max(0, Math.min(100, Math.round((task.progress || 0) * 100)))
      const blink = cls === 's-active' ? '<span class="blink"></span>' : ''
      const detail = [task.message || '', task.size ? fmtSize(task.size) : ''].filter(Boolean).join(' · ')
      return `<div class="row-card">
        <span class="ava tl">${icon('magnet')}</span>
        <div><div class="ic-line"><span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(task.name || task.id)}</span><span class="state ${cls}">${blink}${esc(label)}</span></div>
        <div class="detail">${esc(detail || '—')}</div><div class="progress"><i style="width:${pct}%"></i></div></div>
        <div class="row-actions"><button class="mini-btn danger" data-delete-task="${esc(task.id)}">${icon('trash')}${__i18nRuntime.t("copy.3755f56f2f83")}</button></div>
      </div>`
    }).join('')
    $$('[data-delete-task]', area).forEach((b) => {
      b.onclick = () => withConfirm({
        title: __i18nRuntime.t("copy.3c399f634736"),
        body: __i18nRuntime.t("copy.9f9b29f6bc1a"),
        confirmLabel: __i18nRuntime.t("copy.3755f56f2f83"),
        options: [{ key: 'deleteCloudFile', label: __i18nRuntime.t("copy.577aac9b7811") }],
      }, (options) => runMutation(
        () => invoke('cloud', 'deleteTask', b.dataset.deleteTask, { deleteCloudFile: !!options.deleteCloudFile }),
        loadTasks,
        options.deleteCloudFile ? __i18nRuntime.t("copy.8bfc9f7e9d80") : __i18nRuntime.t("copy.b3b2ecc73081"),
        { reloadOnFailure: loadTasks }
      ))
    })
  }

  function renderShares() {
    const area = $('#sharesArea')
    if (!area) return
    const opened = state.openedShare
    if (opened) {
      const files = opened.files || []
      const selected = opened.selectedIds || new Set()
      if (opened.busy && !files.length) {
        area.innerHTML = emptyHTML('share', __i18nRuntime.t("copy.9f02735faf6b"), __i18nRuntime.t("copy.ca0141aa9a74"))
      } else if (opened.error) {
        area.innerHTML = `<button class="btn" data-share-back>${icon('up')}${__i18nRuntime.t("copy.931909ddcb0c")}</button>${emptyHTML('share', __i18nRuntime.t("copy.79caf2cc0641"), opened.error)}`
      } else {
        const rows = files.length
          ? files.map((file) => `<label class="row-card" data-share-file="${esc(file.id)}">
              <input type="checkbox" ${selected.has(file.id) ? 'checked' : ''} />
              <span class="ava">${icon(isFolder(file) ? 'folder' : fileIcon(file))}</span>
              <div><div class="ic-line"><span>${esc(file.name)}</span></div><div class="detail">${isFolder(file) ? __i18nRuntime.t("copy.46ecac29102a") : `${fmtSize(file.size)} · ${fmtDate(file.modified)}`}</div></div>
            </label>`).join('')
          : emptyHTML('inbox', __i18nRuntime.t("copy.c24250693668"), __i18nRuntime.t("copy.d352c7cd26c1"))
        area.innerHTML = `<div style="display:flex;gap:8px;align-items:center;margin-bottom:12px"><button class="btn" data-share-back>${icon('up')}${__i18nRuntime.t("copy.931909ddcb0c")}</button><b>${__i18nRuntime.t("copy.9654275a97f4")}</b><span class="count">${files.length} ${__i18nRuntime.t("copy.64728a772742")}</span></div>${rows}${opened.nextPageToken ? __i18nRuntime.t("copy.3aa022ee6e7d") : ''}`
      }
      $$('[data-share-back]', area).forEach((button) => {
        button.onclick = () => {
          state.shareRequestGeneration += 1
          state.openedShare = null
          toggleSaveShareBtn(false)
          loadShares()
        }
      })
      $$('[data-share-file]', area).forEach((row) => {
        const checkbox = $('input[type="checkbox"]', row)
        if (!checkbox) return
        checkbox.onchange = () => {
          if (checkbox.checked) selected.add(row.dataset.shareFile)
          else selected.delete(row.dataset.shareFile)
          toggleSaveShareBtn(selected.size > 0)
        }
      })
      const more = $('[data-share-more]', area)
      if (more) more.onclick = loadMoreOpenedShare
      toggleSaveShareBtn(!opened.busy && !opened.error && selected.size > 0)
      return
    }
    if (state.busy) {
      area.innerHTML = emptyHTML('share', __i18nRuntime.t("copy.3667cb105a26"), __i18nRuntime.t("copy.2aeaab3401eb"))
      return
    }
    if (!state.shares.length) {
      area.innerHTML = emptyHTML('share', __i18nRuntime.t("copy.d7d91cdb1a2b"), __i18nRuntime.t("copy.517303a5a758"))
      return
    }
    area.innerHTML = state.shares.map((share) => {
      const title = share.title || share.name || share.shareId || share.id || __i18nRuntime.t("copy.7a9243411482")
      const url = share.url || share.shareUrl || share.link || ''
      const count = share.fileCount || (share.files && share.files.length) || 0
      const shareId = share.id || share.shareId || ''
      const expiry = share.expireTime ? new Date(share.expireTime) : null
      const expired = expiry && !Number.isNaN(expiry.getTime()) && expiry.getTime() <= Date.now()
      const remaining = expiry && !expired ? `${Math.max(1, Math.ceil((expiry.getTime() - Date.now()) / 86400000))}d` : ''
      const meta = [share.createdTime ? fmtDate(share.createdTime) : '', expired ? __i18nRuntime.t("phase12.expired") : __i18nRuntime.t("phase12.active"), remaining || (expired ? '' : __i18nRuntime.t("phase12.permanent")), `${share.viewCount || 0} views`].filter(Boolean).join(' · ')
      return `<div class="row-card">
        <span class="ava">${icon('share')}</span>
        <div><div class="ic-line"><span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(title)}</span></div>
        <div class="detail">${url ? icon('link', 'icon icon-sm') : ''}<span style="font-family:var(--mono);font-size:11.5px">${esc(url || shareId)}</span><span class="dot"></span>${count} ${__i18nRuntime.t("copy.6218629ae24a")} ${meta ? ` · ${esc(meta)}` : ''}</div></div>
        <div class="row-actions">${url ? `<button class="mini-btn" data-copy="${esc(url)}">${icon('copy')}${__i18nRuntime.t("copy.4edd1d00875d")}</button>` : ''}${share.passCode ? `<button class="mini-btn" data-copy="${esc(share.passCode)}">${__i18nRuntime.t("phase12.copyPassword")}</button><button class="mini-btn" data-copy="${esc(`${url}\n${share.passCode}`)}">${__i18nRuntime.t("phase12.copyBoth")}</button>` : ''}<button class="mini-btn" data-close-share="${esc(shareId)}">${__i18nRuntime.t("phase12.closePassword")}</button><button class="mini-btn danger" data-delete-share="${esc(shareId)}">${icon('trash')}${__i18nRuntime.t("copy.3755f56f2f83")}</button></div>
      </div>`
    }).join('')
    $$('[data-copy]', area).forEach((b) => {
      b.onclick = () => {
        const write = window.pikpak && window.pikpak.writeClipboard ? window.pikpak.writeClipboard(b.dataset.copy) : Promise.reject(new Error('clipboard unavailable'))
        Promise.resolve(write).then((result) => toast(result && result.ok === false ? __i18nRuntime.t("phase12.copyManually") : __i18nRuntime.t("copy.3e1facb3b12a"), !(result && result.ok === false))).catch(() => toast(__i18nRuntime.t("phase12.copyManually"), false))
      }
    })
    $$('[data-close-share]', area).forEach((b) => {
      b.onclick = () => runMutation(() => invoke('client', 'shareUpdate', b.dataset.closeShare, ''), loadShares, __i18nRuntime.t("phase12.passwordClosed"))
    })
    $$('[data-delete-share]', area).forEach((b) => {
      b.onclick = () => withConfirm({
        title: __i18nRuntime.t("copy.ff89aa8dd7b8"),
        body: __i18nRuntime.t("copy.84d5dcfe83c3"),
        confirmLabel: __i18nRuntime.t("copy.7c5f8136a732"),
      }, () => runMutation(() => invoke('client', 'shareBatchDelete', [b.dataset.deleteShare]), loadShares, __i18nRuntime.t("copy.3d7817b6120d")))
    })
  }

  function normalizeTransfer(item) {
    return {
      id: item.id || '',
      name: item.name || __i18nRuntime.t("copy.caafa77bee06"),
      direction: item.direction || 'down',
      state: item.state || 'queued',
      phase: item.phase || 'queued',
      done: Number(item.done || 0),
      total: Number(item.total || 0),
      progress: Number(item.progress || 0),
      speed: Number(item.speed || 0),
      eta: Number(item.eta == null ? -1 : item.eta),
      error: item.error || '',
    }
  }

  function transferStateMeta(stateName) {
    if (stateName === 'running') return ['s-active', __i18nRuntime.t("copy.cb2170d2cbc1")]
    if (stateName === 'finished') return ['s-done', __i18nRuntime.t("copy.e99b48a29bdf")]
    if (stateName === 'paused') return ['s-paused', __i18nRuntime.t("copy.fcbae46bf890")]
    if (stateName === 'failed') return ['s-failed', __i18nRuntime.t("copy.3e3c8068bb0e")]
    if (stateName === 'canceled') return ['s-paused', __i18nRuntime.t("copy.a5ffdc95eeb0")]
    return ['s-queued', __i18nRuntime.t("copy.4dcbbcfa6154")]
  }

  function fmtEta(seconds) {
    if (seconds == null || seconds < 0) return ''
    if (seconds < 60) return `${seconds}s`
    const m = Math.floor(seconds / 60)
    const s = seconds % 60
    return s ? `${m}m ${s}s` : `${m}m`
  }

  function transferDetail(t) {
    const parts = [`${fmtSize(t.done)} / ${fmtSize(t.total)}`]
    if (t.speed > 0) parts.push(`${fmtSize(t.speed)}/s`)
    const eta = fmtEta(t.eta)
    if (eta) parts.push(`${__i18nRuntime.t("copy.f37c034a97bb")} ${eta}`)
    if (t.error) parts.push(t.error)
    return parts.join(' · ')
  }

  function transferFloatTitle(tab) {
    if (tab === 'upload') return __i18nRuntime.t("copy.16367f3d8ae3")
    if (tab === 'completed') return __i18nRuntime.t("copy.c2c792553039")
    return __i18nRuntime.t("copy.9a441a40fa38")
  }

  function localTransferSurfaceVisible() {
    return state.mode === 'downloads' && state.transferTab !== 'offline'
  }

  function transferSurfaceVisible() {
    return localTransferSurfaceVisible() || state.transferFloatOpen
  }

  function elementFromHtml(html) {
    const template = document.createElement('template')
    template.innerHTML = String(html || '').trim()
    return template.content.firstElementChild
  }

  function reconcileTransferHtml(container, items, keyFor, htmlFor) {
    return reconcileKeyedRows(container, items, {
      keyFor,
      keyFromNode: (node) => node.dataset.transferKey,
      render: (item, current, key) => {
        const html = htmlFor(item)
        if (current && current.dataset.transferFingerprint === html) return current
        const next = elementFromHtml(html)
        next.dataset.transferKey = key
        next.dataset.transferFingerprint = html
        return next
      },
    })
  }

  function transferFloatEmpty(tab) {
    if (tab === 'upload') return ['upload', __i18nRuntime.t("copy.5c83a0408608")]
    if (tab === 'completed') return ['check', __i18nRuntime.t("copy.3e4202d10f9b")]
    return ['link', __i18nRuntime.t("copy.bcd381d9b8b4")]
  }

  function transferFloatRows(model, tab) {
    if (tab === 'upload') return model.upload
    if (tab === 'completed') return model.completed
    return model.cloud
  }

  function clampTransferFloatLimits(model) {
    for (const tab of ['cloud', 'upload', 'completed']) {
      const rowCount = transferFloatRows(model, tab).length
      const maximum = Math.max(100, rowCount)
      state.transferFloatLimits[tab] = Math.max(100, Math.min(state.transferFloatLimits[tab], maximum))
    }
  }

  function transferFloatRowHtml(item, tab) {
    if (tab === 'cloud') {
      const [cls, label] = taskPhase(item)
      const pct = Math.max(0, Math.min(100, Math.round((Number(item.progress) || 0) * 100)))
      const detail = [item.size ? fmtSize(item.size) : '', label].filter(Boolean).join(' · ')
      return `<div class="tf-row">
        <span class="tf-ava cloud">${icon('magnet', 'icon icon-sm')}</span>
        <div class="tf-main"><div class="tf-name" title="${esc(item.name || item.id)}">${esc(item.name || item.id)}</div><div class="tf-detail">${esc(detail || __i18nRuntime.t("copy.4dcbbcfa6154"))}</div><div class="progress"><i class="${cls === 's-done' ? 'done' : ''}" style="width:${pct}%"></i></div></div>
        <span class="tf-state ${cls}">${esc(label)}</span>
      </div>`
    }
    if (tab === 'completed') {
      const dirIcon = item.kind === 'cloud' ? 'folder' : (item.direction === 'up' ? 'upload' : 'download')
      const dirClass = item.kind === 'cloud' ? 'cloud' : (item.direction === 'up' ? 'up' : 'down')
      const detail = [item.total ? fmtSize(item.total) : '', item.source].filter(Boolean).join(' · ')
      return `<div class="tf-row">
        <span class="tf-ava ${dirClass}">${icon(dirIcon, 'icon icon-sm')}</span>
        <div class="tf-main"><div class="tf-name" title="${esc(item.name || item.id)}">${esc(item.name || item.id)}</div><div class="tf-detail">${esc(detail || __i18nRuntime.t("copy.e99b48a29bdf"))}</div></div>
        <span class="tf-state s-done">${__i18nRuntime.t("copy.e99b48a29bdf")}</span>
      </div>`
    }
    const [cls, stateLabel] = transferStateMeta(item.state)
    const pct = Math.max(0, Math.min(100, Math.round((item.progress || 0) * 100)))
    return `<div class="tf-row">
      <span class="tf-ava up">${icon('upload', 'icon icon-sm')}</span>
      <div class="tf-main"><div class="tf-name" title="${esc(item.name || item.id)}">${esc(item.name || item.id)}</div><div class="tf-detail">${esc(transferDetail(item) || stateLabel)}</div><div class="progress"><i class="${cls === 's-done' ? 'done' : ''}" style="width:${pct}%"></i></div></div>
      <span class="tf-state ${cls}">${esc(stateLabel)}</span>
    </div>`
  }

  function renderTransferFloat() {
    const chip = $('#transferFloatChip')
    const chipCount = $('#transferFloatChipCount')
    const panel = $('#transferFloat')
    const body = $('#transferFloatBody')
    const title = $('#transferFloatTitle')
    const model = buildTransferCenterModel(state.tasks, state.transfers)
    clampTransferFloatLimits(model)
    if (chip) chip.hidden = state.transferFloatOpen
    if (chipCount) chipCount.textContent = String(model.counts.chip)
    if (panel) panel.hidden = !state.transferFloatOpen
    if (!panel || !body) return
    const tab = state.transferFloatTab
    const rows = transferFloatRows(model, tab)
    const windowed = visibleTransferRows(rows, state.transferFloatLimits[tab])
    if (title) title.textContent = transferFloatTitle(tab)
    const del = $('#transferFloatDelete')
    if (del) {
      del.hidden = tab !== 'completed' || model.counts.completed === 0
      del.disabled = state.transferFloatClearBusy
    }
    const refresh = $('#transferFloatRefresh')
    if (refresh) {
      const providerBusy = tab !== 'upload' && !!state.taskRefreshInFlight
      refresh.disabled = providerBusy || state.busy || state.transferFloatClearBusy
    }
    for (const [key, id] of Object.entries({ cloud: '#tfDownCount', upload: '#tfUpCount', completed: '#tfDoneCount' })) {
      const el = $(id)
      if (el) el.textContent = String(model.counts[key])
    }
    $$('[data-transfer-float-tab]').forEach((button) => {
      button.classList.toggle('active', button.dataset.transferFloatTab === tab)
      button.setAttribute('aria-selected', button.dataset.transferFloatTab === tab ? 'true' : 'false')
    })
    const surface = ensureTransferFloatSurface(body)
    const showError = !!state.taskRefreshError && (tab === 'cloud' || tab === 'completed')
    surface.error.hidden = !showError
    if (showError) surface.errorText.textContent = state.taskRefreshError
    reconcileTransferHtml(
      surface.rows,
      windowed.rows,
      (item) => `${tab}:${item.kind || item.direction || 'item'}:${item.id}`,
      (item) => transferFloatRowHtml(item, tab),
    )
    surface.rows.hidden = windowed.rows.length === 0
    const showEmpty = windowed.rows.length === 0 && !(tab === 'cloud' && model.counts.cloudFailed > 0)
    surface.empty.hidden = !showEmpty
    if (showEmpty) {
      const [emptyIcon, label] = transferFloatEmpty(tab)
      if (surface.empty.dataset.emptyKind !== tab) {
        surface.empty.dataset.emptyKind = tab
        surface.emptyArt.innerHTML = icon(emptyIcon)
        surface.emptyText.textContent = label
      }
    }
    surface.failed.hidden = tab !== 'cloud' || model.counts.cloudFailed === 0
    surface.failedText.textContent = `${__i18nRuntime.t("copy.323aed405b71")}（${model.counts.cloudFailed}）`
    surface.more.hidden = !windowed.hasMore
    surface.more.textContent = `${__i18nRuntime.t("copy.3a0fab4978fb")}（${windowed.visible} / ${windowed.total}）`
  }

  function ensureTransferFloatSurface(body) {
    let rows = $('[data-transfer-float-rows]', body)
    if (!rows) {
      body.innerHTML = `<div class="tf-error" data-transfer-float-error hidden>${icon('x', 'icon icon-sm')}<span></span></div><div class="tf-list" data-transfer-float-rows></div><div class="tf-empty" data-transfer-float-empty hidden><div class="tf-empty-art"></div><div data-transfer-empty-text></div></div><button class="tf-failed" data-transfer-failed hidden>${icon('more', 'icon icon-sm')}<span></span>${icon('chev-r', 'icon icon-sm')}</button><button class="tf-more" data-transfer-more hidden></button>`
      body.onclick = (event) => {
        if (event.target.closest('[data-transfer-failed]')) {
          state.transferFloatOpen = false
          stopTaskPoll()
          setMode('downloads')
          state.transferTab = 'offline'
          renderTransfers()
          void loadTasks()
          return
        }
        if (event.target.closest('[data-transfer-more]')) {
          const tab = state.transferFloatTab
          const model = buildTransferCenterModel(state.tasks, state.transfers)
          const count = transferFloatRows(model, tab).length
          state.transferFloatLimits[tab] = nextTransferRowLimit(state.transferFloatLimits[tab], count)
          renderTransferFloat()
        }
      }
      rows = $('[data-transfer-float-rows]', body)
    }
    const error = $('[data-transfer-float-error]', body)
    const empty = $('[data-transfer-float-empty]', body)
    const failed = $('[data-transfer-failed]', body)
    return {
      rows,
      error,
      errorText: $('span', error),
      empty,
      emptyArt: $('.tf-empty-art', empty),
      emptyText: $('[data-transfer-empty-text]', empty),
      failed,
      failedText: $('span', failed),
      more: $('[data-transfer-more]', body),
    }
  }

  function transferRowHtml(t) {
    const [cls, label] = transferStateMeta(t.state)
    const pct = Math.max(0, Math.min(100, Math.round((t.progress || 0) * 100)))
    const canToggle = ['running', 'paused', 'failed'].includes(t.state)
    const toggleLabel = t.state === 'failed' ? __i18nRuntime.t("copy.e2d53a6d3a6a") : (t.state === 'paused' ? __i18nRuntime.t("copy.1fc1afc5c55e") : __i18nRuntime.t("copy.130448bce675"))
    const toggleIcon = t.state === 'failed' ? 'refresh' : (t.state === 'paused' ? 'play' : 'pause')
    const canCancel = ['queued', 'running', 'paused'].includes(t.state)
    const controlPending = !!transferControlRunner && transferControlRunner.isPending(t.id)
    const removeAttributes = controlPending ? ' disabled aria-busy="true"' : ''
    const controlAttributes = controlPending ? ' disabled aria-busy="true"' : ''
    const dirClass = t.direction === 'up' ? 'up' : 'down'
    const dirIcon = t.direction === 'up' ? 'upload' : 'download'
    const canReveal = t.direction === 'down' && t.state === 'finished'
    return `<div class="row-card">
      <span class="ava ${dirClass}">${icon(dirIcon)}</span>
      <div><div class="ic-line"><span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(t.name)}</span><span class="state ${cls}">${t.state === 'running' ? '<span class="blink"></span>' : ''}${label}</span></div>
      <div class="detail">${esc(transferDetail(t))}</div><div class="progress"><i class="${t.state === 'finished' ? 'done' : ''}" style="width:${pct}%"></i></div></div>
      <div class="row-actions">${canReveal ? `<button class="mini-btn" data-transfer-reveal="${esc(t.id)}">${icon('folder')}${__i18nRuntime.t("copy.c342fa9cee4a")}</button>` : ''}${canToggle ? `<button class="mini-btn" data-transfer-toggle="${esc(t.id)}"${controlAttributes}>${icon(toggleIcon)}${toggleLabel}</button>` : ''}${canCancel ? `<button class="mini-btn danger" data-transfer-cancel="${esc(t.id)}"${controlAttributes}>${icon('x')}${__i18nRuntime.t("copy.4d0b4688c787")}</button>` : ''}<button class="mini-btn danger" data-transfer-remove="${esc(t.id)}"${removeAttributes}>${icon('trash')}${__i18nRuntime.t("copy.3755f56f2f83")}</button></div>
    </div>`
  }

  function ensureLocalTransferSurface(area) {
    let rows = $('[data-local-transfer-rows]', area)
    if (!rows) {
      area.innerHTML = '<div data-local-transfer-empty></div><div data-local-transfer-rows></div>'
      area.onclick = (event) => {
        const reveal = event.target.closest('[data-transfer-reveal]')
        if (reveal) {
          const id = reveal.dataset.transferReveal
          void invoke('transfers', 'revealInFolder', id).then((res) => {
            if (!res || !res.ok) toast((res && res.reason) || __i18nRuntime.t("copy.d9776b26ef89"), false)
          })
          return
        }
        const toggle = event.target.closest('[data-transfer-toggle]')
        if (toggle) {
          const item = state.transfers.find((transfer) => transfer.id === toggle.dataset.transferToggle)
          if (!item) return
          const method = item.state === 'running' ? 'pause' : 'resume'
          const message = item.state === 'failed' ? __i18nRuntime.t("copy.b9e8b5ad10a3") : (item.state === 'paused' ? __i18nRuntime.t("copy.e7d9e265c607") : __i18nRuntime.t("copy.726ccfa08de9"))
          void transferControlRunner.run(method, item.id, message)
          return
        }
        const cancel = event.target.closest('[data-transfer-cancel]')
        if (cancel) {
          const id = cancel.dataset.transferCancel
          void withConfirm({
            title: __i18nRuntime.t("copy.2301258a2df8"),
            body: __i18nRuntime.t("copy.1202d83d4685"),
            confirmLabel: __i18nRuntime.t("copy.965b34119adf"),
          }, () => transferControlRunner.run('cancel', id, __i18nRuntime.t("copy.f93b6b265183")))
          return
        }
        const remove = event.target.closest('[data-transfer-remove]')
        if (remove) {
          const id = remove.dataset.transferRemove
          const item = state.transfers.find((transfer) => transfer.id === id)
          // Only a download produces a file this app owns and may delete.
          const options = item && item.direction !== 'up'
            ? [{ key: 'deleteLocalFile', label: __i18nRuntime.t("copy.e00bb965cdb0") }]
            : []
          const stopsTransfer = item && ['queued', 'running', 'paused'].includes(item.state)
          void withConfirm({
            title: __i18nRuntime.t("copy.6d22232d6730"),
            body: stopsTransfer ? __i18nRuntime.t("copy.668303d2bfcc") : __i18nRuntime.t("copy.8f52f8ad2b63"),
            confirmLabel: __i18nRuntime.t("copy.3755f56f2f83"),
            options,
          }, (values) => removeTransferRecord(id, !!values.deleteLocalFile))
        }
      }
      rows = $('[data-local-transfer-rows]', area)
    }
    return { rows, empty: $('[data-local-transfer-empty]', area) }
  }

  // Deleting a record is best-effort about the file: the record always goes,
  // and a file that survived is reported rather than glossed over.
  async function removeTransferRecord(id, deleteLocalFile) {
    const res = await invoke('transfers', 'remove', id, { deleteLocalFile })
    if (!res || !res.ok) {
      toast((res && res.reason) || __i18nRuntime.t("copy.bb2d09a76c79"), false)
      return
    }
    const value = res.value || {}
    let message = __i18nRuntime.t("copy.46508ed15141")
    if (deleteLocalFile && value.localFileError) {
      message = `${__i18nRuntime.t("copy.46508ed15141")}，${__i18nRuntime.t("copy.b32c29ca7023")}（${value.localFileError}）`
    } else if (deleteLocalFile && value.localFileDeleted) {
      message = __i18nRuntime.t("copy.4428acfa2f78")
    }
    // Keep the mutation result truthful even if a follow-up snapshot fails.
    try {
      if (transferProjection) await transferProjection.synchronize()
      else await loadTransfers()
    } catch (err) {
      toast(`${message}，${__i18nRuntime.t("copy.796c4b63a490")}：${err && err.message ? err.message : String(err)}`, false)
      return
    }
    toast(message, !value.localFileError)
  }

  function renderTransfers() {
    renderBadges()
    if (state.transferFloatOpen) renderTransferFloat()
    $$('[data-transfer-tab]').forEach((button) => {
      button.classList.toggle('active', button.dataset.transferTab === state.transferTab)
    })
    const transferArea = $('#transfersArea')
    const taskPane = $('#tasksPane')
    if (transferArea) transferArea.hidden = state.transferTab === 'offline'
    if (taskPane) taskPane.hidden = state.transferTab !== 'offline'
    if (state.transferTab === 'offline') {
      renderTasks()
      return
    }
    const area = $('#transfersArea')
    const sub = $('#transfersSub')
    const transfers = state.transfers.filter((item) => state.transferTab === 'uploads'
      ? item.direction === 'up'
      : item.direction !== 'up')
    const active = transfers.filter((t) => t.state === 'running').length
    if (sub) sub.textContent = `${active} ${__i18nRuntime.t("copy.e121630cc2e5")} · ${__i18nRuntime.t("copy.3b6ef811b85a")} ${transfers.length} ${__i18nRuntime.t("copy.64728a772742")}`
    if (!area) return
    const surface = ensureLocalTransferSurface(area)
    if (state.busy && state.mode === 'downloads' && !transfers.length) {
      surface.empty.hidden = false
      surface.rows.hidden = true
      surface.empty.innerHTML = emptyHTML('download', __i18nRuntime.t("copy.3667cb105a26"), __i18nRuntime.t("copy.11e483b1a324"))
      return
    }
    if (!transfers.length) {
      surface.empty.hidden = false
      surface.rows.hidden = true
      surface.empty.innerHTML = emptyHTML(
        state.transferTab === 'uploads' ? 'upload' : 'download',
        state.transferTab === 'uploads' ? __i18nRuntime.t("copy.34d85192cc6e") : __i18nRuntime.t("copy.6c25c6791f24"),
        state.transferTab === 'uploads' ? __i18nRuntime.t("copy.61356ae27b86") : __i18nRuntime.t("copy.d82ac7ce7d17")
      )
      return
    }
    surface.empty.hidden = true
    surface.rows.hidden = false
    reconcileTransferHtml(surface.rows, transfers, (transfer) => transfer.id, transferRowHtml)
  }

  function setMode(mode) {
    const nextMode = PRIMARY_MODES.has(mode) ? mode : 'files'
    if (nextMode !== 'files' && state.decompressController) { state.decompressGeneration += 1; state.decompressController.abort(); if (state.decompressRequestId) invoke('cloud', 'decompressCancel', state.decompressRequestId); state.decompressController = null; state.decompressRequestId = '' }
    closeFileBrowserMenus()
    if (state.mode === 'files' && (state.files.length || state.filesNextPage || state.folderViews.has(folderViewKey(state.parentId)))) {
      rememberFolderView()
    }
    state.mode = nextMode
    if (nextMode !== 'files') {
      state.fileRequestGeneration += 1
      state.filePageInFlight = ''
      state.searchRequestGeneration += 1
      state.searchPageInFlight = ''
    }
    state.collectionRequestGeneration += 1
    state.collectionPageInFlight = ''
    state.historyRequestGeneration += 1
    clearSelection(false)
    $$('.nav-item[data-nav]').forEach((n) => n.classList.toggle('active', n.dataset.nav === nextMode))
    const panelForMode = {
      files: 'panel-files',
      recent: 'panel-collection',
      starred: 'panel-collection',
      trash: 'panel-trash',
      shares: 'panel-shares',
      downloads: 'panel-transfers',
      history: 'panel-history',
    }
    $$('.content > .panel').forEach((panel) => panel.classList.toggle('active', panel.id === panelForMode[nextMode]))
    const up = $('#upBtn')
    const crumb = $('#crumb')
    if (nextMode !== 'files') {
      if (up) up.disabled = true
      if (crumb) crumb.innerHTML = `<span class="here">${esc(modeLabel(nextMode))}</span>`
    }
    const newFolder = $('#newFolderBtn')
    const upload = $('#uploadBtn')
    const uploadWrap = $('#uploadWrap')
    if (newFolder) newFolder.hidden = nextMode !== 'files'
    if (uploadWrap) uploadWrap.hidden = nextMode !== 'files'
    if (upload) upload.disabled = state.busy || state.uploadBusy
    if (nextMode === 'files') {
      if (state.query.trim()) runSearch(state.query)
      else loadFiles({ preferCache: true })
    }
    else if (nextMode === 'recent' || nextMode === 'starred') loadCollection(false)
    else if (nextMode === 'trash') loadTrash()
    else if (nextMode === 'history') loadHistory()
    else if (nextMode === 'shares') {
      if (state.openedShare) renderShares()
      else loadShares()
    }
    else {
      state.transferTab = 'downloads'
      if (!transferProjection || !transferProjection.render()) renderTransfers()
    }
  }

  async function checked(call) {
    const res = await call()
    if (!res || !res.ok) {
      const error = new Error((res && res.reason) || __i18nRuntime.t("copy.8fdc4112a445"))
      if (res && res.code) error.code = res.code
      throw error
    }
    return res.value
  }

  function isSortUnsupportedError(error) {
    if (!error) return false
    if (error.code === 'server_sort_unsupported') return true
    return [400, 404, 405, 422].includes(Number(error.status)) ||
      /^api_http_(400|404|405|422)$/.test(String(error.code || ''))
  }

  function notifySortFallback(order) {
    if (state.sortFallbackNotified.has(order)) return
    state.sortFallbackNotified.add(order)
    toast(__i18nRuntime.t("copy.8739df5e02d9"), false)
  }

  async function listFilesForSort(parentId, pageToken) {
    const order = state.sortOrder
    const sort = serverSortFor(order)
    if (!sort || state.serverSortSupport.get(order) === false) {
      if (sort) notifySortFallback(order)
      const page = await checked(() => invoke('client', 'listFiles', parentId, pageToken))
      return { page, serverSorted: false }
    }
    try {
      const page = await checked(() => invoke('client', 'listFiles', parentId, pageToken, sort))
      state.serverSortSupport.set(order, true)
      return { page, serverSorted: true }
    } catch (error) {
      if (!isSortUnsupportedError(error)) throw error
      state.serverSortSupport.set(order, false)
      notifySortFallback(order)
      const page = await checked(() => invoke('client', 'listFiles', parentId, pageToken))
      return { page, serverSorted: false }
    }
  }

  async function loadFiles(options = {}) {
    const parentId = state.parentId
    const viewKey = folderViewKey(parentId)
    const generation = ++state.fileRequestGeneration
    state.filePageInFlight = ''
    const cachedCandidate = options.preferCache ? state.folderViews.get(folderViewKey(parentId)) : null
    const cached = cachedCandidate && cachedCandidate.sortOrder === state.sortOrder ? cachedCandidate : null
    if (cached && !options.force) {
      setBusy(false)
      applyFolderView(cached)
      return
    }
    const restoreTop = options.resetScroll ? 0 : currentFileScrollTop()
    setBusy(true)
    renderFiles()
    try {
      const { page, serverSorted } = await listFilesForSort(parentId, '')
      if (state.mode !== 'files' || !responseIsCurrent(
        { generation, viewKey },
        { generation: state.fileRequestGeneration, viewKey: folderViewKey(state.parentId) }
      )) return
      state.files = uniqueNewFiles([], (page.files || []).map(normalizeFile))
      state.filesNextPage = page.nextPageToken || ''
      state.serverSortSupport.set(state.sortOrder, serverSorted)
      rememberFolderView(parentId, restoreTop)
    } catch (err) {
      if (state.mode !== 'files' || !responseIsCurrent(
        { generation, viewKey },
        { generation: state.fileRequestGeneration, viewKey: folderViewKey(state.parentId) }
      )) return
      state.files = []
      state.filesNextPage = ''
      rememberFolderView(parentId, 0)
      toast(err.message || String(err), false)
    } finally {
      if (state.mode !== 'files' || !responseIsCurrent(
        { generation, viewKey },
        { generation: state.fileRequestGeneration, viewKey: folderViewKey(state.parentId) }
      )) return
      setBusy(false)
      renderFiles()
      restoreFileScroll(restoreTop)
    }
  }

  // Discovery is a separate phase from deletion. Nothing is deleted until every
  // page has been read, so a mid-way paging failure can never leave a partially
  // emptied bin reported as __i18nRuntime.t("copy.f8a66770bfa2").
  const TRASH_DELETE_BATCH = 100

  async function collectAllTrashIds() {
    const ids = []
    const seen = new Set()
    const seenTokens = new Set()
    let pageToken = ''
    for (;;) {
      const page = await checked(() => invoke('client', 'listTrash', pageToken))
      for (const file of page.files || []) {
        const id = String(file && file.id ? file.id : '')
        if (!id || seen.has(id)) continue
        seen.add(id)
        ids.push(id)
      }
      const next = String(page.nextPageToken || '')
      if (!next) break
      // A server that echoes the same token would otherwise loop forever.
      // Treat it as a failed discovery rather than deleting the prefix and
      // falsely reporting a fully emptied bin.
      if (seenTokens.has(next)) throw new Error(__i18nRuntime.t("copy.4cf99cad95e1"))
      seenTokens.add(next)
      pageToken = next
    }
    return ids
  }

  async function emptyTrashCompletely() {
    setBusy(true)
    let confirmedDeleted = 0
    try {
      const ids = await collectAllTrashIds()
      if (!ids.length) {
        toast(__i18nRuntime.t("copy.2f70f1d73810"))
        return
      }
      for (let start = 0; start < ids.length; start += TRASH_DELETE_BATCH) {
        const batch = ids.slice(start, start + TRASH_DELETE_BATCH)
        await checked(() => invoke('client', 'deleteFiles', batch))
        // Only count a batch the server actually acknowledged.
        confirmedDeleted += batch.length
      }
      toast(`${__i18nRuntime.t("copy.6dcfe010568e")}（${confirmedDeleted} ${__i18nRuntime.t("copy.64728a772742")}）`)
      loadSearchIndexStatus()
    } catch (err) {
      const message = err && err.message ? err.message : String(err)
      toast(confirmedDeleted
        ? `${__i18nRuntime.t("copy.fb5fe1e266c6")} ${confirmedDeleted} ${__i18nRuntime.t("copy.6d56cf690978")}：${message}`
        : `${__i18nRuntime.t("copy.68671d8b6136")}：${message}`, false)
    } finally {
      setBusy(false)
      await loadTrash()
    }
  }

  async function loadTrash() {
    setBusy(true)
    renderTrash()
    try {
      const page = await checked(() => invoke('client', 'listTrash', ''))
      state.trash = (page.files || []).map(normalizeFile)
      state.trashNextPage = page.nextPageToken || ''
    } catch (err) {
      state.trash = []
      state.trashNextPage = ''
      toast(err.message || String(err), false)
    } finally {
      setBusy(false)
      renderTrash()
    }
  }

  // Append the next page of files/trash when the user scrolls to the bottom.
  async function loadMoreFiles() {
    if (!state.filesNextPage || state.filePageInFlight) return
    const parentId = state.parentId
    const viewKey = folderViewKey(parentId)
    const generation = state.fileRequestGeneration
    const pageToken = state.filesNextPage
    const requestToken = `${generation}:${viewKey}:${pageToken}`
    state.filePageInFlight = requestToken
    try {
      const { page, serverSorted } = await listFilesForSort(parentId, pageToken)
      if (state.mode !== 'files' || state.filePageInFlight !== requestToken || !responseIsCurrent(
        { generation, viewKey },
        { generation: state.fileRequestGeneration, viewKey: folderViewKey(state.parentId) }
      )) return
      const appended = uniqueNewFiles(state.files, (page.files || []).map(normalizeFile))
      state.files = state.files.concat(appended)
      state.filesNextPage = page.nextPageToken || ''
      state.serverSortSupport.set(state.sortOrder, serverSorted)
      renderFiles()
      rememberFolderView()
    } catch (err) {
      if (state.mode !== 'files' || state.filePageInFlight !== requestToken || !responseIsCurrent(
        { generation, viewKey },
        { generation: state.fileRequestGeneration, viewKey: folderViewKey(state.parentId) }
      )) return
      toast(err.message || String(err), false)
    } finally {
      if (state.filePageInFlight === requestToken) state.filePageInFlight = ''
    }
  }

  function uploadSummaryMessage(summary, fallback = __i18nRuntime.t("copy.3af5fa2c683f"), includeFallback = false) {
    const value = summary && typeof summary === 'object' ? summary : {}
    const parts = []
    if (Number(value.queuedFiles) > 0) parts.push(`${__i18nRuntime.t("copy.7def193a1b27")} ${Number(value.queuedFiles)} ${__i18nRuntime.t("copy.6218629ae24a")}`)
    if (Number(value.createdFolders) > 0) parts.push(`${__i18nRuntime.t("copy.62cfc53516b6")} ${Number(value.createdFolders)} ${__i18nRuntime.t("copy.9a311c0d1474")}`)
    if (Number(value.skippedEntries) > 0) parts.push(`${__i18nRuntime.t("copy.31a98593f16d")} ${Number(value.skippedEntries)} ${__i18nRuntime.t("copy.64728a772742")}`)
    if (Number(value.failedFiles) > 0) parts.push(`${Number(value.failedFiles)} ${__i18nRuntime.t("copy.3e902674c5d3")}`)
    if (Number(value.failedFolders) > 0) parts.push(`${Number(value.failedFolders)} ${__i18nRuntime.t("copy.71b835999b99")}`)
    const unattempted = Number(value.unattemptedFiles || 0) + Number(value.unattemptedFolders || 0)
    if (unattempted > 0) parts.push(`${unattempted} ${__i18nRuntime.t("copy.b8fa7e3c4ada")}`)
    if (!parts.length) return fallback
    const detail = parts.join('，')
    return includeFallback && fallback ? `${fallback}：${detail}` : detail
  }

  async function queueUploadSelection(kind) {
    if (state.uploadBusy || state.mode !== 'files') return
    state.uploadMenuOpen = false
    state.uploadBusy = true
    syncFileBrowserMenus()
    try {
      if (!window.pikpak || typeof window.pikpak.queueUploadSelection !== 'function') {
        throw new Error(__i18nRuntime.t("copy.63aa9d565ec3"))
      }
      const result = await window.pikpak.queueUploadSelection(kind, state.parentId)
      const summary = result && (result.ok ? result.value : result.summary)
      if (summary && summary.canceled) return

      if (summary && Number(summary.createdFolders) > 0 && state.mode === 'files') {
        await loadFiles({ force: true })
      }
      if (summary && Number(summary.queuedFiles) > 0) {
        setMode('downloads')
        state.transferTab = 'uploads'
        renderTransfers()
      }

      if (!result || !result.ok) {
        const reason = result && result.reason ? result.reason : __i18nRuntime.t("copy.c9c1f1e4fb83")
        toast(uploadSummaryMessage(summary, reason, true), false)
        return
      }
      const hasIssues = !!(summary && (summary.partial || summary.failedFiles || summary.failedFolders ||
        summary.unattemptedFiles || summary.unattemptedFolders || summary.stopped))
      toast(uploadSummaryMessage(summary), !hasIssues)
    } catch (error) {
      toast(error && error.message ? error.message : __i18nRuntime.t("copy.c9c1f1e4fb83"), false)
    } finally {
      state.uploadBusy = false
      syncFileBrowserMenus()
    }
  }

  function focusUploadMenuItem(index) {
    const items = $$('[data-upload-kind]', $('#uploadMenu'))
    if (!items.length) return
    const target = Math.max(0, Math.min(items.length - 1, Number(index) || 0))
    items[target].focus()
  }

  function openUploadMenu(focusIndex = null) {
    if (state.mode !== 'files' || state.uploadBusy || state.busy) return
    state.crumbMenuOpen = false
    state.sortMenuOpen = false
    state.uploadMenuOpen = true
    syncFileBrowserMenus()
    if (focusIndex !== null) queueMicrotask(() => focusUploadMenuItem(focusIndex))
  }

  async function loadCollection(append = false) {
    const mode = state.mode
    if (mode !== 'recent' && mode !== 'starred') return
    if (append && (state.collectionNextOffset === null || state.collectionPageInFlight)) return
    const generation = append ? state.collectionRequestGeneration : ++state.collectionRequestGeneration
    const offset = append ? state.collectionNextOffset : 0
    const requestToken = `${generation}:${mode}:${offset}`
    state.collectionPageInFlight = requestToken
    if (!append) {
      state.collectionFiles = []
      state.collectionNextOffset = null
      state.collectionMessage = ''
      setBusy(true)
      renderCollection()
    }
    const res = await invoke('search', mode, 100, offset)
    if (state.mode !== mode || generation !== state.collectionRequestGeneration || state.collectionPageInFlight !== requestToken) return
    if (!res || !res.ok) {
      state.collectionMessage = res && res.code === 'index_not_ready'
        ? __i18nRuntime.t("copy.a46fb8147cb1")
        : ((res && res.reason) || __i18nRuntime.t("copy.a5cbb46760dd"))
      if (!append) state.collectionFiles = []
      state.collectionNextOffset = null
      setBusy(false)
      renderCollection()
      loadSearchIndexStatus()
      state.collectionPageInFlight = ''
      return
    }
    const value = res.value || {}
    const incoming = uniqueNewFiles(
      append ? state.collectionFiles : [],
      (value.files || []).map(normalizeFile)
    )
    state.collectionFiles = append ? state.collectionFiles.concat(incoming) : incoming
    state.collectionNextOffset = value.nextOffset == null ? null : Number(value.nextOffset)
    state.searchIndexStatus = value.status || state.searchIndexStatus
    setBusy(false)
    renderSearchIndexStatus()
    renderCollection()
    state.collectionPageInFlight = ''
  }

  async function loadHistory() {
    const generation = ++state.historyRequestGeneration
    setBusy(true)
    renderHistory()
    const res = await invoke('history', 'list')
    if (state.mode !== 'history' || generation !== state.historyRequestGeneration) return
    if (!res || !res.ok) {
      state.history = []
      setBusy(false)
      renderHistory()
      toast((res && res.reason) || __i18nRuntime.t("copy.f576a8d271cf"), false)
      return
    }
    state.history = Array.isArray(res.value) ? res.value : []
    setBusy(false)
    renderHistory()
  }

  function renderSearchIndexStatus() {
    const status = state.searchIndexStatus
    const node = $('#searchIndexStatus')
    const rebuild = $('#searchRebuildBtn')
    const cancel = $('#searchCancelBtn')
    if (!node) return
    const labels = {
      not_started: __i18nRuntime.t("copy.555cedc56f9c"),
      building: __i18nRuntime.t("copy.556441e25936"),
      ready: __i18nRuntime.t("copy.f2afde8960a6"),
      cancelled: __i18nRuntime.t("copy.a5ffdc95eeb0"),
      failed: __i18nRuntime.t("copy.3e3c8068bb0e"),
      stale: __i18nRuntime.t("copy.d98255c61c15"),
    }
    const key = status && status.status || 'not_started'
    const count = status && Number(status.indexedFileCount || 0)
    node.textContent = `${__i18nRuntime.t("copy.7272efc464c2")}：${labels[key] || key}${count ? ` · ${count} ${__i18nRuntime.t("copy.64728a772742")}` : ''}`
    if (rebuild) rebuild.disabled = key === 'building'
    if (cancel) {
      cancel.hidden = key !== 'building'
      cancel.disabled = key !== 'building'
    }
  }

  async function loadSearchIndexStatus() {
    clearTimeout(loadSearchIndexStatus.timer)
    const res = await invoke('search', 'status')
    if (res && res.ok) state.searchIndexStatus = res.value || null
    else state.searchIndexStatus = {
      status: 'failed',
      hasCompleteIndex: false,
      lastErrorCode: res && res.code || '',
    }
    renderSearchIndexStatus()
    if (state.searchIndexStatus && state.searchIndexStatus.status === 'building') {
      loadSearchIndexStatus.timer = setTimeout(loadSearchIndexStatus, 1000)
    }
  }

  async function runSearch(q) {
    const query = String(q || '').trim()
    const generation = ++state.searchRequestGeneration
    state.searchPageInFlight = ''
    state.searchNextOffset = null
    state.searchMessage = ''
    state.searchSource = ''
    state.searchBusy = !!query
    if (!query) { state.searchResults = null; renderFiles(); return }
    state.searchResults = []
    renderFiles()
    const requestFilters = { ...state.searchFilters, parentId: state.parentId }
    const server = await invoke('search', 'server', query, requestFilters, '', {})
    await invoke('search', 'addHistory', query)
    if (state.mode !== 'files' || !responseIsCurrent(
      { generation, viewKey: query.toLowerCase() },
      { generation: state.searchRequestGeneration, viewKey: state.query.trim().toLowerCase() }
    )) return
    if (server && server.ok) {
      const value = server.value || {}
      state.searchBusy = false
      state.searchResults = uniqueNewFiles([], (value.files || []).map(normalizeFile))
      state.searchNextOffset = value.nextPageToken || null
      state.searchMessage = __i18nRuntime.t("copy.7272efc464c")
      state.searchSource = 'server'
      renderFiles()
      return
    }
    const res = await invoke('search', 'query', query, 100, 0)
    if (state.mode !== 'files' || !responseIsCurrent(
      { generation, viewKey: query.toLowerCase() },
      { generation: state.searchRequestGeneration, viewKey: state.query.trim().toLowerCase() }
    )) return
    if (!res || !res.ok) {
      state.searchBusy = false
      state.searchResults = []
      state.searchNextOffset = null
      state.searchMessage = res && res.code === 'index_not_ready'
        ? __i18nRuntime.t("copy.2f9c69b06d23")
        : ((res && res.reason) || __i18nRuntime.t("copy.83996085eee5"))
      renderFiles()
      loadSearchIndexStatus()
      return
    }
    const value = res.value || {}
    state.searchBusy = false
    state.searchResults = uniqueNewFiles([], (value.files || []).map(normalizeFile))
    state.searchNextOffset = value.nextOffset == null ? null : Number(value.nextOffset)
    state.searchMessage = __i18nRuntime.t("phase11.localSource")
    state.searchSource = 'local'
    state.searchIndexStatus = value.status || state.searchIndexStatus
    renderSearchIndexStatus()
    renderFiles()
  }

  async function loadMoreSearch() {
    const query = state.query.trim()
    const offset = state.searchNextOffset
    if (!query || offset === null || state.searchPageInFlight) return
    const generation = state.searchRequestGeneration
    const requestToken = `${generation}:${query.toLowerCase()}:${offset}`
    state.searchPageInFlight = requestToken
    try {
    const res = state.searchSource === 'local'
      ? await invoke('search', 'query', query, 100, offset)
      : await invoke('search', 'server', query, { ...state.searchFilters, parentId: state.parentId }, offset, {})
      if (state.mode !== 'files' || state.searchPageInFlight !== requestToken || !responseIsCurrent(
        { generation, viewKey: query.toLowerCase() },
        { generation: state.searchRequestGeneration, viewKey: state.query.trim().toLowerCase() }
      )) return
      if (!res || !res.ok) throw new Error((res && res.reason) || __i18nRuntime.t("copy.b9786d51c32d"))
      const value = res.value || {}
      const appended = uniqueNewFiles(state.searchResults || [], (value.files || []).map(normalizeFile))
      state.searchResults = (state.searchResults || []).concat(appended)
      state.searchNextOffset = state.searchSource === 'local'
        ? (value.nextOffset == null ? null : Number(value.nextOffset))
        : (value.nextPageToken || null)
      renderFiles()
    } catch (err) {
      if (state.searchPageInFlight === requestToken) toast(err.message || String(err), false)
    } finally {
      if (state.searchPageInFlight === requestToken) state.searchPageInFlight = ''
    }
  }

  async function loadMoreTrash() {
    if (!state.trashNextPage || state.busy) return
    try {
      const page = await checked(() => invoke('client', 'listTrash', state.trashNextPage))
      state.trash = state.trash.concat(uniqueNewFiles(state.trash, (page.files || []).map(normalizeFile)))
      state.trashNextPage = page.nextPageToken || ''
      renderTrash()
    } catch (err) {
      toast(err.message || String(err), false)
    }
  }

  async function loadTransfers() {
    setBusy(true)
    renderTransfers()
    try {
      if (transferProjection) await transferProjection.synchronize()
      else {
        const snapshot = await checked(() => invoke('transfers', 'list'))
        state.transfers = (snapshot && snapshot.entries || []).map(normalizeTransfer)
      }
    } catch (err) {
      toast(err.message || String(err), false)
    } finally {
      setBusy(false)
      renderTransfers()
    }
  }

  async function refreshCloudTasks(kind = 'full', options = {}) {
    const requestKind = kind === 'active' ? 'active' : 'full'
    if (state.taskRefreshInFlight) {
      if (requestKind === 'full') state.taskRefreshPendingFull = true
      return state.taskRefreshInFlight
    }

    const generation = ++state.taskRefreshGeneration
    state.taskRefreshKind = requestKind
    if (requestKind === 'full') state.taskRefreshPendingFull = false
    let requestPromise
    requestPromise = (async () => {
      try {
        const data = requestKind === 'active'
          ? await checked(() => invoke('cloud', 'listActiveTasks'))
          : await checked(() => invoke('cloud', 'listTasks'))
        if (generation !== state.taskRefreshGeneration) return false
        const tasks = Array.isArray(data && data.tasks) ? data.tasks : []
        if (requestKind === 'full') state.tasks = tasks
        else {
          const merged = mergeActiveCloudSnapshot(state.tasks, tasks)
          state.tasks = merged.tasks
          if (merged.disappeared) state.taskRefreshPendingFull = true
        }
        state.taskRefreshLoaded = true
        state.taskRefreshError = ''
        return true
      } catch (err) {
        if (generation === state.taskRefreshGeneration) {
          state.taskRefreshError = err.message || String(err)
          if (!options.silent) toast(state.taskRefreshError, false)
        }
        return false
      } finally {
        if (state.taskRefreshInFlight === requestPromise) {
          state.taskRefreshInFlight = null
          state.taskRefreshKind = ''
        }
        renderTasks()
        renderTransferFloat()
      }
    })()
    state.taskRefreshInFlight = requestPromise
    renderTasks()
    renderTransferFloat()
    const succeeded = await requestPromise
    if (state.taskRefreshPendingFull && !state.taskRefreshInFlight) {
      state.taskRefreshPendingFull = false
      return refreshCloudTasks('full', { silent: true })
    }
    return succeeded
  }

  function loadTasks() {
    return refreshCloudTasks('full', { silent: false })
  }

  function stopTaskPoll() {
    if (state.taskPollTimer) clearTimeout(state.taskPollTimer)
    state.taskPollTimer = null
  }

  function invalidateActiveTaskRefresh() {
    if (state.taskRefreshInFlight && state.taskRefreshKind === 'active') {
      state.taskRefreshGeneration += 1
    }
  }

  function syncTaskPoll() {
    stopTaskPoll()
    if (!state.transferFloatOpen || state.transferFloatTab !== 'cloud') return
    state.taskPollTimer = setTimeout(async () => {
      state.taskPollTimer = null
      await refreshCloudTasks('active', { silent: true })
      syncTaskPoll()
    }, 10000)
  }

  async function clearTransferCompleted() {
    if (state.transferFloatClearBusy) return
    const answer = await confirmDestructive({
      title: __i18nRuntime.t("copy.e3cecb0bbbfe"),
      body: __i18nRuntime.t("copy.5bc760a9a018"),
      confirmLabel: __i18nRuntime.t("copy.30e882a77e47"),
    })
    if (!answer || !answer.confirmed) return
    state.transferFloatClearBusy = true
    let cloudCleared = false
    renderTransferFloat()
    try {
      await checked(() => invoke('cloud', 'clearTasks'))
      cloudCleared = true
      await checked(() => invoke('transfers', 'clearFinished'))
      await refreshCloudTasks('full', { silent: true })
      toast(__i18nRuntime.t("copy.1bd7ab9d288d"))
    } catch (err) {
      await Promise.allSettled([refreshCloudTasks('full', { silent: true })])
      const message = err.message || String(err)
      toast(cloudCleared ? `${__i18nRuntime.t("copy.203b7f6f9159")}；${__i18nRuntime.t("copy.5f365dad0dd6")}：${message}` : message, false)
    } finally {
      state.transferFloatClearBusy = false
      renderTransferFloat()
    }
  }

  async function refreshSelectedTransferFloatTab() {
    if (state.transferFloatClearBusy || state.busy) return
    const tab = state.transferFloatTab
    if (tab === 'upload') {
      await loadTransfers()
      return
    }
    if (state.taskRefreshInFlight) return
    if (tab === 'completed') {
      await Promise.all([refreshCloudTasks('full', { silent: false }), loadTransfers()])
      return
    }
    await refreshCloudTasks('full', { silent: false })
  }

  async function loadShares() {
    const generation = ++state.shareRequestGeneration
    setBusy(true)
    renderShares()
    try {
      const data = await checked(() => invoke('client', 'shareList'))
      if (generation !== state.shareRequestGeneration || state.mode !== 'shares') return
      state.shares = data.shares || data.items || []
    } catch (err) {
      if (generation === state.shareRequestGeneration && state.mode === 'shares') {
        state.shares = []
        toast(err.message || String(err), false)
      }
    } finally {
      if (generation === state.shareRequestGeneration && state.mode === 'shares') {
        setBusy(false)
        renderShares()
      }
    }
  }

  async function runMutation(action, reload, success, options = {}) {
    let value
    setBusy(true)
    try {
      value = await checked(action)
      if (value && value.ok === false) throw new Error(value.error || __i18nRuntime.t("copy.8fdc4112a445"))
      if (value && value.clipboardFailed) toast(__i18nRuntime.t("phase12.copyManually"), false)
      else toast(success)
      loadSearchIndexStatus()
    } catch (err) {
      setBusy(false)
      if (options && typeof options.reloadOnFailure === 'function') {
        try { await options.reloadOnFailure() } catch (_) {}
      }
      toast(err.message || String(err), false)
      return null
    }
    try {
      await reload()
    } catch (err) {
      toast(`${__i18nRuntime.t("copy.b0f64fcdebc8")}，${__i18nRuntime.t("copy.c4e2cea93be0")}：${err.message || String(err)}`, false)
    } finally {
      setBusy(false)
    }
    return value
  }

  async function runBatchMutation(action, reload, success) {
    let value
    setBusy(true)
    try {
      value = await checked(action)
      // A completed batch invalidates the old selection, including partial
      // results: keeping removed IDs would leave a stale toolbar count and
      // could target items no longer visible on the next action.
      clearSelection(false)
      try {
        await reload()
      } catch (err) {
        toast(`${__i18nRuntime.t("copy.43afc7c5b3e8")}，${__i18nRuntime.t("copy.c4e2cea93be0")}：${err.message || String(err)}`, false)
      }
      const requested = Math.max(0, Number(value && value.requested) || 0)
      const succeeded = Math.max(0, Math.min(requested, Number(value && value.succeeded) || 0))
      const failedByIds = Array.isArray(value && value.failedIds) ? value.failedIds.length : 0
      const failedByCount = Math.max(0, requested - succeeded)
      const failed = Math.max(failedByIds, failedByCount)
      if (failed) toast(`${success}：${__i18nRuntime.t("copy.51991a5d111a")} ${succeeded} ${__i18nRuntime.t("copy.64728a772742")}，${__i18nRuntime.t("copy.3e3c8068bb0e")} ${failed} ${__i18nRuntime.t("copy.64728a772742")}`, false)
      else toast(`${success} ${succeeded || requested} ${__i18nRuntime.t("copy.64728a772742")}`)
      loadSearchIndexStatus()
      return value
    } catch (err) {
      toast(err.message || String(err), false)
      return null
    } finally {
      setBusy(false)
      renderSelectionToolbar()
    }
  }

  function patchStarredInMemory(fileId, starred) {
    const patch = (items) => {
      if (!Array.isArray(items)) return
      for (const item of items) {
        if (item && item.id === fileId) item.starred = !!starred
      }
    }
    patch(state.files)
    patch(state.trash)
    patch(state.searchResults)
    patch(state.collectionFiles)
    for (const snapshot of state.folderViews.values()) patch(snapshot && snapshot.files)
    if (!starred && state.mode === 'starred') {
      state.collectionFiles = state.collectionFiles.filter((item) => item.id !== fileId)
    }
  }

  async function toggleStar(file) {
    const starred = !file.starred
    setBusy(true)
    try {
      await checked(() => invoke('client', 'starFile', file.id, starred))
      patchStarredInMemory(file.id, starred)
      toast(starred ? __i18nRuntime.t("copy.603fa1ceb202") : __i18nRuntime.t("copy.6cb6b6072079"))
      renderActiveFileSurface()
      loadSearchIndexStatus()
    } catch (err) {
      toast(err.message || String(err), false)
    } finally {
      setBusy(false)
      renderActiveFileSurface()
    }
  }

  function playerVisible() {
    const player = $('#player')
    return !!player && player.classList.contains('show')
  }

  function showPlayerBusy(on) {
    const busy = $('#playerBusy')
    if (busy) busy.classList.toggle('show', !!on)
  }

  function setPlayerSeek(position) {
    const duration = Math.max(0, state.player.duration || 0)
    const pos = clampPlayerSeekPosition(position)
    const pct = duration ? Math.min(100, (pos / duration) * 100) : 0
    const fill = $('#seekFill')
    const knob = $('#seekKnob')
    const input = $('#playerSeek')
    const posLabel = $('#playerPos')
    const buf = $('#seekBuf')
    if (fill) fill.style.width = `${pct}%`
    if (knob) knob.style.left = `${pct}%`
    if (input) {
      input.max = duration || 100
      input.value = pos
    }
    if (posLabel) posLabel.textContent = fmtDur(pos)
    if (buf) buf.style.width = `${Math.min(100, Math.max(pct, pct + 6))}%`
  }

  function clampPlayerSeekPosition(position) {
    const value = Number(position) || 0
    const duration = Math.max(0, state.player.duration || 0)
    return Math.max(0, Math.min(duration || value, value))
  }

  function seekPositionFromClientX(clientX, wrap) {
    const duration = Math.max(0, state.player.duration || 0)
    if (!duration || !wrap) return 0
    const rect = wrap.getBoundingClientRect()
    const width = Math.max(1, rect.width)
    const x = Math.max(0, Math.min(width, clientX - rect.left))
    return clampPlayerSeekPosition(duration * x / width)
  }

  function updateSeekTipForClientX(clientX, wrap) {
    if (!wrap) return
    const rect = wrap.getBoundingClientRect()
    const width = Math.max(1, rect.width)
    const x = Math.max(0, Math.min(width, clientX - rect.left))
    const tip = $('#seekTip')
    if (tip) {
      tip.style.left = `${x}px`
      tip.textContent = fmtDur((state.player.duration || 0) * x / width)
    }
  }

  function activeSeekPositionFromPointer(e, wrap) {
    const drag = state.player.seekDrag
    if (drag && drag.fromKnob) {
      const rect = wrap.getBoundingClientRect()
      const width = Math.max(1, rect.width)
      const duration = Math.max(0, state.player.duration || 0)
      return clampPlayerSeekPosition(drag.startPosition + ((e.clientX - drag.startX) / width) * duration)
    }
    return seekPositionFromClientX(e.clientX, wrap)
  }

  function beginPlayerSeekPointer(e) {
    if (e.button != null && e.button !== 0) return
    const wrap = e.currentTarget
    if (!wrap || !Math.max(0, state.player.duration || 0)) return
    e.preventDefault()
    e.stopPropagation()
    const fromKnob = !!(e.target && e.target.closest && e.target.closest('#seekKnob'))
    const startPosition = fromKnob ? clampPlayerSeekPosition(state.player.position) : seekPositionFromClientX(e.clientX, wrap)
    state.player.seekDrag = {
      pointerId: e.pointerId,
      fromKnob,
      startX: e.clientX,
      startPosition,
    }
    state.player.seeking = true
    state.player.position = startPosition
    wrap.classList.add('dragging')
    if (typeof wrap.setPointerCapture === 'function' && e.pointerId != null) {
      try { wrap.setPointerCapture(e.pointerId) } catch {}
    }
    setPlayerSeek(startPosition)
    updateSeekTipForClientX(e.clientX, wrap)
  }

  function movePlayerSeekPointer(e) {
    const wrap = e.currentTarget
    updateSeekTipForClientX(e.clientX, wrap)
    const drag = state.player.seekDrag
    if (!drag || (drag.pointerId != null && e.pointerId !== drag.pointerId)) return
    e.preventDefault()
    const position = activeSeekPositionFromPointer(e, wrap)
    state.player.position = position
    setPlayerSeek(position)
  }

  function endPlayerSeekPointer(e) {
    const wrap = e.currentTarget
    const drag = state.player.seekDrag
    if (!drag || (drag.pointerId != null && e.pointerId !== drag.pointerId)) return
    e.preventDefault()
    const position = activeSeekPositionFromPointer(e, wrap)
    const shouldCommit = !drag.fromKnob || Math.abs(e.clientX - drag.startX) > 2
    state.player.seekDrag = null
    if (wrap) wrap.classList.remove('dragging')
    if (wrap && typeof wrap.releasePointerCapture === 'function' && e.pointerId != null) {
      try { wrap.releasePointerCapture(e.pointerId) } catch {}
    }
    if (shouldCommit) {
      state.player.position = position
      setPlayerSeek(position)
      seekPlayerTo(position)
    } else {
      state.player.seeking = false
      setPlayerSeek(state.player.position)
    }
  }

  function cancelPlayerSeekPointer(e) {
    const drag = state.player.seekDrag
    if (!drag || (drag.pointerId != null && e.pointerId !== drag.pointerId)) return
    state.player.seekDrag = null
    state.player.seeking = false
    if (e.currentTarget) e.currentTarget.classList.remove('dragging')
    setPlayerSeek(state.player.position)
  }

  function setPlayerPlaying(playing) {
    const href = playing ? '#i-pause' : '#i-play'
    for (const sel of ['#bigPlay .icon use', '#playerPP .icon use']) {
      const use = $(sel)
      if (use) use.setAttribute('href', href)
    }
    const player = $('#player')
    if (player && !playing) player.classList.remove('hide-chrome')
  }

  function setPlayerVolumeUI(volume) {
    state.player.volume = Math.max(0, Math.min(100, Math.round(Number(volume) || 0)))
    const input = $('#playerVol')
    const use = $('#playerVolBtn .icon use')
    if (input) input.value = state.player.volume
    if (use) use.setAttribute('href', state.player.volume === 0 ? '#i-mute' : '#i-vol')
  }

  function setPlayerSpeedUI(speed) {
    state.player.speed = Math.max(0.25, Math.min(4, Number(speed) || 1))
    const btn = $('#speedBtn')
    if (btn) btn.textContent = `${state.player.speed}x`
    $$('#speedPop button').forEach((b) => b.classList.toggle('on', Number(b.dataset.speed || b.dataset.sp) === state.player.speed))
    const seg = $('#playerSpeed')
    if (seg) seg.classList.toggle('on', state.player.speed !== 1)
  }

  function applyPlayerSnapshot(snapshot) {
    if (!snapshot) return
    if (snapshot.current && snapshot.current.fileId && state.player.file && snapshot.current.fileId !== state.player.file.id) return
    state.player.duration = Number(snapshot.duration || state.player.duration || 0)
    // While the user is dragging the seek bar, don't let mpv's in-flight
    // time-pos events yank the knob back to the old position. The seek call
    // resolves with the authoritative position once mpv catches up.
    if (!state.player.seeking) {
      state.player.position = Number(snapshot.position || 0)
    }
    state.player.paused = !!snapshot.paused
    if (snapshot.volume != null) setPlayerVolumeUI(snapshot.volume)
    if (snapshot.speed != null) setPlayerSpeedUI(snapshot.speed)
    if (snapshot.renderer && snapshot.renderer.buffer) configurePlayerCanvas(snapshot.renderer)
    const file = state.player.file || (snapshot.current && { name: snapshot.current.title, size: 0 })
    const title = $('#playerTitle')
    const sub = $('#playerSub')
    const dur = $('#playerDur')
    if (title) title.textContent = (file && file.name) || (snapshot.current && snapshot.current.title) || __i18nRuntime.t("copy.fa4e33b69853")
    if (sub) sub.textContent = `${file ? fmtSize(file.size) : '—'} · ${fmtDur(state.player.duration)}`
    if (dur) dur.textContent = fmtDur(state.player.duration)
    setPlayerSeek(state.player.position)
    setPlayerPlaying(!state.player.paused)
  }

  function resetPlayerCanvas() {
    const pump = getPlayerCanvasPump()
    if (pump) {
      pump.reset()
      return
    }
    const player = $('#player')
    if (player) player.classList.remove('has-frame')
  }

  function getPlayerCanvasPump() {
    if (state.player.canvasPump) return state.player.canvasPump
    const factory = window.PikPakPlayerCanvas && window.PikPakPlayerCanvas.create
    if (typeof factory !== 'function') return null
    state.player.canvasPump = factory({
      canvas: $('#playerCanvas'),
      player: $('#player'),
      onBusy: showPlayerBusy,
    })
    return state.player.canvasPump
  }

  function configurePlayerCanvas(renderer) {
    const pump = getPlayerCanvasPump()
    return !!pump && pump.configure(renderer)
  }

  function drawPlayerFrame(frame) {
    const pump = getPlayerCanvasPump()
    return !!pump && pump.draw(frame)
  }

  function withTimeout(promise, ms, reason) {
    let timer = null
    const guarded = Promise.resolve(promise).catch((err) => ({
      ok: false,
      reason: err && err.message ? err.message : String(err),
    }))
    const timeout = new Promise((resolve) => {
      timer = setTimeout(() => resolve({ ok: false, reason }), ms)
    })
    return Promise.race([guarded, timeout]).finally(() => clearTimeout(timer))
  }

  async function canUseSharedFrameBuffer() {
    if (state.player.sharedFrameSupport != null) return state.player.sharedFrameSupport
    if (typeof SharedArrayBuffer !== 'function') {
      state.player.sharedFrameSupport = false
      return false
    }
    const probeBuffer = new SharedArrayBuffer(4)
    const probe = await withTimeout(
      invoke('player', 'probeSharedFrameBuffer', probeBuffer),
      1000,
      'shared frame probe timed out'
    )
    state.player.sharedFrameSupport = !!(probe && probe.ok && probe.value && probe.value.supported)
    return state.player.sharedFrameSupport
  }

  function schedulePlayerFrame() {
    if (state.player.framePending || !playerVisible()) return
    state.player.framePending = true
    requestAnimationFrame(async () => {
      state.player.framePending = false
      if (!playerVisible()) return
      const res = await invoke('player', 'renderFrame')
      if (res && res.ok) drawPlayerFrame(res.value)
    })
  }

  function buildPlayerPlaylist(file) {
    const videos = activeList().filter((f) => !isFolder(f) && (f.mimeType || '').startsWith('video'))
    if (file && !videos.some((f) => f.id === file.id)) videos.unshift(file)
    state.player.playlist = videos
    state.player.playlistIndex = file ? videos.findIndex((f) => f.id === file.id) : -1
    renderPlayerPlaylist()
    updatePlayerNav()
  }

  function renderPlayerPlaylist() {
    const list = $('#plList')
    if (!list) return
    if (!state.player.playlist.length) {
      list.innerHTML = __i18nRuntime.t("copy.1e9ae5f138e5")
      return
    }
    list.innerHTML = state.player.playlist.map((file, index) => `<div class="pli ${index === state.player.playlistIndex ? 'cur' : ''}" data-player-index="${index}">
      <div class="thumb">${icon('film')}</div><div style="min-width:0"><div class="pn">${esc(file.name)}</div><div class="pd">${fmtDur(file.duration || 0)} · ${fmtSize(file.size)}</div></div>
    </div>`).join('')
    $$('[data-player-index]', list).forEach((el) => {
      el.onclick = () => playPlayerIndex(Number(el.dataset.playerIndex))
    })
  }

  function updatePlayerNav() {
    const prev = $('#playerPrev')
    const next = $('#playerNext')
    if (prev) prev.disabled = state.player.playlistIndex <= 0
    if (next) next.disabled = state.player.playlistIndex < 0 || state.player.playlistIndex >= state.player.playlist.length - 1
  }

  function badgeFor(file) {
    const name = (file && file.name ? file.name : '').toLowerCase()
    if (name.includes('4k')) return '4K'
    if (name.includes('1080')) return '1080p'
    if (name.includes('720')) return '720p'
    return file && file.duration ? fmtDur(file.duration) : __i18nRuntime.t("copy.fa4e33b69853")
  }

  function updateQualityMenu(media) {
    const options = []
    if (media && media.preferredUrl) options.push({ key: 'auto', label: __i18nRuntime.t("copy.4afad877551a"), url: media.preferredUrl })
    for (const [index, item] of (media && Array.isArray(media.renditions) ? media.renditions : []).entries()) {
      if (!item || !item.url) continue
      options.push({ key: `r${index}`, label: item.quality || item.category || `${__i18nRuntime.t("copy.9394cdbfe133")} ${index + 1}`, url: item.url })
    }
    if (!options.length && media && media.originalUrl) options.push({ key: 'original', label: __i18nRuntime.t("copy.742481fe5b42"), url: media.originalUrl })
    state.player.qualityOptions = options
    state.player.quality = options.some((item) => item.key === state.player.quality) ? state.player.quality : (options[0] && options[0].key) || 'auto'
    const pop = $('#qualPop')
    if (pop) {
      pop.innerHTML = options.map((item) => `<button data-quality="${esc(item.key)}">${esc(item.label)}</button>`).join('')
      $$('[data-quality]', pop).forEach((b) => {
        b.onclick = () => setPlayerQuality(b.dataset.quality)
      })
    }
    updateQualityActive()
  }

  function updateQualityActive() {
    const active = state.player.qualityOptions.find((item) => item.key === state.player.quality)
    const btn = $('#qualBtn')
    if (btn) btn.textContent = active ? active.label : __i18nRuntime.t("copy.4afad877551a")
    $$('#qualPop button').forEach((b) => b.classList.toggle('on', b.dataset.quality === state.player.quality))
  }

  function selectedPlayerUrl() {
    const active = state.player.qualityOptions.find((item) => item.key === state.player.quality)
    return active ? active.url : ''
  }

  async function startCurrentPlayerUrl(keepPosition = 0) {
    const file = state.player.file
    const url = selectedPlayerUrl()
    if (!file || !url) throw new Error(__i18nRuntime.t("copy.7214349ef0ab"))
    if (state.player.stopPromise) {
      await state.player.stopPromise.catch(() => {})
    }
    const shouldRemainPaused = state.player.paused
    const meta = {
      fileId: file.id,
      title: file.name,
      mimeType: file.mimeType || 'video/*',
      duration: file.duration || 0,
      width: 640,
      height: 360,
      volume: state.player.volume,
      speed: state.player.speed,
    }
    let snapshot = null
    if (await canUseSharedFrameBuffer()) {
      const frameBuffer = new SharedArrayBuffer(meta.width * meta.height * 4)
      const sharedStart = await withTimeout(
        invoke('player', 'start', url, { ...meta, sharedFrames: true, frameBuffer }),
        3000,
        'shared frame start timed out'
      )
      if (sharedStart && sharedStart.ok) {
        snapshot = sharedStart.value
        if (!configurePlayerCanvas({ ...(snapshot.renderer || {}), buffer: frameBuffer })) {
          snapshot = null
        }
      }
    }
    if (!snapshot) {
      snapshot = await checked(() => invoke('player', 'start', url, { ...meta, sharedFrames: false }))
      configurePlayerCanvas(snapshot.renderer)
    }
    applyPlayerSnapshot(snapshot)
    if (keepPosition > 0) {
      const seeked = await checked(() => invoke('player', 'seek', keepPosition))
      applyPlayerSnapshot(seeked)
    }
    if (shouldRemainPaused) {
      const paused = await checked(() => invoke('player', 'setPaused', true))
      applyPlayerSnapshot(paused)
    }
  }

  async function openPlayer(file) {
    if (!file) return
    state.player.file = file
    state.player.media = null
    state.player.quality = 'auto'
    state.player.duration = Number(file.duration || 0)
    state.player.position = 0
    state.player.paused = false
    buildPlayerPlaylist(file)
    resetPlayerCanvas()
    const player = $('#player')
    const badge = $('#playerBadge')
    if (badge) badge.textContent = badgeFor(file)
    if (player) {
      player.classList.add('show')
      player.classList.remove('hide-chrome')
    }
    state.player.refreshedOnError = false
    applyPlayerSnapshot({
      current: { fileId: file.id, title: file.name },
      duration: state.player.duration,
      position: 0,
      paused: false,
      volume: state.player.volume,
      speed: state.player.speed,
    })
    showPlayerBusy(true)
    try {
      const media = await checked(() => invoke('client', 'getMedias', file.id))
      state.player.media = media
      updateQualityMenu(media)
      await startCurrentPlayerUrl()
    } catch (mediasErr) {
      // PikPak's /medias endpoint 404s for many files (non-VIP, unsupported
      // codecs, etc.). Fall back to the download URL, mirroring the C++ player's
      // mediasFailed -> resolveFileUrl -> fileUrlReady chain.
      try {
        const resolved = await checked(() => invoke('client', 'resolveFileUrl', file.id))
        state.player.media = { preferredUrl: resolved, originalUrl: resolved, renditions: [{ quality: 'Original', url: resolved, category: 'download', transcode: 'none' }] }
        updateQualityMenu(state.player.media)
        await startCurrentPlayerUrl()
      } catch (resolveErr) {
        closePlayer(true)
        toast(mediasErr.message || String(mediasErr), false)
      }
    } finally {
      showPlayerBusy(false)
    }
  }

  async function playPlayerIndex(index) {
    if (index < 0 || index >= state.player.playlist.length) return
    await openPlayer(state.player.playlist[index])
  }

  function closePlayer(stopRemote = true) {
    const player = $('#player')
    if (player) player.classList.remove('show', 'hide-chrome', 'has-frame')
    state.player.file = null
    state.player.media = null
    state.player.position = 0
    state.player.duration = 0
    state.player.paused = false
    state.player.seekDrag = null
    state.player.seeking = false
    state.player.framePending = false
    if (stopRemote) {
      const stop = invoke('player', 'stop')
      const tracked = stop.finally(() => {
        if (state.player.stopPromise === tracked) state.player.stopPromise = null
      })
      state.player.stopPromise = tracked
    }
  }

  async function togglePlayer() {
    if (!state.player.file) return
    try {
      const snapshot = await checked(() => invoke('player', 'setPaused', !state.player.paused))
      applyPlayerSnapshot(snapshot)
    } catch (err) {
      toast(err.message || String(err), false)
    }
  }

  async function seekPlayerTo(position) {
    if (!state.player.file) return
    setPlayerSeek(position)
    // Hold off mpv's position events until the seek settles, otherwise the
    // in-flight time-pos snaps the knob back before mpv jumps.
    state.player.seeking = true
    try {
      const snapshot = await checked(() => invoke('player', 'seek', position))
      state.player.position = Number(position)
      setPlayerSeek(position)
      applyPlayerSnapshot(snapshot)
    } catch (err) {
      toast(err.message || String(err), false)
    } finally {
      // Release after a short grace so mpv's post-seek time-pos lines up.
      setTimeout(() => { state.player.seeking = false }, 400)
    }
  }

  async function setPlayerVolume(volume) {
    setPlayerVolumeUI(volume)
    if (!state.player.file) return
    try {
      const snapshot = await checked(() => invoke('player', 'setVolume', state.player.volume))
      applyPlayerSnapshot(snapshot)
    } catch (err) {
      toast(err.message || String(err), false)
    }
  }

  async function setPlayerSpeed(speed) {
    setPlayerSpeedUI(speed)
    if (!state.player.file) return
    try {
      const snapshot = await checked(() => invoke('player', 'setSpeed', state.player.speed))
      applyPlayerSnapshot(snapshot)
    } catch (err) {
      toast(err.message || String(err), false)
    }
  }

  async function setPlayerQuality(key) {
    state.player.quality = key
    updateQualityActive()
    if (!state.player.file) return
    try {
      showPlayerBusy(true)
      await startCurrentPlayerUrl(state.player.position)
    } catch (err) {
      toast(err.message || String(err), false)
    } finally {
      showPlayerBusy(false)
      closePlayerMenus()
    }
  }

  function closePlayerMenus() {
    const speed = $('#playerSpeed')
    const qual = $('#playerQual')
    if (speed) speed.classList.remove('open')
    if (qual) qual.classList.remove('open')
  }

  function togglePlayerMenu(el) {
    if (!el) return
    const wasOpen = el.classList.contains('open')
    closePlayerMenus()
    if (!wasOpen) el.classList.add('open')
  }

  function handlePlayerEvent(event) {
    if (!event || !event.type) return
    if (event.snapshot) applyPlayerSnapshot(event.snapshot)
    if (event.type === 'frame-ready') schedulePlayerFrame()
    else if (event.type === 'error') {
      // A cached playback URL may have expired; refresh medias once and retry.
      if (!state.player.refreshedOnError && state.player.file) {
        state.player.refreshedOnError = true
        checked(() => invoke('client', 'refreshMedias', state.player.file.id))
          .then((media) => {
            if (media) {
              state.player.media = media
              updateQualityMenu(media)
              return startCurrentPlayerUrl()
            }
          })
          .then(() => {}, () => toast(event.message || __i18nRuntime.t("copy.891441b45491"), false))
      } else {
        toast(event.message || __i18nRuntime.t("copy.891441b45491"), false)
      }
    }
    else if (event.type === 'eof') {
      if (state.player.playlistIndex >= 0 && state.player.playlistIndex < state.player.playlist.length - 1) {
        playPlayerIndex(state.player.playlistIndex + 1)
      } else {
        state.player.paused = true
        setPlayerPlaying(false)
      }
    }
  }

  function bindPlayerControls() {
    const back = $('#playerBack')
    if (back) back.onclick = () => closePlayer(true)
    const pp = $('#playerPP')
    if (pp) pp.onclick = togglePlayer
    const big = $('#bigPlay')
    if (big) big.onclick = togglePlayer
    const scrim = $('#playerScrim')
    if (scrim) {
      scrim.onclick = togglePlayer
      scrim.ondblclick = toggleFullscreen
    }
    const full = $('#playerFull')
    if (full) full.onclick = toggleFullscreen
    const prev = $('#playerPrev')
    if (prev) prev.onclick = () => playPlayerIndex(state.player.playlistIndex - 1)
    const next = $('#playerNext')
    if (next) next.onclick = () => playPlayerIndex(state.player.playlistIndex + 1)
    const back10 = $('#playerBack10')
    if (back10) back10.onclick = () => seekPlayerTo(Math.max(0, state.player.position - 10))
    const fwd10 = $('#playerFwd10')
    if (fwd10) fwd10.onclick = () => seekPlayerTo(Math.min(state.player.duration || 0, state.player.position + 10))
    const seek = $('#playerSeek')
    if (seek) {
      seek.oninput = (e) => {
        state.player.seeking = true
        state.player.position = clampPlayerSeekPosition(e.target.value)
        setPlayerSeek(state.player.position)
      }
      seek.onchange = (e) => seekPlayerTo(Number(e.target.value || 0))
    }
    const volume = $('#playerVol')
    if (volume) volume.oninput = (e) => setPlayerVolume(Number(e.target.value || 0))
    const volBtn = $('#playerVolBtn')
    if (volBtn) volBtn.onclick = () => setPlayerVolume(state.player.volume > 0 ? 0 : 80)
    const speedBtn = $('#speedBtn')
    if (speedBtn) speedBtn.onclick = (e) => {
      e.stopPropagation()
      togglePlayerMenu($('#playerSpeed'))
    }
    const qualBtn = $('#qualBtn')
    if (qualBtn) qualBtn.onclick = (e) => {
      e.stopPropagation()
      togglePlayerMenu($('#playerQual'))
    }
    $$('#speedPop button').forEach((b) => {
      b.onclick = () => {
        setPlayerSpeed(Number(b.dataset.speed || b.dataset.sp || 1))
        closePlayerMenus()
      }
    })
    const list = $('#playerList')
    if (list) list.onclick = () => {
      const panel = $('#playerPl')
      if (panel) panel.classList.toggle('show')
      const player = $('#player')
      if (player) player.classList.remove('hide-chrome')
    }
    const closeList = $('#plClose')
    if (closeList) closeList.onclick = () => {
      const panel = $('#playerPl')
      if (panel) panel.classList.remove('show')
    }
    const more = $('#playerMore')
    if (more) more.onclick = () => toast(__i18nRuntime.t("copy.f3bd24c86cb5"))
    const cc = $('#playerCC')
    if (cc) cc.onclick = () => toast(__i18nRuntime.t("copy.5dd9ca7c9983"))
    const pip = $('#playerPip')
    if (pip) pip.onclick = () => toast(__i18nRuntime.t("copy.a52aa86d336f"))
    const seekWrap = $('#seekWrap')
    if (seekWrap) {
      seekWrap.onpointerdown = beginPlayerSeekPointer
      seekWrap.onpointermove = movePlayerSeekPointer
      seekWrap.onpointerup = endPlayerSeekPointer
      seekWrap.onpointercancel = cancelPlayerSeekPointer
    }
    const player = $('#player')
    if (player) player.onmousemove = () => armPlayerAutohide(true)
    document.addEventListener('click', (e) => {
      if (!e.target.closest('.pseg')) closePlayerMenus()
    })
    document.addEventListener('fullscreenchange', () => {
      const use = $('#playerFull .icon use')
      if (use) use.setAttribute('href', document.fullscreenElement ? '#i-min' : '#i-max')
    })
    document.addEventListener('keydown', handlePlayerKeydown)
  }

  function armPlayerAutohide(force) {
    const player = $('#player')
    if (!player) return
    clearTimeout(armPlayerAutohide.timer)
    if (force || state.player.paused) player.classList.remove('hide-chrome')
    armPlayerAutohide.timer = setTimeout(() => {
      if (playerVisible() && !state.player.paused) player.classList.add('hide-chrome')
    }, 2800)
  }

  function toggleFullscreen() {
    if (!document.fullscreenElement) {
      const target = $('#player') || document.documentElement
      if (target.requestFullscreen) target.requestFullscreen()
    } else if (document.exitFullscreen) {
      document.exitFullscreen()
    }
  }

  function handlePlayerKeydown(e) {
    if (!playerVisible()) {
      // The confirm dialog owns a pending promise, so it has to be settled
      // through the controller rather than by hiding the overlay.
      if (confirmController.isPending()) {
        if (e.key === 'Escape') {
          confirmController.cancel()
          e.preventDefault()
        } else if (e.key === 'Enter') {
          confirmController.confirm()
          e.preventDefault()
        }
        return
      }
      if (e.key === 'Escape') {
        $$('.overlay.show').forEach((o) => o.classList.remove('show'))
        const ctx = $('#ctx')
        if (ctx) ctx.classList.remove('show')
      }
      return
    }
    const target = e.target
    const inField = target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)
    if (e.key === 'Escape') {
      closePlayer(true)
      e.preventDefault()
      return
    }
    if (inField) return
    if (e.key === ' ') {
      togglePlayer()
      e.preventDefault()
    } else if (e.key === 'ArrowLeft') {
      seekPlayerTo(Math.max(0, state.player.position - 10))
      e.preventDefault()
    } else if (e.key === 'ArrowRight') {
      seekPlayerTo(Math.min(state.player.duration || 0, state.player.position + 10))
      e.preventDefault()
    } else if (e.key === 'ArrowUp') {
      setPlayerVolume(Math.min(100, state.player.volume + 10))
      e.preventDefault()
    } else if (e.key === 'ArrowDown') {
      setPlayerVolume(Math.max(0, state.player.volume - 10))
      e.preventDefault()
    } else if (e.key === 'f' || e.key === 'F') {
      toggleFullscreen()
      e.preventDefault()
    } else if (e.key === 'n' || e.key === 'N') {
      playPlayerIndex(state.player.playlistIndex + 1)
    } else if (e.key === 'p' || e.key === 'P') {
      playPlayerIndex(state.player.playlistIndex - 1)
    }
  }

  function openDialog(id) {
    const dlg = $('#' + id)
    if (dlg) dlg.classList.add('show')
  }

 function closeDialogs() {
   // A confirm owns a promise. Never hide its overlay without settling it.
   if (confirmController.isPending()) confirmController.cancel()
   if (downloadConfirmPending) settleDownloadConfirmation(null)
   if (state.decompressController) { state.decompressGeneration += 1; state.decompressController.abort(); if (state.decompressRequestId) invoke('cloud', 'decompressCancel', state.decompressRequestId); state.decompressController = null; state.decompressRequestId = '' }
   $$('.overlay').forEach((d) => d.classList.remove('show'))
  }

  // Every destructive action funnels through here. The controller owns the
  // answer per call, so two callers can never cross wires.
  const confirmController = createConfirmController({ onChange: renderConfirmDialog })
  let confirmReturnFocus = null

  function renderConfirmDialog(spec) {
    const overlay = $('#dlg-confirm')
    if (!overlay) return
    if (!spec) {
      overlay.classList.remove('show')
      const target = confirmReturnFocus
      confirmReturnFocus = null
      if (target && typeof target.focus === 'function') target.focus()
      return
    }
    const title = $('#confirmTitle')
    const body = $('#confirmBody')
    const accept = $('#confirmAccept')
    const cancel = $('#confirmCancel')
    if (title) title.textContent = spec.title
    if (body) {
      body.textContent = spec.body
      body.hidden = !spec.body
    }
    if (cancel) cancel.textContent = spec.cancelLabel
    if (accept) {
      accept.textContent = spec.confirmLabel
      accept.classList.toggle('danger', !!spec.danger)
    }
    const options = $('#confirmOptions')
    if (options) {
      options.innerHTML = spec.options.map((option) => `<label class="field confirm-option"><input type="checkbox" data-confirm-option="${esc(option.key)}"${option.checked ? ' checked' : ''} /> <span>${esc(option.label)}</span></label>`).join('')
      $$('[data-confirm-option]', options).forEach((input) => {
        input.onchange = () => confirmController.toggleOption(input.dataset.confirmOption)
      })
    }
    overlay.classList.add('show')
    if (accept && typeof accept.focus === 'function') accept.focus()
  }

  function confirmDestructive(spec) {
    // Do not overwrite the first request's return-focus target when a second
    // caller arrives while its confirmation is still pending.
    if (confirmController.isPending()) return Promise.resolve(null)
    confirmReturnFocus = document.activeElement
    return confirmController.request(spec)
  }

  // Runs `action` only after the user confirms. Returns the answer so callers
  // can branch on the linked option values.
  async function withConfirm(spec, action) {
    const answer = await confirmDestructive(spec)
    if (!answer || !answer.confirmed) return null
    await action(answer.options || {})
    return answer
  }

  function defaultCloudDestination() {
    if (state.mode === 'files' && !state.query.trim()) {
      const crumbs = Array.isArray(state.crumbs) && state.crumbs.length
        ? state.crumbs
        : [{ id: '', name: __i18nRuntime.t("copy.5bb6c29d6e3b") }]
      const current = crumbs[crumbs.length - 1]
      return {
        id: String(state.parentId || ''),
        name: state.parentId ? String(current.name || __i18nRuntime.t("copy.0007d85c0496")) : __i18nRuntime.t("copy.3a8a35d6d968"),
        path: state.parentId ? crumbs.map((crumb) => crumb.name).join(' / ') : __i18nRuntime.t("copy.3a8a35d6d968"),
      }
    }
    return { id: '', name: __i18nRuntime.t("copy.3a8a35d6d968"), path: __i18nRuntime.t("copy.3a8a35d6d968") }
  }

  function renderCloudDestination() {
    const destination = state.cloudDialog.destination || defaultCloudDestination()
    const name = $('#cloudDestinationName')
    if (name) {
      name.textContent = destination.name || __i18nRuntime.t("copy.3a8a35d6d968")
      name.title = destination.path || destination.name || __i18nRuntime.t("copy.3a8a35d6d968")
    }
  }

  function setCloudDialogBusy(busy) {
    state.cloudDialog.busy = !!busy
    for (const id of ['cloudClose', 'cloudCancel', 'cloudChangeDestination', 'cloudTorrentCreate', 'cloudSubmit']) {
      const element = $('#' + id)
      if (element) element.disabled = !!busy
    }
    const input = $('#cloudLinks')
    if (input) input.readOnly = !!busy
    const submit = $('#cloudSubmit')
    if (submit) submit.textContent = busy ? __i18nRuntime.t("copy.f5fd2680d8c4") : __i18nRuntime.t("copy.25792ec188a8")
  }

  function openCloudDownloadDialog() {
    state.cloudDialog.destination = defaultCloudDestination()
    const input = $('#cloudLinks')
    const summary = $('#cloudSummary')
    if (input) input.value = ''
    if (summary) summary.textContent = ''
    renderCloudDestination()
    setCloudDialogBusy(false)
    openDialog('dlg-cloud-download')
    setTimeout(() => input && input.focus(), 40)
  }

  function cloudLineSummary(result) {
    const failed = (result.failedLines || []).map((entry) => Number(entry.line)).filter(Number.isFinite)
    const unattempted = (result.unattemptedLines || []).map(Number).filter(Number.isFinite)
    const parts = []
    if (failed.length) parts.push(`${__i18nRuntime.t("copy.dae828fe4fb7")} ${failed.join('、')} ${__i18nRuntime.t("copy.a7e77fdeb86e")}`)
    if (unattempted.length) parts.push(`${__i18nRuntime.t("copy.dae828fe4fb7")} ${unattempted.join('、')} ${__i18nRuntime.t("copy.e30758c49ec7")}`)
    return parts.join('；') || __i18nRuntime.t("copy.d337abc5f265")
  }

  function remainingCloudLines(text, result) {
    const wanted = new Set([
      ...(result.failedLines || []).map((entry) => Number(entry.line)),
      ...(result.unattemptedLines || []).map(Number),
    ])
    return String(text || '').split(/\r?\n/)
      .filter((_line, index) => wanted.has(index + 1))
      .join('\n')
  }

  async function handleCloudCreateResult(result, originalText, fromTorrent = false) {
    const succeeded = Number(result && result.succeeded) || 0
    const total = Number(result && result.total) || 0
    const failed = Number(result && result.failed) || 0
    const unattempted = Array.isArray(result && result.unattemptedLines) ? result.unattemptedLines.length : 0
    if (succeeded > 0) await loadTasks()
    if (succeeded > 0 && succeeded === total && failed === 0 && unattempted === 0) {
      closeDialogs()
      toast(succeeded > 1 ? `${__i18nRuntime.t("copy.62cfc53516b6")} ${succeeded} ${__i18nRuntime.t("copy.b586c7c456bf")}` : __i18nRuntime.t("copy.a536d21226a0"))
      return
    }
    const summary = $('#cloudSummary')
    if (summary) summary.textContent = cloudLineSummary(result || {})
    const input = $('#cloudLinks')
    if (!fromTorrent && input && succeeded > 0) input.value = remainingCloudLines(originalText, result || {})
  }

  async function submitCloudLinks() {
    if (state.cloudDialog.busy) return
    const input = $('#cloudLinks')
    const originalText = input ? input.value : ''
    if (!originalText.trim()) {
      const summary = $('#cloudSummary')
      if (summary) summary.textContent = __i18nRuntime.t("copy.d42ff1f2e736")
      return
    }
    const summary = $('#cloudSummary')
    if (summary) summary.textContent = ''
    setCloudDialogBusy(true)
    try {
      const response = await invoke('cloud', 'createLinks', originalText, state.cloudDialog.destination.id)
      if (!response || !response.ok) throw new Error((response && response.reason) || __i18nRuntime.t("copy.5e1a4831c644"))
      await handleCloudCreateResult(response.value || {}, originalText)
    } catch (error) {
      if (summary) summary.textContent = error.message || __i18nRuntime.t("copy.5e1a4831c644")
    } finally {
      setCloudDialogBusy(false)
    }
  }

  async function submitCloudTorrent() {
    if (state.cloudDialog.busy) return
    const summary = $('#cloudSummary')
    if (summary) summary.textContent = ''
    setCloudDialogBusy(true)
    try {
      if (!window.pikpak || typeof window.pikpak.createCloudTaskFromTorrent !== 'function') {
        throw new Error(__i18nRuntime.t("copy.131d1094e088"))
      }
      const response = await window.pikpak.createCloudTaskFromTorrent(state.cloudDialog.destination.id)
      if (!response || !response.ok) throw new Error((response && response.reason) || __i18nRuntime.t("copy.6e955092f3d5"))
      if (response.value && response.value.cancelled) return
      await handleCloudCreateResult(response.value || {}, '', true)
    } catch (error) {
      if (summary) summary.textContent = error.message || __i18nRuntime.t("copy.6e955092f3d5")
    } finally {
      setCloudDialogBusy(false)
    }
  }

  function extractShareIdFromLink(text) {
    const trimmed = (text || '').trim()
    if (!trimmed) return ''
    let url = null
    try {
      url = new URL(trimmed)
    } catch {
      url = null
    }
    if (url) {
      const fromQuery = (url.searchParams.get('share_id') || url.searchParams.get('id') || '').trim()
      if (fromQuery) return fromQuery
      const parts = url.pathname.split('/').filter(Boolean)
      for (let i = 0; i + 1 < parts.length; i++) {
        if (parts[i] === 's') return decodeURIComponent(parts[i + 1]).trim()
      }
    }
    let match = trimmed.match(/(?:share_id|id)=([A-Za-z0-9_-]+)/i)
    if (match) return match[1]
    match = trimmed.match(/\/s\/([A-Za-z0-9_-]+)/i)
    return match ? match[1] : ''
  }

  function extractSharePassCodeFromLink(text) {
    const trimmed = (text || '').trim()
    if (!trimmed) return ''
    let url = null
    try {
      url = new URL(trimmed)
    } catch {
      url = null
    }
    if (url) {
      for (const key of ['pass_code', 'passcode', 'pwd', 'code']) {
        const value = (url.searchParams.get(key) || '').trim()
        if (value) return value
      }
    }
    const match = trimmed.match(/(?:pass_code|passcode|pwd|code)=([A-Za-z0-9_-]+)/i)
    return match ? match[1] : ''
  }

  function shareInputFromFields(urlText, passText) {
    const raw = (urlText || '').trim()
    const typedPass = (passText || '').trim()
    return {
      id: extractShareIdFromLink(raw) || raw,
      pass: typedPass || extractSharePassCodeFromLink(raw),
    }
  }

  function setPhraseSupport(available) {
    state.phraseSupport = available
    const tools = $('#phraseTools')
    if (tools) tools.hidden = !available
  }

  function rememberPhraseCapability(result) {
    const code = String(result && result.code || '')
    if (code === 'phrase_unsupported' || code === 'phrase_contract_unsupported') {
      setPhraseSupport(false)
      toast(__i18nRuntime.t("phase15.phraseUnsupported"), false)
      return true
    }
    return false
  }

  async function copyPhraseCode(code) {
    const value = String(code || '').trim()
    if (!value) return
    try {
      const result = window.pikpak && typeof window.pikpak.writeClipboard === 'function'
        ? await window.pikpak.writeClipboard(value)
        : { ok: false }
      toast(result && result.ok === false ? __i18nRuntime.t("phase12.copyManually") : __i18nRuntime.t("phase15.phraseReady"), !(result && result.ok === false))
    } catch { toast(__i18nRuntime.t("phase12.copyManually"), false) }
  }

  function toggleSaveShareBtn(show) {
    const btn = $('#saveShareBtn')
    if (!btn) return
   btn.hidden = !show
   btn.style.display = show ? '' : 'none'
 }

  async function openSharedContent(shareInput) {
    const generation = ++state.shareRequestGeneration
    const opened = {
      id: shareInput.id,
      pass: shareInput.pass,
      files: [],
      nextPageToken: '',
      selectedIds: new Set(),
      pageInFlight: '',
      busy: true,
      error: '',
      generation,
    }
    state.openedShare = opened
    toggleSaveShareBtn(false)
    renderShares()
    const res = await invoke('client', 'shareGet', opened.id, opened.pass, '')
    if (state.shareRequestGeneration !== generation || state.openedShare !== opened) return
    if (!res || !res.ok) {
      opened.busy = false
      opened.error = (res && res.reason) || __i18nRuntime.t("copy.66c13ddf3dce")
      renderShares()
      return
    }
    const value = res.value || {}
    if (value.ok === false) {
      opened.busy = false
      opened.error = value.error || __i18nRuntime.t("copy.15c496fda9b2")
      renderShares()
      return
    }
    opened.files = (value.files || []).map(normalizeFile)
    opened.nextPageToken = value.nextPageToken || ''
    opened.busy = false
    renderShares()
  }

  async function loadMoreOpenedShare() {
    const opened = state.openedShare
    if (!opened || !opened.nextPageToken || opened.pageInFlight) return
    const generation = opened.generation
    const pageToken = opened.nextPageToken
    const requestToken = `${generation}:${pageToken}`
    opened.pageInFlight = requestToken
    try {
      const res = await invoke('client', 'shareGet', opened.id, opened.pass, pageToken)
      if (state.openedShare !== opened || state.shareRequestGeneration !== generation ||
          opened.pageInFlight !== requestToken) return
      if (!res || !res.ok) throw new Error((res && res.reason) || __i18nRuntime.t("copy.d26d310173d2"))
      const value = res.value || {}
      if (value.ok === false) throw new Error(value.error || __i18nRuntime.t("copy.9ea92b13b77d"))
      const incoming = uniqueNewFiles(opened.files, (value.files || []).map(normalizeFile))
      opened.files = opened.files.concat(incoming)
      opened.nextPageToken = value.nextPageToken || ''
      renderShares()
    } catch (err) {
      if (state.openedShare === opened && opened.pageInFlight === requestToken) {
        toast(err.message || String(err), false)
      }
    } finally {
      if (state.openedShare === opened && opened.pageInFlight === requestToken) {
        opened.pageInFlight = ''
      }
    }
  }

  // Folder picker owns navigation, breadcrumbs, pagination and request generation.
  function pickFolder(title, excludedFolderId = '', returnDetails = false) {
    return new Promise((resolve, reject) => {
      const titleEl = $('#folderPickTitle')
      if (titleEl) titleEl.textContent = title || __i18nRuntime.t("copy.fd9a9d4e92f6")
      const listEl = $('#folderList')
      if (!listEl) { reject(new Error(__i18nRuntime.t("copy.1d4c5d18b2ef"))); return }
      const crumbEl = $('#folderPickCrumb')
      const moreBtn = $('#folderPickMore')
      const currentBtn = $('#folderPickCurrent')
      let parentId = ''
      let crumbs = [{ id: '', name: __i18nRuntime.t("copy.813d21c55c4a") }]
      let folders = []
      let nextPageToken = ''
      let requestGeneration = 0
      let pageInFlight = ''
      const closeClosers = []
      const cleanup = () => {
        requestGeneration += 1
        closeClosers.forEach((fn) => fn())
      }
      const done = (val) => { cleanup(); closeDialogs(); resolve(val) }
      const cancel = () => { cleanup(); closeDialogs(); reject(new Error('cancelled')) }
      const folderDialog = $('#dlg-folder')
      if (folderDialog) {
        const previousBackdropHandler = folderDialog.onmousedown
        const onFolderBackdrop = (event) => {
          if (event.target === folderDialog) cancel()
        }
        folderDialog.onmousedown = onFolderBackdrop
        closeClosers.push(() => {
          if (folderDialog.onmousedown === onFolderBackdrop) {
            folderDialog.onmousedown = previousBackdropHandler
          }
        })
      }
      const renderPicker = () => {
        if (crumbEl) {
          crumbEl.innerHTML = crumbs.map((crumb, index) =>
            `<a data-folder-crumb="${index}">${esc(crumb.name)}</a>${index < crumbs.length - 1 ? '<span class="sep">/</span>' : ''}`
          ).join('')
          $$('[data-folder-crumb]', crumbEl).forEach((node) => {
            node.onclick = () => {
              const index = Number(node.dataset.folderCrumb)
              crumbs = crumbs.slice(0, index + 1)
              parentId = crumbs[crumbs.length - 1].id
              loadPickerPage(false)
            }
          })
        }
        listEl.innerHTML = folders.length
          ? folders.map((folder) => `<div class="fitem" data-folder-id="${esc(folder.id)}">${icon('folder')}<span>${esc(folder.name)}</span><span class="grow"></span>${icon('chev-r', 'icon icon-sm')}</div>`).join('')
          : __i18nRuntime.t("copy.dc56993d8038")
        $$('[data-folder-id]', listEl).forEach((node) => {
          node.onclick = () => {
            const folder = folders.find((item) => item.id === node.dataset.folderId)
            if (!folder) return
            parentId = folder.id
            crumbs.push({ id: folder.id, name: folder.name })
            loadPickerPage(false)
          }
        })
        if (moreBtn) moreBtn.hidden = !nextPageToken
        if (currentBtn) currentBtn.textContent = `${__i18nRuntime.t("copy.70b208202ce5")}“${crumbs[crumbs.length - 1].name}”`
      }
      const loadPickerPage = async (append) => {
        if (append && (!nextPageToken || pageInFlight)) return
        const generation = ++requestGeneration
        const viewId = parentId
        const token = append ? nextPageToken : ''
        pageInFlight = `${generation}:${viewId}:${token}`
        if (!append) {
          folders = []
          listEl.innerHTML = __i18nRuntime.t("copy.3c18c48d051f")
        }
        try {
          const page = await checked(() => invoke('client', 'listFiles', viewId, token))
          if (generation !== requestGeneration || parentId !== viewId) return
          const incoming = uniqueNewFiles(
            folders,
            (page.files || []).map(normalizeFile)
              .filter((file) => isFolder(file) && file.id !== excludedFolderId)
          )
          folders = append ? folders.concat(incoming) : incoming
          nextPageToken = page.nextPageToken || ''
          renderPicker()
        } catch (err) {
          if (generation !== requestGeneration || parentId !== viewId) return
          listEl.innerHTML = `<div class="fitem" style="color:var(--muted)">${esc(err.message || __i18nRuntime.t("copy.f6b7a41e5600"))}</div>`
          nextPageToken = ''
          if (moreBtn) moreBtn.hidden = true
        } finally {
          if (generation === requestGeneration) pageInFlight = ''
        }
      }
      const selectedValue = () => returnDetails
        ? {
            id: parentId,
            name: parentId ? crumbs[crumbs.length - 1].name : __i18nRuntime.t("copy.3a8a35d6d968"),
            path: parentId ? crumbs.map((crumb) => crumb.name).join(' / ') : __i18nRuntime.t("copy.3a8a35d6d968"),
          }
        : parentId
      const rootBtn = $('#folderPickRoot')
      if (rootBtn) {
        const onRoot = () => {
          parentId = ''
          crumbs = [{ id: '', name: __i18nRuntime.t("copy.813d21c55c4a") }]
          done(selectedValue())
        }
        rootBtn.onclick = onRoot
        closeClosers.push(() => { rootBtn.onclick = null })
      }
      if (currentBtn) {
        currentBtn.onclick = () => done(selectedValue())
        closeClosers.push(() => { currentBtn.onclick = null })
      }
      if (moreBtn) {
        moreBtn.onclick = () => loadPickerPage(true)
        closeClosers.push(() => { moreBtn.onclick = null })
      }
      $$('[data-close]', $('#dlg-folder') || document).forEach((el) => {
        const onClose = () => cancel()
        el.addEventListener('click', onClose)
        closeClosers.push(() => el.removeEventListener('click', onClose))
      })
      openDialog('dlg-folder')
      loadPickerPage(false)
    })
  }

  function renderActiveFileSurface() {
    if (state.mode === 'recent' || state.mode === 'starred') renderCollection()
    else renderFiles()
  }

  function collectionTitle() {
    return state.mode === 'starred' ? __i18nRuntime.t("copy.603fa1ceb202") : __i18nRuntime.t("copy.4b04dbaa68d0")
  }

  function renderCollection() {
    renderSelectionToolbar()
    const area = $('#collectionArea')
    const title = $('#collectionTitle')
    const sub = $('#collectionSub')
    const status = $('#collectionStatus')
    if (title) title.textContent = collectionTitle()
    if (sub) sub.textContent = state.mode === 'starred'
      ? __i18nRuntime.t("copy.f4bf4ec8c09f")
      : __i18nRuntime.t("copy.a85166e0026a")
    if (status) {
      const indexState = state.searchIndexStatus && state.searchIndexStatus.status
      status.textContent = state.busy
        ? __i18nRuntime.t("copy.2d942b2d20d1")
        : (state.collectionMessage || (indexState === 'stale' ? __i18nRuntime.t("copy.595b12a0154b") : `${state.collectionFiles.length} ${__i18nRuntime.t("copy.64728a772742")}`))
    }
    if (!area) return
    if (state.busy) {
      resetFileSurface(area, emptyHTML('cloud', __i18nRuntime.t("copy.3667cb105a26"), `${__i18nRuntime.t("copy.62e515619181")}${collectionTitle()}`))
      return
    }
    if (!state.collectionFiles.length) {
      resetFileSurface(area, emptyHTML(
        state.mode === 'starred' ? 'star' : 'inbox',
        state.collectionMessage ? __i18nRuntime.t("copy.46af2417c4e9") : `${collectionTitle()}${__i18nRuntime.t("copy.c7478bb67df1")}`,
        state.collectionMessage || (state.mode === 'starred' ? __i18nRuntime.t("copy.4dc28b5e742b") : __i18nRuntime.t("copy.19e9e79c7f14"))
      ))
      return
    }
    const surface = reconcileFileSurface(area, state.collectionFiles, state.layout)
    renderFileLoadMore(area, surface, {
      hasNext: state.collectionNextOffset !== null,
      load: () => loadCollection(true),
    })
  }

  function historyFile(entry) {
    return normalizeFile({
      id: entry.fileId,
      name: entry.name,
      mimeType: entry.mimeType || 'video/*',
      kind: 'drive#file',
      duration: entry.duration,
      modified: Math.floor(Number(entry.viewedAt || 0) / 1000),
    })
  }

  function renderHistory() {
    const area = $('#historyArea')
    const count = $('#historyCount')
    if (count) count.textContent = `${state.history.length} ${__i18nRuntime.t("copy.64728a772742")}`
    if (!area) return
    if (state.busy) {
      area.innerHTML = emptyHTML('film', __i18nRuntime.t("copy.3667cb105a26"), __i18nRuntime.t("copy.ec79f5c0634f"))
      return
    }
    if (!state.history.length) {
      area.innerHTML = emptyHTML('film', __i18nRuntime.t("copy.159094f9f440"), __i18nRuntime.t("copy.c0f26b61f9df"))
      return
    }
    area.innerHTML = state.history.map((entry) => {
      const duration = Math.max(0, Number(entry.duration) || 0)
      const position = Math.max(0, Math.min(duration || Number.MAX_SAFE_INTEGER, Number(entry.position) || 0))
      const pct = duration ? Math.min(100, position / duration * 100) : 0
      return `<button class="row-card history-row" data-history-id="${esc(entry.fileId)}">
        <span class="ava">${icon('film')}</span>
        <div><div class="ic-line"><span>${esc(entry.name)}</span></div>
        <div class="detail">${__i18nRuntime.t("copy.47184a72b7f7")} ${fmtDur(position)} / ${fmtDur(duration)} · ${fmtDate(entry.viewedAt)}</div>
        <div class="progress"><i style="width:${pct}%"></i></div></div>
        <span class="row-actions">${icon('play')}</span>
      </button>`
    }).join('')
    $$('[data-history-id]', area).forEach((row) => {
      row.onclick = () => {
        const entry = state.history.find((item) => item.fileId === row.dataset.historyId)
        if (entry) openMediaWindow(historyFile(entry))
      }
    })
  }

  async function moveOrCopy(file, op) {
    const files = state.selection.has(file.id) ? selectedItems() : [file]
    const ids = files.map((item) => item.id).filter(Boolean)
    try {
      const dest = await pickFolder(op === 'move' ? __i18nRuntime.t("copy.ac9d34fdc612") : __i18nRuntime.t("copy.a8478c1e6cbc"), files.length === 1 ? file.id : '')
      if (files.length > 1) {
        await runBatchMutation(
          () => invoke('client', op === 'move' ? 'batchMove' : 'batchCopy', ids, dest),
          reloadFileSurface,
          op === 'move' ? __i18nRuntime.t("copy.591f3aa55fda")
            : __i18nRuntime.t("copy.4edd1d00875d")
        )
      } else {
        await runMutation(
          () => invoke('client', op === 'move' ? 'moveFile' : 'copyFile', file.id, dest),
          reloadFileSurface,
          op === 'move' ? __i18nRuntime.t("copy.3bf6e46e2dac") : __i18nRuntime.t("copy.e381a5763d5f")
        )
      }
    } catch (err) {
      // pickFolder rejects on cancel; silently ignore those. Surface real errors.
      if (err && err.message !== 'cancelled') toast(err.message || String(err), false)
    }
  }

  function reloadFileSurface() {
    if (state.mode === 'recent' || state.mode === 'starred') return loadCollection(false)
    return loadFiles({ force: true })
  }

  async function queueSelectedDownloads(files) {
    const items = files.filter(Boolean)
    if (!items.length) return
    try {
      const settings = await checked(() => invoke('settings', 'get'))
      let downloadPath = String(settings && settings.downloadPath || '')
      if (!downloadPath) {
        const chosen = await checked(() => invoke('transfers', 'pickDownloadDirectory'))
        if (chosen) await checked(() => invoke('transfers', 'setDownloadDirectory', chosen))
        downloadPath = String(chosen || '')
      }
      if (!downloadPath) { toast(__i18nRuntime.t("copy.b8d755809cd9"), false); return }
      const preferences = settings && settings.preferences ? settings.preferences : {}
      if (preferences.askDownloadPath !== false) {
        const answer = await requestDownloadConfirmation(downloadPath)
        if (!answer || !answer.confirmed) { toast(__i18nRuntime.t("copy.cc9633e93f9e"), false); return }
        if (answer.skip) await checked(() => invoke('settings', 'set', 'askDownloadPath', false))
      }
      setMode('downloads')
      let queued = 0
      let failed = 0
      for (const file of items) {
        try {
          if (isFolder(file)) {
            const result = await invoke('transfers', 'downloadFolder', file.id, file.name)
            if (!result || !result.ok || !result.value) throw new Error((result && result.reason) || __i18nRuntime.t("copy.4292b535f921"))
            const folderResult = result.value
            const folderQueued = Math.max(0, Number(folderResult.queued) || 0)
            const folderFailed = Math.max(0, Number(folderResult.failedCount) || 0)
            queued += folderQueued
            failed += folderFailed
          } else {
            const resolved = await checked(() => invoke('client', 'resolveFileUrl', file.id))
            const directUrl = typeof resolved === 'string' ? resolved : resolved.url
            const result = await invoke('transfers', 'downloadUrl', file.id, file.name, directUrl)
            if (!result || !result.ok) throw new Error((result && result.reason) || __i18nRuntime.t("copy.c3cf2aef4403"))
            queued += 1
          }
        } catch {
          failed += 1
        }
      }
      if (failed) toast(`${__i18nRuntime.t("copy.7def193a1b27")} ${queued} ${__i18nRuntime.t("copy.06c4fc2e69ac")}，${failed} ${__i18nRuntime.t("copy.0311b7db9559")}`, false)
      else toast(`${__i18nRuntime.t("copy.7def193a1b27")} ${queued} ${__i18nRuntime.t("copy.06c4fc2e69ac")}`)
    } catch (err) {
      toast(err.message || String(err), false)
    }
  }

  function batchIdsFor(file) {
    return (state.selection.has(file.id) ? selectedItems() : [file]).map((item) => item.id).filter(Boolean)
  }

  function confirmBatchTrash(file) {
    const ids = batchIdsFor(file)
    if (!ids.length) return
    const count = ids.length
    return withConfirm({
      title: `${__i18nRuntime.t("copy.e7a805cc9f37")} ${count} ${__i18nRuntime.t("copy.d3c450dd3c70")}？`,
      body: `${__i18nRuntime.t("copy.3683f5e07df4")} ${count} ${__i18nRuntime.t("copy.e0f609bdd6ff")}。`,
      confirmLabel: __i18nRuntime.t("copy.e7a805cc9f37"),
    }, () => runBatchMutation(
      () => invoke('client', 'batchTrash', ids), reloadFileSurface, __i18nRuntime.t("copy.b33b929c7f07")
    ), true)
  }

  function confirmBatchDelete(file, reload) {
    const ids = batchIdsFor(file)
    if (!ids.length) return
    const count = ids.length
    return withConfirm({
      title: `${__i18nRuntime.t("copy.8c0b37b68409")} ${count} ${__i18nRuntime.t("copy.d3c450dd3c70")}？`,
      body: __i18nRuntime.t("copy.0852f1d3ea20"),
      confirmLabel: __i18nRuntime.t("copy.8c0b37b68409"),
    }, () => runBatchMutation(
      () => invoke('client', 'batchDelete', ids), reload, __i18nRuntime.t("copy.8c0b37b68409")
    ), true)
  }

  function handleSelectionAction(action) {
    if (action === 'clear') { clearSelection(); return }
    if (action === 'all') {
      const visible = visibleSelectionItems()
      setSelection(visible.map((item) => item.id), visible.at(-1) && visible.at(-1).id)
      return
    }
    const files = selectedItems()
    if (!files.length) return
    if (action === 'download') { void queueSelectedDownloads(files); return }
    if (action === 'share') { openDialog('dlg-share'); return }
  }

  function openContext(x, y, file, origin = null) {
    const ctx = $('#ctx')
    if (!ctx || !file) return
    const returnFocus = origin && origin.isConnected && typeof origin.focus === 'function'
      ? origin
      : document.activeElement
    const trash = state.mode === 'trash'
    const files = state.selection.has(file.id) ? selectedItems() : [file]
    const multi = files.length > 1
    const ids = files.map((item) => item.id).filter(Boolean)
    const image = isImage(file)
    const video = isVideo(file)
    const media = image || video
    const actions = trash
      ? [
        [ 'restore', multi ? `${__i18nRuntime.t("copy.79748ca1c6e5")} ${files.length} ${__i18nRuntime.t("copy.64728a772742")}` : __i18nRuntime.t("copy.79748ca1c6e5"), () => multi
          ? runBatchMutation(() => invoke('client', 'batchUntrash', ids), loadTrash, __i18nRuntime.t("copy.79748ca1c6e5"))
          : runMutation(() => invoke('client', 'restoreFiles', [file.id]), loadTrash, __i18nRuntime.t("copy.6aa9ad7241b5")) ],
        ['trash', multi ? `${__i18nRuntime.t("copy.8c0b37b68409")} ${files.length} ${__i18nRuntime.t("copy.64728a772742")}` : __i18nRuntime.t("copy.8c0b37b68409"), () => multi
          ? confirmBatchDelete(file, loadTrash)
          : withConfirm({
            title: __i18nRuntime.t("copy.ae22487bef51"),
            body: `“${file.name}”${__i18nRuntime.t("copy.6f541298fbf2")}，${__i18nRuntime.t("copy.877d91d42a2a")}。`,
            confirmLabel: __i18nRuntime.t("copy.8c0b37b68409"),
          }, () => runMutation(() => invoke('client', 'deleteFiles', [file.id]), loadTrash, __i18nRuntime.t("copy.21ae7be06315"))), true],
      ]
      : [
        ...(multi ? [] : [[isFolder(file) ? 'folder' : (image ? 'image' : (video ? 'play' : 'download')), isFolder(file) ? __i18nRuntime.t("copy.65fc81e16119") : (media ? (image ? __i18nRuntime.t("copy.9b18613a60c7") : __i18nRuntime.t("copy.af7d6e03da10")) : __i18nRuntime.t("copy.ccd0c0305ce3")), () => openFile(file)]]),
        ['download', multi ? `${__i18nRuntime.t("copy.2b9d013177da")} ${files.length} ${__i18nRuntime.t("copy.64728a772742")}` : (isFolder(file) ? __i18nRuntime.t("copy.af0bdd1ea737") : __i18nRuntime.t("copy.2b9d013177da")), () => multi ? queueSelectedDownloads(files) : queueDownload(file)],
        ...(multi ? [] : [['details', __i18nRuntime.t("phase10.details"), () => showFileDetails(file)], ['edit', __i18nRuntime.t("copy.1cd80fd7a8b3"), () => {
          const input = $('#rnName')
          if (input) input.value = file.name
          openDialog('dlg-rename')
        }]]),
        ['move', multi ? `${__i18nRuntime.t("copy.591f3aa55fda")} ${files.length} ${__i18nRuntime.t("copy.6c3f42a3999c")}…` : __i18nRuntime.t("copy.60f0d6d5b68f"), () => moveOrCopy(file, 'move')],
        ['copy', multi ? `${__i18nRuntime.t("copy.4edd1d00875d")} ${files.length} ${__i18nRuntime.t("copy.6c3f42a3999c")}…` : __i18nRuntime.t("copy.33771a2df3aa"), () => moveOrCopy(file, 'copy')],
        ['star', multi ? __i18nRuntime.t("copy.63b6b2a0ae41") : (file.starred ? __i18nRuntime.t("copy.b1ceacc57301") : __i18nRuntime.t("copy.160f0e0ef0ad")), () => multi
          ? runBatchMutation(() => invoke('client', 'batchStar', ids, !files.every((item) => item.starred)), reloadFileSurface, __i18nRuntime.t("copy.1801ad5a5866"))
          : toggleStar(file)],
        ['share', multi ? `${__i18nRuntime.t("copy.fcbd0932929e")} ${files.length} ${__i18nRuntime.t("copy.addc04b076b8")}` : __i18nRuntime.t("copy.cf72f8f39d8d"), () => openDialog('dlg-share')],
        ['trash', multi ? `${__i18nRuntime.t("copy.e7a805cc9f37")}（${files.length} ${__i18nRuntime.t("copy.64728a772742")}）` : __i18nRuntime.t("copy.e7a805cc9f37"), () => multi
          ? confirmBatchTrash(file)
          : withConfirm({
            title: __i18nRuntime.t("copy.945e4e5272d4"),
            body: `“${file.name}”${__i18nRuntime.t("copy.adbbf8c38e1c")}，15 ${__i18nRuntime.t("copy.c766bde9784c")}。`,
            confirmLabel: __i18nRuntime.t("copy.e7a805cc9f37"),
          }, () => runMutation(() => invoke('client', 'trashFile', file.id), reloadFileSurface, __i18nRuntime.t("copy.3cb7d25e07fd"))), true],
      ]
    ctx.innerHTML = actions.map(([i, t, _fn, danger]) => `<button class="${danger ? 'danger' : ''}" data-action="${esc(t)}">${icon(i)}${esc(t)}</button>`).join('')
    actions.forEach(([, t, fn], i) => {
      const b = ctx.children[i]
      if (b) b.onclick = () => {
        ctx.classList.remove('show')
        // A menu command itself becomes hidden before it opens a confirmation.
        // Restore the visible file action first so the dialog returns focus to
        // a usable trigger instead of a hidden context-menu button.
        if (returnFocus && returnFocus.isConnected && typeof returnFocus.focus === 'function') returnFocus.focus()
        fn()
      }
    })
    ctx.style.left = `${Math.min(x, window.innerWidth - 230)}px`
    ctx.style.top = `${Math.min(y, window.innerHeight - 240)}px`
    ctx.classList.add('show')
  }

  function bindControls() {
    const fileArea = $('#fileArea')
    if (fileArea && window.pikpak && typeof window.pikpak.queueDroppedUpload === 'function') {
      fileArea.dataset.dropHint = __i18nRuntime.t("phase10.dropHint")
      fileArea.addEventListener('dragover', (event) => { event.preventDefault(); fileArea.classList.add('drop-active') })
      fileArea.addEventListener('dragleave', () => fileArea.classList.remove('drop-active'))
      fileArea.addEventListener('drop', (event) => {
        event.preventDefault(); fileArea.classList.remove('drop-active')
        const files = event.dataTransfer && event.dataTransfer.files
        if (files && files.length) window.pikpak.queueDroppedUpload(files, state.parentId).then((result) => {
          if (result && result.ok === false) toast(result.reason || __i18nRuntime.t("copy.aa5a3016351d"), false)
        }).catch((error) => toast(error.message || String(error), false))
      })
    }
    resetInteractiveNodes()
    const typeFilter = $('#searchTypeFilter')
    const sourceFilter = $('#searchSourceFilter')
    const applySearchFilters = () => {
      state.searchFilters = { types: typeFilter && typeFilter.value ? [typeFilter.value] : [], sources: sourceFilter && sourceFilter.value ? [sourceFilter.value] : [] }
      if (state.query.trim()) runSearch(state.query)
    }
    if (typeFilter) typeFilter.onchange = applySearchFilters
    if (sourceFilter) sourceFilter.onchange = applySearchFilters
    const historyClear = $('#searchHistoryClear')
    if (historyClear) historyClear.onclick = () => { invoke('search', 'clearHistory'); const list = $('#searchHistoryList'); if (list) list.innerHTML = '' }
    const searchInput = $('#searchInput')
    if (searchInput) searchInput.onfocus = async () => {
      const history = await invoke('search', 'history')
      const list = $('#searchHistoryList')
      if (list && history && history.ok) list.innerHTML = (history.value || []).map(item => `<option value="${esc(item)}"></option>`).join('')
    }
    document.addEventListener('click', (e) => {
      if (!e.target.closest('#ctx')) {
        const ctx = $('#ctx')
        if (ctx) ctx.classList.remove('show')
      }
      if (!e.target.closest('#crumbWrap') && !e.target.closest('#sortWrap') && !e.target.closest('#uploadWrap')) closeFileBrowserMenus()
    })
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') closeFileBrowserMenus()
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a') {
        const target = event.target
        if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return
        if (!['files', 'recent', 'starred', 'trash'].includes(state.mode)) return
        event.preventDefault()
        const visible = visibleSelectionItems()
        setSelection(visible.map((item) => item.id), visible.at(-1) && visible.at(-1).id)
      }
    })
    $$('.nav-item[data-nav]').forEach((n) => {
      n.onclick = (e) => {
        e.preventDefault()
        setMode(n.dataset.nav)
      }
    })
    const up = $('#upBtn')
    if (up) up.onclick = () => {
      navigateToCrumb(state.crumbs.length - 2)
    }
    const refresh = $('#refreshBtn')
    if (refresh) refresh.onclick = () => {
      if (state.mode === 'files' && state.query.trim()) runSearch(state.query)
      else if (state.mode === 'files') loadFiles({ force: true })
      else setMode(state.mode)
    }
    let searchTimer = null
    const search = $('#searchInput')
    if (search) search.oninput = () => {
      state.query = search.value
      clearSelection(false)
      if (state.mode !== 'files') setMode('files')
      const clear = $('#searchClear')
      if (clear) clear.hidden = !state.query
      if (!state.query.trim()) {
        state.searchRequestGeneration += 1
        state.searchResults = null
        state.searchNextOffset = null
        state.searchMessage = ''
        state.searchBusy = false
        renderFiles()
      }
      else { clearTimeout(searchTimer); searchTimer = setTimeout(() => runSearch(state.query), 280) }
    }
    const clear = $('#searchClear')
    if (clear) clear.onclick = () => {
      state.query = ''
      clearSelection(false)
      state.searchRequestGeneration += 1
      state.searchResults = null
      state.searchNextOffset = null
      state.searchMessage = ''
      state.searchBusy = false
      if (search) search.value = ''
      clear.hidden = true
      renderFiles()
    }
    const rebuildSearch = $('#searchRebuildBtn')
    if (rebuildSearch) rebuildSearch.onclick = async () => {
      state.searchIndexStatus = {
        ...(state.searchIndexStatus || {}),
        status: 'building',
      }
      renderSearchIndexStatus()
      const started = await invoke('search', 'rebuild')
      if (!started || !started.ok) toast((started && started.reason) || __i18nRuntime.t("copy.0da8b2fdf1bd"), false)
      else toast(__i18nRuntime.t("copy.f745c605dfdd"))
      await loadSearchIndexStatus()
      if (state.query.trim()) runSearch(state.query)
    }
    const cancelSearch = $('#searchCancelBtn')
    if (cancelSearch) cancelSearch.onclick = async () => {
      const cancelled = await invoke('search', 'cancel')
      if (!cancelled || !cancelled.ok) toast((cancelled && cancelled.reason) || __i18nRuntime.t("copy.3e62ccb9d166"), false)
      await loadSearchIndexStatus()
    }
    const viewSeg = $('#viewSeg')
    if (viewSeg) viewSeg.onclick = (e) => {
      const b = e.target.closest('[data-view]')
      if (!b) return
      state.layout = b.dataset.view
      $$('#viewSeg button').forEach((x) => x.classList.toggle('active', x === b))
      renderActiveFileSurface()
    }
    const sort = $('#sortBtn')
    if (sort) sort.onclick = () => {
      state.sortMenuOpen = !state.sortMenuOpen
      state.crumbMenuOpen = false
      state.uploadMenuOpen = false
      syncFileBrowserMenus()
    }
    renderSortMenu()
    const upload = $('#uploadBtn')
    if (upload) upload.onclick = () => {
      if (state.uploadMenuOpen) closeFileBrowserMenus()
      else openUploadMenu()
    }
    if (upload) upload.onkeydown = (event) => {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault()
        openUploadMenu(event.key === 'ArrowDown' ? 0 : 1)
      }
    }
    const uploadMenu = $('#uploadMenu')
    if (uploadMenu) uploadMenu.onclick = (event) => {
      const option = event.target.closest('[data-upload-kind]')
      if (!option) return
      void queueUploadSelection(option.dataset.uploadKind)
    }
    if (uploadMenu) uploadMenu.onkeydown = (event) => {
      const items = $$('[data-upload-kind]', uploadMenu)
      const index = items.indexOf(document.activeElement)
      if (event.key === 'Escape') {
        event.preventDefault()
        closeFileBrowserMenus()
        upload.focus()
      } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Home' || event.key === 'End') {
        event.preventDefault()
        let next = index
        if (event.key === 'Home') next = 0
        else if (event.key === 'End') next = items.length - 1
        else if (event.key === 'ArrowDown') next = (Math.max(0, index) + 1) % items.length
        else next = (index <= 0 ? items.length : index) - 1
        focusUploadMenuItem(next)
      }
    }
    const transferFloatChip = $('#transferFloatChip')
    if (transferFloatChip) transferFloatChip.onclick = () => {
      state.transferFloatOpen = true
      if (!transferProjection || !transferProjection.render()) renderTransferFloat()
      syncTaskPoll()
      void refreshCloudTasks('full', { silent: true })
    }
    const transferFloatClose = $('#transferFloatClose')
    if (transferFloatClose) transferFloatClose.onclick = () => {
      state.transferFloatOpen = false
      stopTaskPoll()
      invalidateActiveTaskRefresh()
      renderTransferFloat()
    }
    const transferFloatCollapse = $('#transferFloatCollapse')
    if (transferFloatCollapse) transferFloatCollapse.onclick = () => {
      state.transferFloatOpen = false
      stopTaskPoll()
      invalidateActiveTaskRefresh()
      renderTransferFloat()
    }
    $$('[data-transfer-float-tab]').forEach((button) => {
      button.onclick = () => {
        state.transferFloatTab = button.dataset.transferFloatTab || 'cloud'
        state.transferFloatLimits[state.transferFloatTab] = 100
        state.transferFloatOpen = true
        if (state.transferFloatTab !== 'cloud') invalidateActiveTaskRefresh()
        if (!transferProjection || !transferProjection.render()) renderTransferFloat()
        syncTaskPoll()
        if (state.transferFloatTab === 'completed') void refreshCloudTasks('full', { silent: true })
      }
    })
    const transferFloatRefresh = $('#transferFloatRefresh')
    if (transferFloatRefresh) transferFloatRefresh.onclick = () => { void refreshSelectedTransferFloatTab() }
    const transferFloatDelete = $('#transferFloatDelete')
    if (transferFloatDelete) transferFloatDelete.onclick = clearTransferCompleted
    const cloudAction = $('#cloudDownloadAction')
    if (cloudAction) cloudAction.onclick = openCloudDownloadDialog
    $$('[data-transfer-tab]').forEach((button) => {
      button.onclick = () => {
        state.transferTab = button.dataset.transferTab || 'downloads'
        if (state.transferTab === 'offline') loadTasks()
        else if (!transferProjection || !transferProjection.render()) renderTransfers()
      }
    })
    const newFolder = $('#newFolderBtn')
    if (newFolder) newFolder.onclick = () => {
      const input = $('#nfName')
      if (input) input.value = ''
      openDialog('dlg-newfolder')
      setTimeout(() => input && input.focus(), 40)
    }
    const create = $('#nfCreate')
    if (create) create.onclick = () => {
      const name = ($('#nfName') && $('#nfName').value.trim()) || __i18nRuntime.t("copy.4e2204bec6c1")
      closeDialogs()
      runMutation(() => invoke('client', 'createFolder', name, state.parentId), loadFiles, `${__i18nRuntime.t("copy.62cfc53516b6")}：${name}`)
    }
    const nfName = $('#nfName')
    if (nfName) nfName.onkeydown = (e) => {
      if (e.key === 'Enter') create && create.click()
    }
    const saveRename = $('#rnSave')
    if (saveRename) saveRename.onclick = () => {
      const file = selectedFile()
      const name = ($('#rnName') && $('#rnName').value.trim()) || (file && file.name)
      if (!file || !name) return
      closeDialogs()
      runMutation(() => invoke('client', 'renameFile', file.id, name), reloadFileSurface, __i18nRuntime.t("copy.dc9fe43fb71e"))
    }
    const rnName = $('#rnName')
    if (rnName) rnName.onkeydown = (e) => {
      if (e.key === 'Enter') saveRename && saveRename.click()
    }
    const shareCreate = $('#shCreate')
    const shareExpire = $('#shExpire')
    const shareExpireCustom = $('#shExpireCustom')
    if (shareExpire) shareExpire.onchange = () => {
      if (shareExpireCustom) shareExpireCustom.hidden = shareExpire.value !== 'custom'
    }
    if (shareCreate) shareCreate.onclick = () => {
      const files = selectedItems()
      if (!files.length) return
      const pass = ($('#shPass') && $('#shPass').value.trim()) || ''
      let days = Number((shareExpire && shareExpire.value) || 7)
      if (shareExpire && shareExpire.value === 'custom') {
        const raw = shareExpireCustom && String(shareExpireCustom.value || '').trim()
        if (!/^\d+$/.test(raw) || Number(raw) < 1 || Number(raw) > 365) {
          toast(__i18nRuntime.t("phase15.invalidExpire"), false)
          return
        }
        days = Number(raw)
      }
      closeDialogs()
      runMutation(async () => {
        const result = await invoke('client', 'shareCreate', files.map((file) => file.id), pass, days)
        const share = result && (result.value || result)
        const link = share && (share.url || share.shareUrl || '')
        const text = link ? `${link}${pass ? `\n${pass}` : ''}` : ''
        if (!text) return result
        let copied = { ok: false }
        if (window.pikpak && typeof window.pikpak.writeClipboard === 'function') {
          try { copied = await window.pikpak.writeClipboard(text) } catch (_) {}
        }
        if (copied && copied.ok) return result
        const shareValue = result && result.value && typeof result.value === 'object' ? result.value : {}
        return { ...(result || {}), value: { ...shareValue, clipboardFailed: true } }
      }, loadShares, __i18nRuntime.t("copy.f357b70b0452"))
    }
    $$('[data-selection-action]').forEach((button) => {
      button.onclick = () => handleSelectionAction(button.dataset.selectionAction)
    })
    const clearTasks = $('#clearTasksBtn')
    if (clearTasks) clearTasks.onclick = () => withConfirm({
      title: __i18nRuntime.t("copy.4edda1173a18"),
      body: __i18nRuntime.t("copy.c10908333c53"),
      confirmLabel: __i18nRuntime.t("copy.de4ca1628607"),
    }, () => runMutation(() => invoke('cloud', 'clearTasks'), loadTasks, __i18nRuntime.t("copy.2c6e50550dc6")))
    const refreshTasks = $('#refreshTasksBtn')
    if (refreshTasks) refreshTasks.onclick = loadTasks
    const cloudSubmit = $('#cloudSubmit')
    if (cloudSubmit) cloudSubmit.onclick = submitCloudLinks
    const cloudTorrent = $('#cloudTorrentCreate')
    if (cloudTorrent) cloudTorrent.onclick = submitCloudTorrent
    const closeCloud = () => {
      if (!state.cloudDialog.busy) closeDialogs()
    }
    const cloudCancel = $('#cloudCancel')
    if (cloudCancel) cloudCancel.onclick = closeCloud
    const cloudClose = $('#cloudClose')
    if (cloudClose) cloudClose.onclick = closeCloud
    const cloudLinks = $('#cloudLinks')
    if (cloudLinks) cloudLinks.onkeydown = (event) => {
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
        event.preventDefault()
        submitCloudLinks()
      }
    }
    const cloudChangeDestination = $('#cloudChangeDestination')
    if (cloudChangeDestination) cloudChangeDestination.onclick = async () => {
      if (state.cloudDialog.busy) return
      const cloudOverlay = $('#dlg-cloud-download')
      if (cloudOverlay) cloudOverlay.classList.remove('show')
      try {
        state.cloudDialog.destination = await pickFolder(__i18nRuntime.t("copy.dc27dae2dd36"), '', true)
        renderCloudDestination()
      } catch (error) {
        if (error && error.message !== 'cancelled') toast(error.message || String(error), false)
      } finally {
        openDialog('dlg-cloud-download')
      }
    }
    const refreshShares = $('#refreshSharesBtn')
    if (refreshShares) refreshShares.onclick = () => {
      const opened = state.openedShare
      if (opened) openSharedContent({ id: opened.id, pass: opened.pass })
      else loadShares()
    }
    const openShare = $('#openShareBtn')
    if (openShare) openShare.onclick = () => {
      const shareInput = shareInputFromFields(
        ($('#openShareUrl') && $('#openShareUrl').value) || '',
        ($('#openSharePass') && $('#openSharePass').value) || ''
      )
      if (!shareInput.id) {
        toast(__i18nRuntime.t("copy.f71a8c2fa920"), false)
        return
      }
      openSharedContent(shareInput)
    }
    const phraseTools = $('#phraseTools')
    const phraseInput = $('#phraseInput')
    const phraseCode = $('#phraseCode')
    const phraseCopy = $('#phraseCopy')
    if (phraseTools) phraseTools.hidden = !state.phraseSupport
    const phraseQuery = $('#phraseQuery')
    if (phraseQuery) phraseQuery.onclick = async () => {
      const code = phraseInput && String(phraseInput.value || '').trim()
      if (!code) return
      const result = await invoke('client', 'phraseQuery', code)
      if (!result || !result.ok) {
        if (!rememberPhraseCapability(result)) toast((result && result.reason) || __i18nRuntime.t("copy.66c13ddf3dce"), false)
        return
      }
      const value = result.value || {}
      state.phraseCode = String(value.shareCode || '')
      if (phraseCode) { phraseCode.hidden = !state.phraseCode; phraseCode.textContent = state.phraseCode }
      if (phraseCopy) phraseCopy.hidden = !state.phraseCode
      toast(__i18nRuntime.t("phase15.phraseReady"), true)
    }
    const phraseCreate = $('#phraseCreate')
    if (phraseCreate) phraseCreate.onclick = async () => {
      const files = selectedItems()
      if (!files.length) return
      const result = await invoke('client', 'phraseCreate', files.map((file) => file.id), 7)
      if (!result || !result.ok) {
        if (!rememberPhraseCapability(result)) toast((result && result.reason) || __i18nRuntime.t("copy.66c13ddf3dce"), false)
        return
      }
      const value = result.value || {}
      state.phraseCode = String(value.shareCode || '')
      if (phraseInput) phraseInput.value = state.phraseCode
      if (phraseCode) { phraseCode.hidden = !state.phraseCode; phraseCode.textContent = state.phraseCode }
      if (phraseCopy) phraseCopy.hidden = !state.phraseCode
      await copyPhraseCode(state.phraseCode)
    }
    if (phraseCopy) phraseCopy.onclick = () => copyPhraseCode(state.phraseCode)
    const saveShare = $('#saveShareBtn')
    if (saveShare) saveShare.onclick = async () => {
      const opened = state.openedShare
      if (!opened) return
      const fileIds = Array.from(opened.selectedIds || [])
      if (!fileIds.length) {
        toast(__i18nRuntime.t("copy.8ebc9c7f5611"), false)
        return
      }
      try {
        const dest = await pickFolder(__i18nRuntime.t("copy.c7b497c5ecd7"))
        await runMutation(
          () => invoke('client', 'shareSave', opened.id, opened.pass, fileIds, dest),
          async () => {
            await refreshFolderSnapshot(dest)
            renderShares()
            loadSearchIndexStatus()
          },
          __i18nRuntime.t("copy.549ea2490368")
        )
      } catch (err) {
        if (err && err.message !== 'cancelled') toast(err.message || String(err), false)
      }
    }
    const confirmAccept = $('#confirmAccept')
    if (confirmAccept) confirmAccept.onclick = () => confirmController.confirm()
    const confirmCancel = $('#confirmCancel')
    if (confirmCancel) confirmCancel.onclick = () => confirmController.cancel()
    const confirmOverlay = $('#dlg-confirm')
    // Clicking the scrim is a cancel, not a silent dismiss that strands the promise.
    if (confirmOverlay) confirmOverlay.onclick = (event) => {
      if (event.target === confirmOverlay) confirmController.cancel()
    }
    const downloadAccept = $('#downloadConfirmAccept')
    if (downloadAccept) downloadAccept.onclick = () => {
      const skip = !!($('#downloadConfirmSkip') && $('#downloadConfirmSkip').checked)
      settleDownloadConfirmation({ confirmed: true, skip })
    }
    const downloadCancel = $('#downloadConfirmCancel')
    if (downloadCancel) downloadCancel.onclick = () => settleDownloadConfirmation(null)
    const downloadChange = $('#downloadConfirmChange')
    if (downloadChange) downloadChange.onclick = async () => {
      const selected = await invoke('settings', 'chooseDownloadDirectory')
      if (!selected || !selected.ok) {
        toast((selected && selected.reason) || __i18nRuntime.t("copy.0f2b36e4cc34"), false)
        return
      }
      const next = selected.value && selected.value.downloadPath
      if (next) {
        downloadConfirmPath = String(next)
        renderDownloadConfirm()
      }
    }
    const downloadOverlay = $('#dlg-download-confirm')
    if (downloadOverlay) downloadOverlay.onclick = (event) => {
      if (event.target === downloadOverlay) settleDownloadConfirmation(null)
    }
    const emptyTrash = $('#emptyTrashBtn')
    if (emptyTrash) emptyTrash.onclick = () => {
      if (!state.trash.length && !state.trashNextPage) return
      void withConfirm({
        title: __i18nRuntime.t("copy.49af424d1923"),
        body: __i18nRuntime.t("copy.ebb4b6924a82"),
        confirmLabel: __i18nRuntime.t("copy.4833ca01fc06"),
      }, emptyTrashCompletely)
    }
    const clearHistory = $('#clearHistoryBtn')
    if (clearHistory) clearHistory.onclick = async () => {
      const answer = await confirmDestructive({
        title: __i18nRuntime.t("copy.758c9e7871df"),
        body: __i18nRuntime.t("copy.9ff4e513c431"),
        confirmLabel: __i18nRuntime.t("copy.7b15e5e8e7bd"),
      })
      if (!answer || !answer.confirmed) return
      state.historyRequestGeneration += 1
      const res = await invoke('history', 'clear')
      if (!res || !res.ok) {
        toast((res && res.reason) || __i18nRuntime.t("copy.d349820ad641"), false)
        return
      }
      state.history = []
      renderHistory()
      toast(__i18nRuntime.t("copy.b755ece63985"))
    }
    $$('[data-close]').forEach((b) => {
      b.onclick = closeDialogs
    })
    $$('.overlay').forEach((o) => {
      o.onmousedown = (e) => {
        if (e.target === o && !(o.id === 'dlg-cloud-download' && state.cloudDialog.busy)) {
          if (o.id === 'dlg-confirm') confirmController.cancel()
          else if (o.id === 'dlg-download-confirm') settleDownloadConfirmation(null)
          else o.classList.remove('show')
        }
      }
    })
    bindPlayerControls()
  }

  function resetInteractiveNodes() {
    const ids = [
      'upBtn', 'refreshBtn', 'newFolderBtn', 'uploadBtn', 'nfCreate', 'nfName',
      'rnSave', 'rnName', 'shCreate', 'moveConfirm', 'searchInput', 'searchClear',
      'viewSeg', 'sortBtn', 'clearTasksBtn', 'cloudDownloadAction',
      'refreshTasksBtn', 'refreshSharesBtn', 'openShareBtn', 'emptyTrashBtn',
      'cloudClose', 'cloudCancel', 'cloudChangeDestination', 'cloudTorrentCreate',
      'cloudSubmit', 'cloudLinks',
      'folderPickRoot', 'folderPickCurrent', 'folderPickMore', 'saveShareBtn',
      'searchRebuildBtn', 'searchCancelBtn',
      'clearHistoryBtn', 'confirmAccept', 'confirmCancel',
      'downloadConfirmAccept', 'downloadConfirmCancel', 'downloadConfirmChange', 'downloadConfirmSkip',
     'playerBack', 'playerPP', 'bigPlay', 'playerScrim', 'playerFull',
      'playerPrev', 'playerNext', 'playerBack10', 'playerFwd10', 'playerSeek',
      'playerVol', 'playerVolBtn', 'speedBtn', 'qualBtn', 'playerList',
      'plClose', 'playerMore', 'playerCC', 'playerPip', 'seekWrap',
    ]
    for (const id of ids) {
      const el = $('#' + id)
      if (el && el.parentNode) el.parentNode.replaceChild(el.cloneNode(true), el)
    }
    $$('[data-close]').forEach((el) => {
      if (el.parentNode) el.parentNode.replaceChild(el.cloneNode(true), el)
    })
  }

  function start() {
    if (window.PikPakI18n && !window.PikPakI18n.isReady()) {
      window.addEventListener('languagechange', start, { once: true })
      return
    }
    if (!start._languageListener) {
      start._languageListener = true
      window.addEventListener('languagechange', () => {
        state.crumbs = state.mode === 'files'
          ? [{ id: '', name: modeLabel('files') }]
          : [{ id: '', name: modeLabel(state.mode) }]
        if (!state.cloudDialog.destination || !state.cloudDialog.destination.id) {
          state.cloudDialog.destination = defaultCloudDestination()
        }
        setMode(state.mode)
        renderTransfers()
        renderTransferFloat()
      })
    }
    transferControlRunner = createTransferControlRunner({
      execute: (method, id) => checked(() => invoke('transfers', method, id)),
      synchronize: () => transferProjection ? transferProjection.synchronize() : loadTransfers(),
      onPendingChange: () => {
        if (localTransferSurfaceVisible()) renderTransfers()
        if (state.transferFloatOpen) renderTransferFloat()
      },
      onSuccess: (message) => toast(message),
      onError: (error) => toast(error && error.message ? error.message : String(error), false),
      onRefreshError: (error, message) => toast(
        `${message}，${__i18nRuntime.t("copy.796c4b63a490")}：${error && error.message ? error.message : String(error)}`,
        false
      ),
    })
    bindControls()
    window.addEventListener('beforeunload', () => {
      stopTaskPoll()
      for (const surface of fileSurfaces.values()) disconnectFileSurfaceObserver(surface)
    }, { once: true })
    loadSearchIndexStatus()
    if (window.pikpak && typeof window.pikpak.onTransferMessage === 'function') {
      transferProjection = createTransferProjection({
        requestSnapshot: () => checked(() => invoke('transfers', 'list')),
        isVisible: transferSurfaceVisible,
        onChange: (entries) => { state.transfers = entries.map(normalizeTransfer) },
        onRender: () => {
          if (localTransferSurfaceVisible()) renderTransfers()
          else if (state.transferFloatOpen) renderTransferFloat()
        },
        onError: (error) => {
          if (!transferControlRunner || !transferControlRunner.hasPending()) {
            toast(error && error.message ? error.message : __i18nRuntime.t("copy.beafbd8049e3"), false)
          }
        },
      })
      const unsubscribe = window.pikpak.onTransferMessage((message) => transferProjection.receive(message))
      window.addEventListener('beforeunload', unsubscribe, { once: true })
      transferProjection.synchronize().catch(() => {})
    }
    if (window.pikpak && typeof window.pikpak.onPlayerEvent === 'function') {
      window.pikpak.onPlayerEvent(handlePlayerEvent)
    }
    // Probe native player availability once; store for UI gating.
    checked(() => invoke('player', 'available')).then((available) => {
      state.player.available = !!available
    }).catch(() => { state.player.available = false })
    // Pull an initial player snapshot (event-push is the canonical path, but a
    // one-shot pull seeds state before the first event arrives).
    checked(() => invoke('player', 'snapshot')).then((snapshot) => {
      if (snapshot) applyPlayerSnapshot(snapshot)
    }).catch(() => {})
    loadAccountSummary()
    renderTransfers()
    renderTransferFloat()
    initializeStartupMode()
    consumeIncomingIntents().catch(() => {})
  }

  async function initializeStartupMode() {
    const params = new URLSearchParams(window.location.search)
    const queryMode = params.get('mode')
    if (PRIMARY_MODES.has(queryMode)) {
      setMode(queryMode)
    } else {
      const res = await invoke('settings', 'get')
      const preferred = res && res.ok && res.value && res.value.preferences
        ? res.value.preferences.startupPage
        : ''
      setMode(PRIMARY_MODES.has(preferred) ? preferred : 'files')
    }
    if (params.get('action') === 'cloud-download') {
      params.delete('action')
      try {
        const query = params.toString()
        window.history.replaceState(null, '', `${window.location.pathname}${query ? `?${query}` : ''}`)
      } catch {}
      openCloudDownloadDialog()
    }
  }

  async function consumeIncomingIntents() {
    if (!window.pikpak || typeof window.pikpak.consumeIncomingIntents !== 'function') return
    const result = await window.pikpak.consumeIncomingIntents()
    const intents = result && result.ok && result.value
    for (const magnet of Array.isArray(intents) ? intents : []) {
      await invoke('cloud', 'createLinks', magnet, '')
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start)
  } else {
    start()
  }
})()
