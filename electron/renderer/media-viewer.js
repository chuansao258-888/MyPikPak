'use strict';

const __i18nRuntime = typeof window !== 'undefined' && window.PikPakI18n
  ? window.PikPakI18n
  : { t: (key) => {
      try { return require('./locales/zh-CN.json')[key] || '' } catch (_) { return '' }
    } }

const CLOUD_PICKER_MAX_PAGES = 100
const CLOUD_PICKER_MAX_ROWS = 10000
const CLOUD_SUBTITLE_EXTENSIONS = ['.srt', '.ass', '.ssa', '.vtt']
const IMAGE_RESOURCE_CACHE_LIMIT = 6

function nextGalleryIndex(index, length, delta) {
  const size = Math.max(0, Number(length) || 0)
  if (!size) return 0
  return (Math.max(0, Number(index) || 0) + Number(delta || 0) + size) % size
}

function endPlaybackAction(policy, index, length) {
  if (policy === 'pause') return { type: 'pause' }
  if (policy === 'single') return { type: 'restart' }
  return { type: 'switch', index: nextGalleryIndex(index, length, 1) }
}

function shouldHideVideoChrome(value) {
  return !!value && value.mediaType === 'video' &&
    !value.paused && !value.buffering && !value.seeking && !value.settingsOpen &&
    !value.controlsFocused
}

function createIdleVisibilityController(options = {}) {
  const requestedDelay = Number(options.delay)
  const delay = Number.isFinite(requestedDelay)
    ? Math.max(0, Math.min(60000, requestedDelay))
    : 3000
  const setTimer = typeof options.setTimer === 'function' ? options.setTimer : setTimeout
  const clearTimer = typeof options.clearTimer === 'function' ? options.clearTimer : clearTimeout
  const shouldKeepVisible = typeof options.shouldKeepVisible === 'function'
    ? options.shouldKeepVisible
    : () => false
  const onVisibilityChange = typeof options.onVisibilityChange === 'function'
    ? options.onVisibilityChange
    : () => {}
  let timer = null
  let disposed = false

  const clear = () => {
    if (timer === null) return
    clearTimer(timer)
    timer = null
  }
  const hide = () => {
    if (disposed) return
    clear()
    if (!shouldKeepVisible()) onVisibilityChange(false)
  }
  const schedule = () => {
    if (disposed) return
    clear()
    timer = setTimer(() => {
      timer = null
      hide()
    }, delay)
  }
  const show = () => {
    if (disposed) return
    onVisibilityChange(true)
    schedule()
  }
  const dispose = () => {
    if (disposed) return
    disposed = true
    clear()
  }

  return { show, schedule, hide, dispose, hasTimer: () => timer !== null }
}

function nextFullscreenFilmstripState(value, fullscreen) {
  const open = !!(value && value.open)
  const restoreOpen = value && typeof value.restoreOpen === 'boolean' ? value.restoreOpen : null
  if (fullscreen) return { open: false, restoreOpen: restoreOpen == null ? open : restoreOpen }
  if (restoreOpen == null) return { open, restoreOpen: null }
  return { open: restoreOpen, restoreOpen: null }
}

function createImageResourceCache(options = {}) {
  if (typeof options.load !== 'function') throw new TypeError('image resource loader is required')
  const limit = Math.max(1, Math.min(32, Math.floor(Number(options.limit) || IMAGE_RESOURCE_CACHE_LIMIT)))
  const dispose = typeof options.dispose === 'function' ? options.dispose : () => {}
  const entries = new Map()

  const disposeEntry = (entry) => {
    Promise.resolve(entry.promise).then(dispose).catch(() => {})
  }
  const removeEntry = (key, entry) => {
    if (entries.get(key) !== entry) return false
    entries.delete(key)
    disposeEntry(entry)
    return true
  }
  const prune = (protectedIds = []) => {
    const protectedKeys = new Set(Array.from(protectedIds, (value) => String(value || '')))
    while (entries.size > limit) {
      let removed = false
      for (const [key, entry] of entries) {
        if (protectedKeys.has(key)) continue
        removeEntry(key, entry)
        removed = true
        break
      }
      if (!removed) break
    }
  }

  return {
    load(fileId, protectedIds = []) {
      const key = String(fileId || '').trim()
      if (!key) return Promise.reject(new Error('image file id is empty'))
      const existing = entries.get(key)
      if (existing) {
        entries.delete(key)
        entries.set(key, existing)
        return existing.promise
      }
      const entry = { promise: null }
      entry.promise = Promise.resolve()
        .then(() => options.load(key))
        .catch((error) => {
          if (entries.get(key) === entry) entries.delete(key)
          throw error
        })
      entries.set(key, entry)
      prune([key, ...protectedIds])
      return entry.promise
    },
    delete(fileId) {
      const key = String(fileId || '').trim()
      const entry = entries.get(key)
      return entry ? removeEntry(key, entry) : false
    },
    prune,
    clear() {
      for (const [key, entry] of [...entries]) removeEntry(key, entry)
    },
    has(fileId) {
      return entries.has(String(fileId || '').trim())
    },
    size() {
      return entries.size
    },
  }
}

function createWheelZoomScheduler(options = {}) {
  const requestFrame = typeof options.requestFrame === 'function'
    ? options.requestFrame
    : (callback) => requestAnimationFrame(callback)
  const cancelFrame = typeof options.cancelFrame === 'function'
    ? options.cancelFrame
    : (frameId) => cancelAnimationFrame(frameId)
  const apply = typeof options.apply === 'function' ? options.apply : () => {}
  let frameId = null
  let factor = 1
  let clientX = 0
  let clientY = 0

  const flush = () => {
    const intent = { factor, clientX, clientY }
    frameId = null
    factor = 1
    apply(intent)
  }

  return {
    queue(nextFactor, nextClientX, nextClientY) {
      const value = Number(nextFactor)
      if (!Number.isFinite(value) || value <= 0) return
      factor *= value
      clientX = Number(nextClientX) || 0
      clientY = Number(nextClientY) || 0
      if (frameId === null) frameId = requestFrame(flush)
    },
    cancel() {
      if (frameId !== null) cancelFrame(frameId)
      frameId = null
      factor = 1
    },
    pending() {
      return frameId !== null
    },
  }
}

function calculateAnchoredImageZoom(options = {}) {
  const imageRect = options.imageRect || {}
  const viewportRect = options.viewportRect || {}
  const naturalWidth = Math.max(1, Number(options.naturalWidth) || 1)
  const renderedWidth = Math.max(1, Number(imageRect.width) || 1)
  const renderedHeight = Math.max(1, Number(imageRect.height) || 1)
  const viewportWidth = Math.max(1, Number(viewportRect.width) || 1)
  const viewportHeight = Math.max(1, Number(viewportRect.height) || 1)
  const currentZoom = options.fit
    ? Math.max(0.1, renderedWidth / naturalWidth)
    : Math.max(0.1, Number(options.zoom) || 1)
  const factor = Number.isFinite(Number(options.factor)) && Number(options.factor) > 0
    ? Number(options.factor)
    : 1
  const zoom = Math.max(0.1, Math.min(8, currentZoom * factor))
  const scale = zoom / currentZoom
  const width = renderedWidth * scale
  const height = renderedHeight * scale
  const clientX = Number(options.clientX) || 0
  const clientY = Number(options.clientY) || 0
  const imageLeft = Number(imageRect.left) || 0
  const imageTop = Number(imageRect.top) || 0
  const viewportLeft = Number(viewportRect.left) || 0
  const viewportTop = Number(viewportRect.top) || 0
  const focusX = (clientX - imageLeft) / renderedWidth
  const focusY = (clientY - imageTop) / renderedHeight
  const baseX = Math.max(0, (viewportWidth - width) / 2)
  const baseY = Math.max(0, (viewportHeight - height) / 2)
  const maxScrollLeft = Math.max(0, width - viewportWidth)
  const maxScrollTop = Math.max(0, height - viewportHeight)
  const desiredLeft = baseX + focusX * width - (clientX - viewportLeft)
  const desiredTop = baseY + focusY * height - (clientY - viewportTop)

  return {
    zoom,
    width,
    height,
    scrollLeft: Math.max(0, Math.min(maxScrollLeft, desiredLeft)),
    scrollTop: Math.max(0, Math.min(maxScrollTop, desiredTop)),
  }
}

async function decodeLoadedImage(image) {
  if (!image || typeof image.decode !== 'function') return image
  try {
    await image.decode()
  } catch {
    /* onload already established a usable compatibility fallback. */
  }
  return image
}

function cloudSubtitleEntryType(entry) {
  if (!entry || typeof entry !== 'object') return ''
  const id = typeof entry.id === 'string' ? entry.id.trim() : ''
  const name = typeof entry.name === 'string' ? entry.name.trim() : ''
  if (!id || id.length > 1024 || !name || name.length > 255 || /[\u0000-\u001f\u007f/\\]/.test(name)) return ''
  if (String(entry.kind || '').toLowerCase() === 'drive#folder') return 'folder'
  const lower = name.toLowerCase()
  return CLOUD_SUBTITLE_EXTENSIONS.some((extension) => lower.endsWith(extension)) ? 'subtitle' : ''
}

function mergeCloudPickerPage(current, page, limits = {}) {
  if (!page || page.ok === false || !Array.isArray(page.files) || typeof page.nextPageToken !== 'string') {
    throw new Error(__i18nRuntime.t("copy.d839d91ea186"))
  }
  const maxPages = Number(limits.maxPages) || CLOUD_PICKER_MAX_PAGES
  const maxRows = Number(limits.maxRows) || CLOUD_PICKER_MAX_ROWS
  const entries = Array.isArray(current && current.entries) ? [...current.entries] : []
  const seenIds = new Set(current && current.seenIds ? current.seenIds : [])
  const pageTokens = new Set(current && current.pageTokens ? current.pageTokens : [])
  const nextPageToken = page.nextPageToken.trim()
  if (nextPageToken && pageTokens.has(nextPageToken)) throw new Error(__i18nRuntime.t("copy.56d7d446ea8a"))
  if (nextPageToken) pageTokens.add(nextPageToken)
  const remaining = Math.max(0, maxRows - entries.length)
  for (const entry of page.files) {
    if (!remaining || entries.length >= maxRows) break
    if (!cloudSubtitleEntryType(entry)) continue
    const id = String(entry.id || '').trim()
    if (seenIds.has(id)) continue
    seenIds.add(id)
    entries.push({ id, name: String(entry.name || '').trim(), kind: String(entry.kind || '') })
  }
  const pages = Math.max(0, Number(current && current.pages) || 0) + 1
  const bounded = pages >= maxPages || entries.length >= maxRows
  return {
    entries,
    seenIds,
    pageTokens,
    pages,
    nextPageToken: bounded ? '' : nextPageToken,
    bounded,
  }
}

if (typeof module !== 'undefined' && module.exports) {
  module.exports = {
    nextGalleryIndex,
    endPlaybackAction,
    shouldHideVideoChrome,
    createIdleVisibilityController,
    nextFullscreenFilmstripState,
    createImageResourceCache,
    createWheelZoomScheduler,
    calculateAnchoredImageZoom,
    decodeLoadedImage,
    cloudSubtitleEntryType,
    mergeCloudPickerPage,
    CLOUD_PICKER_MAX_PAGES,
    CLOUD_PICKER_MAX_ROWS,
    IMAGE_RESOURCE_CACHE_LIMIT,
  }
}

if (typeof window !== 'undefined') (function () {
  const $ = (selector) => document.querySelector(selector)
  const VIDEO_SPEEDS = [0.5, 1, 1.25, 1.5, 2, 3]
  const initialPayload = readPayload()
  const viewer = $('.viewer')
  const stage = $('#stage')
  const imageScroll = $('#imageScroll')
  let image = $('#imageView')
  const videoPlayer = $('#videoPlayer')
  const videoControls = $('#videoControls')
  const qualitySelect = $('#qualitySelect')
  const speedSelect = $('#speedSelect')
  const filmstrip = $('#filmstrip')
  const thumbTrack = $('#thumbTrack')
  const mediaCounter = $('#mediaCounter')
  const status = $('#status')
  const runMediaSwitch = window.PikPakRequestState.createLatestTaskRunner()
  let media = null

  const state = {
    gallery: [],
    index: 0,
    mediaTicket: 0,
    zoom: 1,
    fit: true,
    rotate: 0,
    imageDrag: null,
    filmstripOpen: true,
    filmstripRestoreOpen: null,
    alwaysOnTop: false,
    video: {
      qualityOptions: [],
      quality: 'auto',
      duration: 0,
      position: 0,
      paused: false,
      volume: 80,
      speed: 1,
      seeking: false,
      seekDrag: null,
      framePending: false,
      canvasPump: null,
      sharedFrameSupport: null,
      refreshedOnError: false,
      controlsEnabled: false,
      stopPromise: null,
      eventBound: false,
      buffering: true,
      chromeTimer: null,
      settingsOpen: false,
      endPolicy: 'list',
      hardwareAcceleration: true,
      subtitle: { name: '', visible: true, position: 100, scale: 1 },
      audioTracks: [],
      audioSelectedId: null,
      audioDelay: 0,
    },
    cloudPicker: {
      open: false,
      generation: 0,
      parentId: '',
      folderName: __i18nRuntime.t("copy.0733b7111597"),
      stack: [],
      entries: [],
      seenIds: new Set(),
      pageTokens: new Set(),
      nextPageToken: '',
      retryPageToken: null,
      pages: 0,
      loading: false,
      submitting: false,
    },
  }
  const imageWheelZoom = createWheelZoomScheduler({
    requestFrame: window.requestAnimationFrame.bind(window),
    cancelFrame: window.cancelAnimationFrame.bind(window),
    apply: ({ factor, clientX, clientY }) => zoomImageAt(factor, clientX, clientY),
  })
  const previewCounterVisibility = createIdleVisibilityController({
    delay: 3000,
    shouldKeepVisible: () => document.activeElement === mediaCounter,
    onVisibilityChange: (visible) => viewer.classList.toggle('preview-counter-hidden', !visible),
  })

  function showPreviewCounter() {
    previewCounterVisibility.show()
  }

  function schedulePreviewCounterHide() {
    previewCounterVisibility.schedule()
  }

  function readPayload() {
    try {
      const raw = new URLSearchParams(window.location.search).get('media')
      const value = raw ? JSON.parse(raw) : null
      return value && typeof value === 'object' ? value : null
    } catch {
      return null
    }
  }

  function normalizedItem(value) {
    if (!value || typeof value !== 'object' || !value.id || !value.mediaType) return null
    return {
      id: String(value.id),
      name: String(value.name || 'PikPak media'),
      mimeType: String(value.mimeType || ''),
      mediaType: value.mediaType === 'video' ? 'video' : 'image',
      size: Number(value.size || 0) || 0,
      duration: Number(value.duration || 0) || 0,
      thumbnailUrl: String(value.thumbnailUrl || ''),
    }
  }

  function initializeGallery(payload) {
    const current = normalizedItem(payload)
    if (!current) return false
    const seen = new Set()
    state.gallery = (Array.isArray(payload.playlist) ? payload.playlist : [current])
      .map(normalizedItem)
      .filter(Boolean)
      .filter((item) => {
        if (seen.has(item.id)) return false
        seen.add(item.id)
        return true
      })
    if (!state.gallery.some((item) => item.id === current.id)) state.gallery.unshift(current)
    const requestedIndex = Number(payload.index)
    const currentIndex = state.gallery.findIndex((item) => item.id === current.id)
    state.index = requestedIndex >= 0 && requestedIndex < state.gallery.length
      ? requestedIndex
      : Math.max(0, currentIndex)
    media = state.gallery[state.index]
    return true
  }

  function invoke(moduleName, methodName, ...args) {
    if (!window.pikpak || typeof window.pikpak.invoke !== 'function') {
      return Promise.resolve({ ok: false, reason: 'IPC bridge unavailable' })
    }
    return Promise.resolve(window.pikpak.invoke(moduleName, methodName, ...args)).catch((error) => ({
      ok: false,
      reason: error && error.message ? error.message : String(error),
    }))
  }

  async function checked(call) {
    const result = await call()
    if (!result || !result.ok) throw new Error((result && result.reason) || __i18nRuntime.t("copy.8fdc4112a445"))
    return result.value
  }

  function currentVideoContext(fileId) {
    return {
      ticket: state.mediaTicket,
      fileId: String(fileId == null ? (media && media.id) || '' : fileId),
    }
  }

  function isCurrentVideoContext(context) {
    return !!context && runMediaSwitch.isCurrent(context.ticket) &&
      context.ticket === state.mediaTicket && !!media && media.mediaType === 'video' &&
      context.fileId === media.id
  }

  function setText(selector, value) {
    const element = $(selector)
    if (element) element.textContent = value
  }

  function setStatus(text, isError) {
    if (!status) return
    status.textContent = text
    status.classList.toggle('error', !!isError)
  }

  function setViewerMode(mediaType) {
    viewer.classList.toggle('image-active', mediaType === 'image')
    viewer.classList.toggle('video-active', mediaType === 'video')
  }

  function esc(value) {
    return String(value == null ? '' : value).replace(/[&<>"]/g, (character) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;',
    })[character])
  }

  function fmtDur(value) {
    const total = Math.max(0, Math.round(Number(value || 0)))
    const hours = Math.floor(total / 3600)
    const minutes = Math.floor((total % 3600) / 60)
    const seconds = total % 60
    const two = (number) => String(number).padStart(2, '0')
    return hours ? `${hours}:${two(minutes)}:${two(seconds)}` : `${two(minutes)}:${two(seconds)}`
  }

  function showError(message) {
    $('#empty').hidden = false
    setText('#emptyText', message)
    if (imageScroll) imageScroll.hidden = true
    if (videoPlayer) videoPlayer.hidden = true
    if (videoControls) videoControls.hidden = true
    setStatus(message, true)
    showVideoChrome()
  }

  function reportControlError(message) {
    setStatus(message, true)
    showVideoChrome()
  }

  function mediaUrl(value) {
    if (!value) return ''
    if (typeof value === 'string') return value
    if (typeof value.url === 'string') return value.url
    if (typeof value.preferredUrl === 'string') return value.preferredUrl
    if (typeof value.originalUrl === 'string') return value.originalUrl
    return ''
  }

  async function loadImageResource(fileId) {
    const url = mediaUrl(await checked(() => invoke('client', 'resolveFileUrl', fileId)))
    if (!url) throw new Error(__i18nRuntime.t("copy.b17951f190e8"))
    return new Promise((resolve, reject) => {
      const preloader = new Image()
      let settled = false
      const finish = () => {
        preloader.onload = null
        preloader.onerror = null
      }
      preloader.decoding = 'async'
      preloader.onload = async () => {
        await decodeLoadedImage(preloader)
        if (settled) return
        settled = true
        finish()
        resolve({ fileId, url, preloader })
      }
      preloader.onerror = () => {
        if (settled) return
        settled = true
        finish()
        preloader.removeAttribute('src')
        reject(new Error(__i18nRuntime.t("copy.d28be491ee6c")))
      }
      preloader.src = url
    })
  }

  function disposeImageResource(resource) {
    if (!resource || !resource.preloader) return
    resource.preloader.onload = null
    resource.preloader.onerror = null
    resource.preloader.remove()
    resource.preloader.removeAttribute('src')
  }

  const imageResources = createImageResourceCache({
    limit: IMAGE_RESOURCE_CACHE_LIMIT,
    load: loadImageResource,
    dispose: disposeImageResource,
  })

  function adjacentImageIds(index = state.index) {
    if (state.gallery.length <= 1) return []
    const ids = new Set()
    for (const delta of [-1, 1]) {
      const item = state.gallery[nextGalleryIndex(index, state.gallery.length, delta)]
      if (item && item.mediaType === 'image') ids.add(item.id)
    }
    return [...ids]
  }

  function preloadAdjacentImages() {
    const adjacentIds = adjacentImageIds()
    const protectedIds = new Set([
      ...(media && media.mediaType === 'image' ? [media.id] : []),
      ...adjacentIds,
    ])
    for (const fileId of adjacentIds) {
      imageResources.load(fileId, protectedIds).catch(() => {})
    }
    imageResources.prune(protectedIds)
  }

  function activateImageResource(resource) {
    if (!resource || !resource.preloader || !imageScroll) throw new Error(__i18nRuntime.t("copy.3ffcbace7f9f"))
    if (image !== resource.preloader) {
      if (image) {
        image.removeAttribute('id')
        image.remove()
      }
      image = resource.preloader
      image.id = 'imageView'
      image.alt = ''
      image.draggable = false
      imageScroll.prepend(image)
    }
    image.className = 'image fit'
    image.style.width = ''
    image.style.height = ''
    image.style.transform = ''
  }

  function updateMediaHeader() {
    document.title = (media && media.name) || 'PikPak Viewer'
    setText('#mediaName', (media && media.name) || 'PikPak Viewer')
    if (mediaCounter) mediaCounter.textContent = `${state.index + 1} / ${state.gallery.length}`
  }

  function renderFilmstrip() {
    if (!filmstrip || !thumbTrack) return
    const hasGallery = state.gallery.length > 1
    filmstrip.hidden = !hasGallery
    if (!hasGallery) {
      thumbTrack.innerHTML = ''
      return
    }
    thumbTrack.innerHTML = state.gallery.map((item, index) => {
      const isActive = index === state.index
      const active = isActive ? ' active' : ''
      const current = isActive ? ' aria-current="true"' : ''
      const type = item.mediaType === 'video' ? __i18nRuntime.t("copy.fa4e33b69853") : __i18nRuntime.t("copy.be8da62ea113")
      const thumbnail = item.thumbnailUrl
        ? `<img src="${esc(item.thumbnailUrl)}" alt="">`
        : `<div class="thumb-fallback">${esc(type)}</div>`
      return `<button class="thumb-item${active}" data-gallery-index="${index}" title="${esc(item.name)}"${current}>${thumbnail}<span class="thumb-kind">${type}</span></button>`
    }).join('')
    thumbTrack.querySelectorAll('[data-gallery-index]').forEach((button) => {
      button.onclick = () => openGalleryIndex(Number(button.dataset.galleryIndex))
    })
    const active = thumbTrack.querySelector('.thumb-item.active')
    if (active && typeof active.scrollIntoView === 'function') {
      active.scrollIntoView({ inline: 'center', block: 'nearest', behavior: 'auto' })
    }
  }

  function updateGalleryButtons() {
    const disabled = state.gallery.length <= 1
    for (const selector of ['#prevMediaBtn', '#nextMediaBtn', '#thumbPrevBtn', '#thumbNextBtn']) {
      const button = $(selector)
      if (button) {
        button.disabled = disabled
        button.hidden = disabled
      }
    }
  }

  function resetVideoState() {
    clearVideoChromeTimer()
    state.video.qualityOptions = []
    state.video.quality = 'auto'
    state.video.duration = media && media.mediaType === 'video' ? Number(media.duration || 0) : 0
    state.video.position = 0
    state.video.paused = false
    state.video.seeking = false
    state.video.seekDrag = null
    state.video.framePending = false
    state.video.refreshedOnError = false
    state.video.controlsEnabled = false
    state.video.buffering = true
    state.video.settingsOpen = false
    state.video.subtitle = { name: '', visible: true, position: 100, scale: 1 }
    state.video.audioTracks = []
    state.video.audioSelectedId = null
    state.video.audioDelay = 0
  }

  function resetCurrentMediaView() {
    closeCloudSubtitlePicker(true)
    imageWheelZoom.cancel()
    state.zoom = 1
    state.fit = true
    state.rotate = 0
    state.imageDrag = null
    resetVideoState()
    setViewerMode(media && media.mediaType)
    viewer.classList.remove('chrome-hidden')
    showPreviewCounter()
    if (image) {
      image.onload = null
      image.onerror = null
      image.style.width = ''
      image.style.height = ''
      image.style.transform = ''
      image.classList.add('fit')
      image.classList.remove('zoomed')
    }
    if (imageScroll) imageScroll.hidden = true
    if (videoPlayer) videoPlayer.hidden = true
    if (videoControls) videoControls.hidden = true
    $('#empty').hidden = false
    $('#imageMoreBtn').hidden = media.mediaType !== 'image'
    $('#videoSettingsBtn').hidden = media.mediaType !== 'video'
    $('#imageMenu').hidden = true
    closeSettingsPanel()
    setVideoControlsEnabled(false)
    if (imageScroll) imageScroll.classList.remove('can-pan', 'dragging')
    resetVideoCanvas()
    updateSubtitleUi()
    updateAudioUi()
  }

  async function goMedia(delta) {
    if (state.gallery.length <= 1) return
    const next = nextGalleryIndex(state.index, state.gallery.length, delta)
    await openGalleryIndex(next)
  }

  function openGalleryIndex(index) {
    return runMediaSwitch(async ({ ticket, isCurrent }) => {
      if (!state.gallery.length) return
      const nextIndex = Math.max(0, Math.min(state.gallery.length - 1, Number(index) || 0))
      const previous = media
      if (previous && previous.mediaType === 'video') await stopVideo()
      if (!isCurrent()) return
      state.mediaTicket = ticket
      state.index = nextIndex
      media = state.gallery[state.index]
      resetCurrentMediaView()
      updateMediaHeader()
      renderFilmstrip()
      updateGalleryButtons()
      setStatus(__i18nRuntime.t("copy.0b3ad04abbad"))
      try {
        if (media.mediaType === 'image') await showImage(isCurrent)
        else await showVideo(isCurrent)
      } catch (error) {
        if (isCurrent()) showError(error && error.message ? error.message : String(error))
      }
    })
  }

  function videoOptionsFromMedia(result) {
    const options = []
    const renditions = Array.isArray(result && result.renditions) ? result.renditions : []
    if (result && result.preferredUrl) options.push({ key: 'auto', label: __i18nRuntime.t("copy.4afad877551a"), url: result.preferredUrl })
    for (const [index, item] of renditions.entries()) {
      if (!item || !item.url) continue
      options.push({ key: `r${index}`, label: item.quality || item.category || `${__i18nRuntime.t("copy.5922d95f29e4")} ${index + 1}`, url: item.url })
    }
    if (!options.length && result && result.originalUrl) options.push({ key: 'original', label: __i18nRuntime.t("copy.742481fe5b42"), url: result.originalUrl })
    return options
  }

  function qualityResolution(value) {
    const text = String(value || '').toLowerCase().replace(/\s+/g, '')
    if (text === '4k' || text.includes('2160')) return 2160
    const match = text.match(/(\d{3,4})p?/)
    return match ? Number(match[1]) : null
  }

  function selectQualityOption(options, desired) {
    if (!options.length) return null
    const wanted = String(desired || '').toLowerCase()
    const exact = options.find((item) => {
      const key = String(item.key || '').toLowerCase()
      const label = String(item.label || '').toLowerCase()
      return wanted && (key === wanted || label === wanted || label.includes(wanted))
    })
    if (exact) return exact
    const target = qualityResolution(desired)
    if (!target) return options[0]
    const ranked = options.map((item, index) => ({ item, index, score: qualityResolution(item.label) }))
      .filter((entry) => entry.score !== null)
      .sort((left, right) => Math.abs(left.score - target) - Math.abs(right.score - target) || left.index - right.index)
    return ranked.length ? ranked[0].item : options[0]
  }

  async function resolveVideoOptions() {
    try {
      const result = await checked(() => invoke('client', 'getMedias', media.id))
      const options = videoOptionsFromMedia(result)
      if (options.length) return options
    } catch {
      /* The direct URL below is the compatibility fallback. */
    }
    const resolved = mediaUrl(await checked(() => invoke('client', 'resolveFileUrl', media.id)))
    return resolved ? [{ key: 'original', label: __i18nRuntime.t("copy.742481fe5b42"), url: resolved }] : []
  }

  function applyImageTransform() {
    if (!image) return
    image.classList.toggle('fit', state.fit)
    image.classList.toggle('zoomed', !state.fit)
    if (imageScroll) imageScroll.classList.toggle('can-pan', !state.fit)
    image.style.transform = `rotate(${state.rotate}deg)`
    if (state.fit) {
      image.style.width = ''
      image.style.height = ''
      if (imageScroll) {
        imageScroll.scrollLeft = 0
        imageScroll.scrollTop = 0
      }
    } else {
      image.style.width = `${Math.max(1, image.naturalWidth || 1) * state.zoom}px`
      image.style.height = 'auto'
    }
  }

  function currentImageZoom() {
    if (!image || !image.naturalWidth) return state.zoom
    return Math.max(0.1, image.getBoundingClientRect().width / image.naturalWidth)
  }

  function zoomImageAt(factor, clientX, clientY) {
    if (!image || !imageScroll || imageScroll.hidden) return
    const frame = calculateAnchoredImageZoom({
      zoom: state.zoom,
      fit: state.fit,
      naturalWidth: image.naturalWidth,
      imageRect: image.getBoundingClientRect(),
      viewportRect: imageScroll.getBoundingClientRect(),
      factor,
      clientX,
      clientY,
    })
    state.fit = false
    state.zoom = frame.zoom
    applyImageTransform()
    imageScroll.scrollLeft = frame.scrollLeft
    imageScroll.scrollTop = frame.scrollTop
  }

  function handleImageWheel(event) {
    if (!media || media.mediaType !== 'image' || imageScroll.hidden) return
    event.preventDefault()
    imageWheelZoom.queue(event.deltaY < 0 ? 1.15 : 1 / 1.15, event.clientX, event.clientY)
  }

  function beginImagePan(event) {
    if (!media || media.mediaType !== 'image' || state.fit || event.button !== 0) return
    if (event.target && event.target.closest && event.target.closest('button,input,select,[role="button"],[data-interactive]')) return
    state.imageDrag = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      scrollLeft: imageScroll.scrollLeft,
      scrollTop: imageScroll.scrollTop,
    }
    imageScroll.classList.add('dragging')
    if (typeof imageScroll.setPointerCapture === 'function') {
      try { imageScroll.setPointerCapture(event.pointerId) } catch {}
    }
    event.preventDefault()
  }

  function moveImagePan(event) {
    const drag = state.imageDrag
    if (!drag || drag.pointerId !== event.pointerId) return
    imageScroll.scrollLeft = drag.scrollLeft - (event.clientX - drag.startX)
    imageScroll.scrollTop = drag.scrollTop - (event.clientY - drag.startY)
    event.preventDefault()
  }

  function endImagePan(event) {
    const drag = state.imageDrag
    if (!drag || drag.pointerId !== event.pointerId) return
    state.imageDrag = null
    imageScroll.classList.remove('dragging')
    if (typeof imageScroll.releasePointerCapture === 'function') {
      try { imageScroll.releasePointerCapture(event.pointerId) } catch {}
    }
  }

  function bindImageMouse() {
    if (!imageScroll) return
    imageScroll.onwheel = handleImageWheel
    imageScroll.onpointerdown = beginImagePan
    imageScroll.onpointermove = moveImagePan
    imageScroll.onpointerup = endImagePan
    imageScroll.onpointercancel = endImagePan
    imageScroll.ondblclick = (event) => {
      if (!media || media.mediaType !== 'image' || event.target !== image) return
      state.fit = !state.fit
      if (!state.fit) state.zoom = 1
      applyImageTransform()
      event.preventDefault()
    }
  }

  function imageZoom(factor) {
    const wasFit = state.fit
    state.fit = false
    state.zoom = Math.max(0.1, Math.min(8, (wasFit ? currentImageZoom() : state.zoom) * factor))
    applyImageTransform()
  }

  function bindImageTools() {
    $('#fitBtn').onclick = () => { state.fit = true; applyImageTransform(); closeImageMenu() }
    $('#actualBtn').onclick = () => { state.fit = false; state.zoom = 1; applyImageTransform(); closeImageMenu() }
    $('#zoomOutBtn').onclick = () => imageZoom(1 / 1.25)
    $('#zoomInBtn').onclick = () => imageZoom(1.25)
    $('#rotateLeftBtn').onclick = () => { state.rotate = (state.rotate - 90) % 360; applyImageTransform() }
    $('#rotateRightBtn').onclick = () => { state.rotate = (state.rotate + 90) % 360; applyImageTransform() }
    $('#imageRotateBtn').onclick = () => { state.rotate = (state.rotate + 90) % 360; applyImageTransform() }
    $('#imageFullBtn').onclick = toggleFullscreen
    $('#imageMoreBtn').onclick = (event) => {
      event.stopPropagation()
      $('#imageMenu').hidden = !$('#imageMenu').hidden
    }
  }

  function closeImageMenu() {
    $('#imageMenu').hidden = true
  }

  function updateQualitySelect() {
    if (!qualitySelect) return
    qualitySelect.innerHTML = state.video.qualityOptions.map((item) => `<option value="${esc(item.key)}">${esc(item.label)}</option>`).join('')
    qualitySelect.value = state.video.quality
    qualitySelect.disabled = !state.video.controlsEnabled || state.video.qualityOptions.length <= 1
  }

  function setVideoControlsEnabled(enabled) {
    state.video.controlsEnabled = !!enabled
    for (const selector of ['#playBtn', '#volumeRange', '#speedSelect', '#settingsBtn', '#fullBtn']) {
      const control = $(selector)
      if (control) control.disabled = !state.video.controlsEnabled
    }
    const seek = $('#videoSeek')
    if (seek) {
      seek.classList.toggle('disabled', !state.video.controlsEnabled)
      seek.setAttribute('aria-disabled', state.video.controlsEnabled ? 'false' : 'true')
    }
    updateQualitySelect()
    setSubtitleOpenBusy(state.cloudPicker.submitting)
  }

  function selectedVideoUrl() {
    const selected = state.video.qualityOptions.find((item) => item.key === state.video.quality)
    return selected ? selected.url : ''
  }

  function showVideoBusy(on) {
    state.video.buffering = !!on
    const busy = $('#videoBusy')
    if (busy) busy.style.opacity = on ? '1' : ''
    if (on) showVideoChrome()
    else scheduleVideoChromeHide()
  }

  function getVideoCanvasPump() {
    if (state.video.canvasPump) return state.video.canvasPump
    const factory = window.PikPakPlayerCanvas && window.PikPakPlayerCanvas.create
    if (typeof factory !== 'function') return null
    state.video.canvasPump = factory({ canvas: $('#videoCanvas'), player: videoPlayer, onBusy: showVideoBusy })
    return state.video.canvasPump
  }

  function configureVideoCanvas(renderer) {
    const pump = getVideoCanvasPump()
    return !!pump && pump.configure(renderer)
  }

  function drawVideoFrame(frame) {
    const pump = getVideoCanvasPump()
    return !!pump && pump.draw(frame)
  }

  function resetVideoCanvas() {
    const pump = getVideoCanvasPump()
    if (pump) pump.reset()
    if (videoPlayer) videoPlayer.classList.remove('has-frame')
  }

  function withTimeout(promise, milliseconds, reason) {
    let timer = null
    const guarded = Promise.resolve(promise).catch((error) => ({ ok: false, reason: error.message || String(error) }))
    const timeout = new Promise((resolve) => {
      timer = setTimeout(() => resolve({ ok: false, reason }), milliseconds)
    })
    return Promise.race([guarded, timeout]).finally(() => clearTimeout(timer))
  }

  async function canUseSharedFrameBuffer() {
    if (state.video.sharedFrameSupport != null) return state.video.sharedFrameSupport
    if (typeof SharedArrayBuffer !== 'function') return false
    const probeBuffer = new SharedArrayBuffer(4)
    const result = await withTimeout(invoke('player', 'probeSharedFrameBuffer', probeBuffer), 1000, 'shared frame probe timed out')
    state.video.sharedFrameSupport = !!(result && result.ok && result.value && result.value.supported)
    return state.video.sharedFrameSupport
  }

  function clampVideoPosition(position) {
    const value = Number(position) || 0
    const duration = Math.max(0, state.video.duration || 0)
    return Math.max(0, Math.min(duration || value, value))
  }

  function setVideoSeek(position) {
    const value = clampVideoPosition(position)
    const duration = Math.max(0, state.video.duration || 0)
    const percent = duration ? Math.min(100, (value / duration) * 100) : 0
    $('#videoSeekFill').style.width = `${percent}%`
    $('#videoSeekKnob').style.left = `${percent}%`
    setText('#posText', fmtDur(value))
    setText('#durText', fmtDur(duration))
  }

  function updatePlayButton() {
    const button = $('#playBtn')
    const glyph = $('#playStateIcon')
    const action = state.video.paused ? __i18nRuntime.t("copy.21925350deba") : __i18nRuntime.t("copy.130448bce675")
    if (button) {
      button.title = action
      button.setAttribute('aria-label', action)
    }
    if (glyph) glyph.setAttribute('d', state.video.paused ? 'M8 5v14l11-7z' : 'M8 5v14M16 5v14')
  }

  function applyVideoSnapshot(snapshot) {
    if (!snapshot) return
    if (snapshot.current && snapshot.current.fileId && media && snapshot.current.fileId !== media.id) return
    state.video.duration = Number(snapshot.duration || state.video.duration || media.duration || 0)
    if (!state.video.seeking) state.video.position = Number(snapshot.position || 0)
    state.video.paused = !!snapshot.paused
    if (snapshot.volume != null) state.video.volume = Number(snapshot.volume)
    if (snapshot.speed != null) state.video.speed = Number(snapshot.speed)
    if (snapshot.hardwareAcceleration != null) state.video.hardwareAcceleration = !!snapshot.hardwareAcceleration
    if (snapshot.subtitle) state.video.subtitle = { ...state.video.subtitle, ...snapshot.subtitle }
    if (snapshot.audio) {
      state.video.audioTracks = Array.isArray(snapshot.audio.tracks) ? snapshot.audio.tracks : state.video.audioTracks
      state.video.audioSelectedId = snapshot.audio.selectedId
      state.video.audioDelay = Number(snapshot.audio.delay || 0)
    }
    updatePlayButton()
    $('#centerPlayBtn').hidden = !state.video.paused
    $('#volumeRange').value = state.video.volume
    if (VIDEO_SPEEDS.includes(state.video.speed)) speedSelect.value = String(state.video.speed)
    $('#hardwareAcceleration').checked = state.video.hardwareAcceleration
    setVideoSeek(state.video.position)
    updateSubtitleUi()
    updateAudioUi()
    setStatus(state.video.paused ? __i18nRuntime.t("copy.fcbae46bf890") : __i18nRuntime.t("copy.5f7e5d5768ec"))
    if (state.video.paused) showVideoChrome()
    else scheduleVideoChromeHide()
  }

  function scheduleVideoFrame(context = currentVideoContext()) {
    if (!isCurrentVideoContext(context) || state.video.framePending || !videoPlayer || videoPlayer.hidden) return
    state.video.framePending = true
    requestAnimationFrame(async () => {
      state.video.framePending = false
      if (!isCurrentVideoContext(context) || !videoPlayer || videoPlayer.hidden) return
      const result = await invoke('player', 'renderFrame')
      if (isCurrentVideoContext(context) && result && result.ok) {
        drawVideoFrame(result.value)
        showVideoBusy(false)
      }
    })
  }

  function videoStartMeta(extra = {}) {
    return {
      fileId: media.id,
      title: media.name,
      mimeType: media.mimeType || 'video/*',
      duration: media.duration || 0,
      width: 960,
      height: 540,
      volume: state.video.volume,
      speed: state.video.speed,
      hardwareAcceleration: state.video.hardwareAcceleration,
      ...extra,
    }
  }

  async function startCurrentVideoUrl(isCurrent) {
    const url = selectedVideoUrl()
    if (!url) throw new Error(__i18nRuntime.t("copy.7214349ef0ab"))
    state.video.currentUrl = url
    if (state.video.stopPromise) await state.video.stopPromise.catch(() => {})
    if (!isCurrent()) return null
    showVideoBusy(true)
    let snapshot = null
    const meta = videoStartMeta()
    if (await canUseSharedFrameBuffer()) {
      if (!isCurrent()) return null
      const frameBuffer = new SharedArrayBuffer(meta.width * meta.height * 4)
      const shared = await withTimeout(
        invoke('player', 'start', url, { ...meta, sharedFrames: true, frameBuffer }),
        3000,
        'shared frame start timed out'
      )
      if (shared && shared.ok) {
        if (!isCurrent()) {
          await invoke('player', 'stop')
          return null
        }
        snapshot = shared.value
        if (!configureVideoCanvas({ ...(snapshot.renderer || {}), buffer: frameBuffer })) snapshot = null
      }
    }
    if (!snapshot) {
      if (!isCurrent()) return null
      snapshot = await checked(() => invoke('player', 'start', url, { ...meta, sharedFrames: false }))
      if (!isCurrent()) {
        await invoke('player', 'stop')
        return null
      }
      configureVideoCanvas(snapshot.renderer)
    }
    applyVideoSnapshot(snapshot)
    return snapshot
  }

  async function restartCurrentVideo(extra = {}, context = currentVideoContext()) {
    if (!isCurrentVideoContext(context)) return false
    const url = selectedVideoUrl()
    if (!url) throw new Error(__i18nRuntime.t("copy.7214349ef0ab"))
    showVideoBusy(true)
    const meta = videoStartMeta(extra)
    try {
      if (await canUseSharedFrameBuffer()) {
        if (!isCurrentVideoContext(context)) return false
        const frameBuffer = new SharedArrayBuffer(meta.width * meta.height * 4)
        const snapshot = await checked(() => invoke('player', 'restart', url, {
          ...meta,
          sharedFrames: true,
          frameBuffer,
        }))
        if (!isCurrentVideoContext(context)) return false
        configureVideoCanvas({ ...(snapshot.renderer || {}), buffer: frameBuffer })
        applyVideoSnapshot(snapshot)
        return true
      }
      if (!isCurrentVideoContext(context)) return false
      const snapshot = await checked(() => invoke('player', 'restart', url, { ...meta, sharedFrames: false }))
      if (!isCurrentVideoContext(context)) return false
      configureVideoCanvas(snapshot.renderer)
      applyVideoSnapshot(snapshot)
      return true
    } catch (error) {
      if (!isCurrentVideoContext(context)) return false
      const recovery = await invoke('player', 'snapshot')
      if (!isCurrentVideoContext(context)) return false
      if (recovery && recovery.ok && recovery.value && recovery.value.active) {
        applyVideoSnapshot(recovery.value)
      } else {
        setVideoControlsEnabled(false)
        resetVideoCanvas()
        showError(error.message || String(error))
      }
      throw error
    }
  }

  async function stopVideo() {
    if (!media || media.mediaType !== 'video') return
    const pending = invoke('player', 'stop')
    state.video.stopPromise = pending
    try { await pending } catch {}
    if (state.video.stopPromise === pending) state.video.stopPromise = null
  }

  async function toggleVideo() {
    if (!state.video.controlsEnabled) return
    try {
      if (state.video.paused && state.video.duration && state.video.position >= state.video.duration - 0.25) {
        await checked(() => invoke('player', 'seek', 0))
      }
      applyVideoSnapshot(await checked(() => invoke('player', 'setPaused', !state.video.paused)))
    } catch (error) {
      reportControlError(error.message || String(error))
    }
  }

  async function seekVideoTo(position) {
    state.video.seeking = true
    showVideoChrome()
    state.video.position = clampVideoPosition(position)
    setVideoSeek(state.video.position)
    try {
      applyVideoSnapshot(await checked(() => invoke('player', 'seek', state.video.position)))
    } catch (error) {
      reportControlError(error.message || String(error))
    } finally {
      setTimeout(() => { state.video.seeking = false; scheduleVideoChromeHide() }, 350)
    }
  }

  function seekPositionFromClientX(clientX, wrap) {
    const duration = Math.max(0, state.video.duration || 0)
    if (!duration || !wrap) return 0
    const rect = wrap.getBoundingClientRect()
    const x = Math.max(0, Math.min(Math.max(1, rect.width), clientX - rect.left))
    return clampVideoPosition(duration * x / Math.max(1, rect.width))
  }

  function activeSeekPositionFromPointer(event, wrap) {
    const drag = state.video.seekDrag
    if (drag && drag.fromKnob) {
      const width = Math.max(1, wrap.getBoundingClientRect().width)
      return clampVideoPosition(drag.startPosition + ((event.clientX - drag.startX) / width) * state.video.duration)
    }
    return seekPositionFromClientX(event.clientX, wrap)
  }

  function beginVideoSeekPointer(event) {
    if (!state.video.controlsEnabled || (event.button != null && event.button !== 0) || !state.video.duration) return
    event.preventDefault()
    const wrap = event.currentTarget
    const fromKnob = !!(event.target && event.target.closest && event.target.closest('#videoSeekKnob'))
    const startPosition = fromKnob ? state.video.position : seekPositionFromClientX(event.clientX, wrap)
    state.video.seekDrag = { pointerId: event.pointerId, fromKnob, startX: event.clientX, startPosition }
    state.video.seeking = true
    showVideoChrome()
    if (typeof wrap.setPointerCapture === 'function') {
      try { wrap.setPointerCapture(event.pointerId) } catch {}
    }
    state.video.position = startPosition
    setVideoSeek(startPosition)
  }

  function moveVideoSeekPointer(event) {
    const drag = state.video.seekDrag
    if (!drag || drag.pointerId !== event.pointerId) return
    event.preventDefault()
    state.video.position = activeSeekPositionFromPointer(event, event.currentTarget)
    setVideoSeek(state.video.position)
  }

  function endVideoSeekPointer(event) {
    const drag = state.video.seekDrag
    if (!drag || drag.pointerId !== event.pointerId) return
    event.preventDefault()
    const wrap = event.currentTarget
    const position = activeSeekPositionFromPointer(event, wrap)
    const shouldCommit = !drag.fromKnob || Math.abs(event.clientX - drag.startX) > 2
    state.video.seekDrag = null
    if (typeof wrap.releasePointerCapture === 'function') {
      try { wrap.releasePointerCapture(event.pointerId) } catch {}
    }
    if (shouldCommit) seekVideoTo(position)
    else {
      state.video.seeking = false
      setVideoSeek(state.video.position)
    }
  }

  function cancelVideoSeekPointer(event) {
    if (!state.video.seekDrag || state.video.seekDrag.pointerId !== event.pointerId) return
    state.video.seekDrag = null
    state.video.seeking = false
    setVideoSeek(state.video.position)
    scheduleVideoChromeHide()
  }

  async function setVideoVolume(value) {
    state.video.volume = Math.max(0, Math.min(100, Math.round(Number(value) || 0)))
    try {
      applyVideoSnapshot(await checked(() => invoke('player', 'setVolume', state.video.volume)))
    } catch (error) {
      reportControlError(error.message || String(error))
    }
  }

  async function setVideoSpeed(value) {
    const speed = Number(value)
    if (!VIDEO_SPEEDS.includes(speed)) return
    try {
      applyVideoSnapshot(await checked(() => invoke('player', 'setSpeed', speed)))
    } catch (error) {
      speedSelect.value = String(state.video.speed)
      reportControlError(error.message || String(error))
    }
  }

  async function setVideoQuality(key) {
    const context = currentVideoContext()
    const previous = state.video.quality
    state.video.quality = key
    setVideoControlsEnabled(false)
    try {
      if (!await restartCurrentVideo({}, context)) return
      setVideoControlsEnabled(true)
    } catch (error) {
      if (!isCurrentVideoContext(context)) return
      state.video.quality = previous
      updateQualitySelect()
      setVideoControlsEnabled(true)
      reportControlError(error.message || String(error))
    } finally {
      if (isCurrentVideoContext(context)) showVideoBusy(false)
    }
  }

  function clearVideoChromeTimer() {
    if (state.video.chromeTimer) clearTimeout(state.video.chromeTimer)
    state.video.chromeTimer = null
  }

  function videoChromeState() {
    const active = document.activeElement
    const controlsFocused = !!(active && ['INPUT', 'SELECT'].includes(active.tagName) &&
      active.closest && active.closest('.bottom,#settingsPanel'))
    return { mediaType: media && media.mediaType, ...state.video, controlsFocused }
  }

  function hideVideoChrome() {
    state.video.chromeTimer = null
    if (!shouldHideVideoChrome(videoChromeState())) return
    viewer.classList.add('chrome-hidden')
  }

  function scheduleVideoChromeHide() {
    clearVideoChromeTimer()
    if (!shouldHideVideoChrome(videoChromeState())) return
    state.video.chromeTimer = setTimeout(hideVideoChrome, 3000)
  }

  function showVideoChrome() {
    viewer.classList.remove('chrome-hidden')
    scheduleVideoChromeHide()
  }

  function updateSubtitleUi() {
    const subtitle = state.video.subtitle
    setText('#subtitleName', subtitle.name || __i18nRuntime.t("copy.80403bf487dd"))
    $('#subtitleVisible').checked = !!subtitle.visible
    $('#subtitleVisible').disabled = !subtitle.name
    $('#subtitlePosition').value = subtitle.position
    setText('#subtitleScaleValue', Math.round(subtitle.scale * 100))
  }

  function setSubtitleOpenBusy(busy) {
    state.cloudPicker.submitting = !!busy
    const disabled = !!busy || !state.video.controlsEnabled
    $('#subtitleCloudBtn').disabled = disabled
    $('#subtitleLocalBtn').disabled = disabled
    $('#cloudSubtitleCancel').disabled = !!busy
    $('#cloudSubtitleBack').disabled = !!busy || state.cloudPicker.stack.length === 0
    $('#cloudSubtitleMore').disabled = !!busy || state.cloudPicker.loading
    if (state.cloudPicker.open) renderCloudSubtitleEntries()
  }

  function setCloudPickerStatus(message, isError) {
    const element = $('#cloudSubtitleStatus')
    element.textContent = message
    element.classList.toggle('error', !!isError)
  }

  function updateCloudPickerHeader() {
    setText('#cloudSubtitleTitle', state.cloudPicker.folderName === __i18nRuntime.t("copy.0733b7111597")
      ? __i18nRuntime.t("copy.b6af814c14ac")
      : state.cloudPicker.folderName)
    $('#cloudSubtitleBack').disabled = state.cloudPicker.submitting || state.cloudPicker.stack.length === 0
  }

  function renderCloudSubtitleEntries() {
    const picker = state.cloudPicker
    const list = $('#cloudSubtitleList')
    list.textContent = ''
    for (const entry of picker.entries) {
      const type = cloudSubtitleEntryType(entry)
      if (!type) continue
      const button = document.createElement('button')
      button.type = 'button'
      button.className = `cloud-picker-row ${type}`
      button.setAttribute('role', 'listitem')
      button.disabled = picker.submitting
      const kind = document.createElement('span')
      kind.className = 'cloud-picker-kind'
      kind.setAttribute('aria-hidden', 'true')
      const name = document.createElement('span')
      name.className = 'cloud-picker-name'
      name.textContent = entry.name
      button.append(kind, name)
      button.onclick = () => {
        if (type === 'folder') navigateCloudSubtitleFolder(entry)
        else selectCloudSubtitle(entry)
      }
      list.append(button)
    }
    const more = $('#cloudSubtitleMore')
    const canRetry = picker.retryPageToken !== null
    more.hidden = !picker.nextPageToken && !canRetry
    more.textContent = canRetry ? __i18nRuntime.t("copy.e2d53a6d3a6a") : __i18nRuntime.t("copy.3a0fab4978fb")
    more.disabled = picker.loading || picker.submitting
    updateCloudPickerHeader()
  }

  function resetCloudPickerFolder(parentId, folderName) {
    const picker = state.cloudPicker
    picker.generation += 1
    picker.parentId = String(parentId || '')
    picker.folderName = String(folderName || __i18nRuntime.t("copy.0733b7111597"))
    picker.entries = []
    picker.seenIds = new Set()
    picker.pageTokens = new Set()
    picker.nextPageToken = ''
    picker.retryPageToken = null
    picker.pages = 0
    picker.loading = false
    renderCloudSubtitleEntries()
  }

  async function loadCloudPickerPage(append = false) {
    const picker = state.cloudPicker
    if (!picker.open || picker.loading || picker.submitting) return
    const retrying = picker.retryPageToken !== null
    if (append && !picker.nextPageToken && !retrying) return
    if (picker.pages >= CLOUD_PICKER_MAX_PAGES || picker.entries.length >= CLOUD_PICKER_MAX_ROWS) {
      picker.nextPageToken = ''
      setCloudPickerStatus(__i18nRuntime.t("copy.cd21000d2ea7"), true)
      renderCloudSubtitleEntries()
      return
    }
    const generation = picker.generation
    const parentId = picker.parentId
    const pageToken = retrying ? picker.retryPageToken : (append ? picker.nextPageToken : '')
    picker.loading = true
    $('#cloudSubtitleMore').disabled = true
    setCloudPickerStatus(append ? __i18nRuntime.t("copy.ef7906fa7ffc") : __i18nRuntime.t("copy.9d0e0b4852c3"))
    try {
      const page = await checked(() => invoke('client', 'listFiles', parentId, pageToken))
      if (!picker.open || generation !== picker.generation || parentId !== picker.parentId) return
      const merged = mergeCloudPickerPage(picker, page)
      picker.entries = merged.entries
      picker.seenIds = merged.seenIds
      picker.pageTokens = merged.pageTokens
      picker.pages = merged.pages
      picker.nextPageToken = merged.nextPageToken
      picker.retryPageToken = null
      const bounded = merged.bounded
      if (!picker.entries.length) setCloudPickerStatus(__i18nRuntime.t("copy.23baffbbb762"))
      else if (bounded) setCloudPickerStatus(`${__i18nRuntime.t("copy.6bf018dae2d1")} ${picker.entries.length} ${__i18nRuntime.t("copy.64728a772742")}，${__i18nRuntime.t("copy.33b5c31db9d6")}`)
      else setCloudPickerStatus(`${__i18nRuntime.t("copy.6bf018dae2d1")} ${picker.entries.length} ${__i18nRuntime.t("copy.64728a772742")}`)
      renderCloudSubtitleEntries()
    } catch (error) {
      if (picker.open && generation === picker.generation) {
        picker.retryPageToken = pageToken
        setCloudPickerStatus(error.message || __i18nRuntime.t("copy.412dcc5e07d6"), true)
        renderCloudSubtitleEntries()
      }
    } finally {
      if (picker.open && generation === picker.generation) {
        picker.loading = false
        $('#cloudSubtitleMore').disabled = picker.submitting
      }
    }
  }

  function openCloudSubtitlePicker() {
    if (!media || media.mediaType !== 'video' || state.cloudPicker.submitting) return
    closeSettingsPanel()
    const picker = state.cloudPicker
    picker.open = true
    picker.stack = []
    $('#cloudSubtitlePicker').hidden = false
    resetCloudPickerFolder('', __i18nRuntime.t("copy.0733b7111597"))
    $('#cloudSubtitleCancel').focus()
    loadCloudPickerPage(false)
  }

  function closeCloudSubtitlePicker(force = false) {
    const picker = state.cloudPicker
    if (picker.submitting && !force) return
    picker.generation += 1
    picker.open = false
    picker.loading = false
    if (force) picker.submitting = false
    const panel = $('#cloudSubtitlePicker')
    if (panel) panel.hidden = true
    if (!picker.submitting) setSubtitleOpenBusy(false)
  }

  function navigateCloudSubtitleFolder(entry) {
    const picker = state.cloudPicker
    if (!picker.open || picker.loading || picker.submitting) return
    picker.stack.push({ id: picker.parentId, name: picker.folderName })
    resetCloudPickerFolder(entry.id, entry.name)
    loadCloudPickerPage(false)
  }

  function navigateCloudSubtitleBack() {
    const picker = state.cloudPicker
    if (!picker.open || picker.loading || picker.submitting || !picker.stack.length) return
    const previous = picker.stack.pop()
    resetCloudPickerFolder(previous.id, previous.name)
    loadCloudPickerPage(false)
  }

  async function selectCloudSubtitle(entry) {
    if (!window.pikpak || typeof window.pikpak.loadCloudSubtitle !== 'function') {
      setCloudPickerStatus(__i18nRuntime.t("copy.819430a9a5d3"), true)
      return
    }
    const context = currentVideoContext()
    if (!isCurrentVideoContext(context) || state.cloudPicker.submitting) return
    setSubtitleOpenBusy(true)
    setCloudPickerStatus(`${__i18nRuntime.t("copy.3667cb105a26")} ${entry.name}`)
    try {
      const value = await checked(() => window.pikpak.loadCloudSubtitle(entry.id, entry.name, context.fileId))
      if (!isCurrentVideoContext(context)) return
      state.video.subtitle = { name: value.name, visible: true, position: 100, scale: 1 }
      updateSubtitleUi()
      const snapshot = await checked(() => invoke('player', 'snapshot'))
      if (!isCurrentVideoContext(context)) return
      applyVideoSnapshot(snapshot)
      setStatus(`${__i18nRuntime.t("copy.618e87c664f2")}：${value.name}`)
      closeCloudSubtitlePicker(true)
    } catch (error) {
      if (isCurrentVideoContext(context)) {
        setCloudPickerStatus(__i18nRuntime.t("copy.9ab02d1cbe49"), true)
        reportControlError(error.message || String(error))
      }
    } finally {
      if (isCurrentVideoContext(context)) setSubtitleOpenBusy(false)
    }
  }

  async function loadLocalSubtitle() {
    if (!window.pikpak || typeof window.pikpak.loadSubtitle !== 'function') return reportControlError(__i18nRuntime.t("copy.d7d334669665"))
    if (state.cloudPicker.submitting) return
    const context = currentVideoContext()
    setSubtitleOpenBusy(true)
    try {
      const value = await checked(() => window.pikpak.loadSubtitle())
      if (!isCurrentVideoContext(context)) return
      if (!value || value.cancelled) return
      state.video.subtitle = { name: value.name, visible: true, position: 100, scale: 1 }
      updateSubtitleUi()
      const snapshot = await checked(() => invoke('player', 'snapshot'))
      if (!isCurrentVideoContext(context)) return
      applyVideoSnapshot(snapshot)
      setStatus(`${__i18nRuntime.t("copy.618e87c664f2")}：${value.name}`)
    } catch (error) {
      if (isCurrentVideoContext(context)) reportControlError(error.message || String(error))
    } finally {
      if (isCurrentVideoContext(context)) setSubtitleOpenBusy(false)
    }
  }

  async function setSubtitleValue(method, value) {
    try {
      applyVideoSnapshot(await checked(() => invoke('player', method, value)))
    } catch (error) {
      updateSubtitleUi()
      reportControlError(error.message || String(error))
    }
  }

  function updateAudioUi() {
    const select = $('#audioTrackSelect')
    const tracks = state.video.audioTracks
    if (tracks.length) {
      select.disabled = false
      select.innerHTML = tracks.map((track) => `<option value="${track.id}">${esc(track.label)}</option>`).join('')
      if (state.video.audioSelectedId != null) select.value = String(state.video.audioSelectedId)
    } else {
      select.disabled = true
      select.innerHTML = __i18nRuntime.t("copy.70731e871677")
    }
    setText('#audioDelayValue', state.video.audioDelay.toFixed(1))
  }

  async function setAudioDelay(value) {
    const delay = Math.max(-30, Math.min(30, Math.round(Number(value) * 10) / 10))
    try {
      applyVideoSnapshot(await checked(() => invoke('player', 'setAudioDelay', delay)))
    } catch (error) {
      reportControlError(error.message || String(error))
    }
  }

  async function setHardwareAcceleration(enabled) {
    const context = currentVideoContext()
    const previous = state.video.hardwareAcceleration
    const next = !!enabled
    let restarted = false
    $('#hardwareAcceleration').disabled = true
    try {
      if (!await restartCurrentVideo({ hardwareAcceleration: next }, context)) return
      restarted = true
      await checked(() => invoke('settings', 'set', 'hardwareAcceleration', next))
      state.video.hardwareAcceleration = next
      $('#hardwareAcceleration').checked = next
    } catch (error) {
      if (!isCurrentVideoContext(context)) return
      if (restarted) {
        try { await restartCurrentVideo({ hardwareAcceleration: previous }, context) } catch {}
      }
      try { await invoke('settings', 'set', 'hardwareAcceleration', previous) } catch {}
      state.video.hardwareAcceleration = previous
      $('#hardwareAcceleration').checked = previous
      reportControlError(error.message || String(error))
    } finally {
      $('#hardwareAcceleration').disabled = false
      if (isCurrentVideoContext(context)) showVideoBusy(false)
    }
  }

  function openSettingsPanel(tab = 'subtitle') {
    if (state.cloudPicker.submitting) return
    closeCloudSubtitlePicker()
    state.video.settingsOpen = true
    $('#settingsPanel').hidden = false
    showPanelTab(tab)
    showVideoChrome()
  }

  function closeSettingsPanel() {
    state.video.settingsOpen = false
    $('#settingsPanel').hidden = true
    scheduleVideoChromeHide()
  }

  function showPanelTab(tab) {
    document.querySelectorAll('[data-panel-tab]').forEach((button) => button.classList.toggle('active', button.dataset.panelTab === tab))
    document.querySelectorAll('[data-panel-body]').forEach((body) => { body.hidden = body.dataset.panelBody !== tab })
  }

  function bindSettingsPanel() {
    for (const selector of ['#settingsBtn', '#videoSettingsBtn']) {
      $(selector).onclick = (event) => {
        event.stopPropagation()
        if (state.video.settingsOpen) closeSettingsPanel()
        else openSettingsPanel()
      }
    }
    document.querySelectorAll('[data-panel-tab]').forEach((button) => {
      button.onclick = () => showPanelTab(button.dataset.panelTab)
    })
    $('#subtitleCloudBtn').onclick = openCloudSubtitlePicker
    $('#subtitleLocalBtn').onclick = loadLocalSubtitle
    $('#cloudSubtitleBack').onclick = navigateCloudSubtitleBack
    $('#cloudSubtitleCancel').onclick = () => closeCloudSubtitlePicker()
    $('#cloudSubtitleMore').onclick = () => loadCloudPickerPage(true)
    $('#subtitleVisible').onchange = (event) => setSubtitleValue('setSubtitleVisibility', event.target.checked)
    $('#subtitlePosition').onchange = (event) => setSubtitleValue('setSubtitlePosition', Number(event.target.value))
    $('#subtitlePositionDefault').onclick = () => setSubtitleValue('setSubtitlePosition', 100)
    $('#subtitleScaleDefault').onclick = () => setSubtitleValue('setSubtitleScale', 1)
    $('#subtitleScaleDown').onclick = () => setSubtitleValue('setSubtitleScale', Math.max(0.5, state.video.subtitle.scale - 0.1))
    $('#subtitleScaleUp').onclick = () => setSubtitleValue('setSubtitleScale', Math.min(2, state.video.subtitle.scale + 0.1))
    $('#audioTrackSelect').onchange = async (event) => {
      try {
        applyVideoSnapshot(await checked(() => invoke('player', 'setAudioTrack', Number(event.target.value))))
      } catch (error) {
        updateAudioUi()
        reportControlError(error.message || String(error))
      }
    }
    $('#audioDelayDefault').onclick = () => setAudioDelay(0)
    $('#audioDelayDown').onclick = () => setAudioDelay(state.video.audioDelay - 0.1)
    $('#audioDelayUp').onclick = () => setAudioDelay(state.video.audioDelay + 0.1)
    document.querySelectorAll('input[name="endPolicy"]').forEach((input) => {
      input.onchange = () => { if (input.checked) state.video.endPolicy = input.value }
    })
    $('#hardwareAcceleration').onchange = (event) => setHardwareAcceleration(event.target.checked)
  }

  function bindVideoControls() {
    $('#playBtn').onclick = toggleVideo
    $('#centerPlayBtn').onclick = toggleVideo
    $('#videoCanvas').onclick = toggleVideo
    const seek = $('#videoSeek')
    seek.onpointerdown = beginVideoSeekPointer
    seek.onpointermove = moveVideoSeekPointer
    seek.onpointerup = endVideoSeekPointer
    seek.onpointercancel = cancelVideoSeekPointer
    $('#volumeRange').oninput = (event) => setVideoVolume(event.target.value)
    speedSelect.onchange = () => setVideoSpeed(speedSelect.value)
    $('#fullBtn').onclick = toggleFullscreen
    qualitySelect.onchange = () => setVideoQuality(qualitySelect.value)
  }

  async function handleEof(context) {
    if (!isCurrentVideoContext(context)) return
    state.video.paused = true
    applyVideoSnapshot({ paused: true, position: state.video.duration, duration: state.video.duration })
    const action = endPlaybackAction(state.video.endPolicy, state.index, state.gallery.length)
    if (action.type === 'pause') return
    if (action.type === 'restart') {
      try {
        await checked(() => invoke('player', 'seek', 0))
        if (!isCurrentVideoContext(context)) return
        const snapshot = await checked(() => invoke('player', 'setPaused', false))
        if (isCurrentVideoContext(context)) applyVideoSnapshot(snapshot)
      } catch (error) {
        if (isCurrentVideoContext(context)) reportControlError(error.message || String(error))
      }
      return
    }
    if (isCurrentVideoContext(context)) await openGalleryIndex(action.index)
  }

  function handlePlayerEvent(event) {
    if (!event || !media || media.mediaType !== 'video') return
    const eventFileId = event.snapshot && event.snapshot.current && event.snapshot.current.fileId
    const context = currentVideoContext(eventFileId || media.id)
    if (!isCurrentVideoContext(context)) return
    if (event.snapshot) applyVideoSnapshot(event.snapshot)
    if (event.type === 'frame-ready') scheduleVideoFrame(context)
    else if (event.type === 'tracks-changed') updateAudioUi()
    else if (event.type === 'error') {
      if (!state.video.refreshedOnError) {
        state.video.refreshedOnError = true
        checked(() => invoke('client', 'refreshMedias', media.id))
          .then((fresh) => {
            if (!isCurrentVideoContext(context)) return false
            const options = videoOptionsFromMedia(fresh)
            if (!options.length) throw new Error(event.message || __i18nRuntime.t("copy.891441b45491"))
            state.video.qualityOptions = options
            state.video.quality = options[0].key
            updateQualitySelect()
            return restartCurrentVideo({}, context)
          })
          .catch((error) => {
            if (isCurrentVideoContext(context)) showError(error.message || String(error))
          })
      } else showError(event.message || __i18nRuntime.t("copy.891441b45491"))
    } else if (event.type === 'eof') {
      handleEof(context)
    }
  }

  async function showImage(isCurrent) {
    bindImageMouse()
    const fileId = media.id
    const resource = await imageResources.load(fileId, [fileId])
    if (!isCurrent() || !media || media.id !== fileId) return
    activateImageResource(resource)
    $('#empty').hidden = true
    imageScroll.hidden = false
    applyImageTransform()
    preloadAdjacentImages()
  }

  async function showVideo(isCurrent) {
    if (!isCurrent()) return
    if (videoControls) videoControls.hidden = false
    setVideoControlsEnabled(false)
    if (!state.video.eventBound && window.pikpak && typeof window.pikpak.onPlayerEvent === 'function') {
      window.pikpak.onPlayerEvent(handlePlayerEvent)
      state.video.eventBound = true
    }
    if (!await checked(() => invoke('player', 'available'))) throw new Error(__i18nRuntime.t("copy.dcc30badb615"))
    if (!isCurrent()) return
    const options = await resolveVideoOptions()
    if (!isCurrent()) return
    if (!options.length) throw new Error(__i18nRuntime.t("copy.420eca3f47e1"))
    state.video.qualityOptions = options
    let preferences = {}
    try { const settings = await invoke('settings', 'get'); preferences = settings && (settings.preferences || settings.value && settings.value.preferences) || {} } catch {}
    const selectedQuality = selectQualityOption(options, preferences.defaultQuality)
    state.video.quality = selectedQuality ? selectedQuality.key : options[0].key
    state.video.endPolicy = preferences.autoPlayNext === false ? 'pause' : 'list'
    state.video.defaultSubtitle = String(preferences.defaultSubtitle || 'off')
    state.video.subtitle.visible = state.video.defaultSubtitle !== 'off'
    state.video.subtitle.preference = state.video.defaultSubtitle
    updateSubtitleUi()
    updateQualitySelect()
    resetVideoCanvas()
    $('#empty').hidden = true
    videoPlayer.hidden = false
    setVideoSeek(0)
    await startCurrentVideoUrl(isCurrent)
    if (!isCurrent()) return
    setVideoControlsEnabled(true)
    showVideoBusy(false)
  }

  function setFilmstripOpen(open) {
    state.filmstripOpen = !!open
    viewer.classList.toggle('filmstrip-collapsed', !state.filmstripOpen)
    if (mediaCounter) mediaCounter.setAttribute('aria-expanded', String(state.filmstripOpen))
  }

  function toggleFilmstrip() {
    setFilmstripOpen(!state.filmstripOpen)
    showPreviewCounter()
  }

  async function togglePin() {
    if (!window.pikpak || typeof window.pikpak.setMediaViewerAlwaysOnTop !== 'function') return
    const previous = state.alwaysOnTop
    const desired = !previous
    try {
      const value = await checked(() => window.pikpak.setMediaViewerAlwaysOnTop(desired))
      state.alwaysOnTop = !!value.enabled
      $('#pinBtn').classList.toggle('active', state.alwaysOnTop)
    } catch (error) {
      state.alwaysOnTop = previous
      $('#pinBtn').classList.toggle('active', previous)
      reportControlError(error.message || String(error))
    }
  }

  function toggleFullscreen() {
    const pending = !document.fullscreenElement && document.documentElement.requestFullscreen
      ? document.documentElement.requestFullscreen()
      : (document.exitFullscreen ? document.exitFullscreen() : null)
    if (pending && typeof pending.catch === 'function') pending.catch(() => {})
  }

  function updateFullscreenButtons(fullscreen) {
    const action = fullscreen ? __i18nRuntime.t("copy.a170c537d009") : __i18nRuntime.t("copy.93c44f6b1b28")
    const path = fullscreen
      ? 'M4 9h5V4M20 9h-5V4M15 20v-5h5M9 20v-5H4'
      : 'M9 4H4v5M15 4h5v5M20 15v5h-5M4 15v5h5'
    for (const selector of ['#fullBtn', '#imageFullBtn']) {
      const button = $(selector)
      if (!button) continue
      button.title = action
      button.setAttribute('aria-label', action)
    }
    const videoIcon = $('#videoFullscreenIcon')
    const imageIcon = $('#imageFullscreenIcon')
    if (videoIcon) videoIcon.setAttribute('d', path)
    if (imageIcon) imageIcon.setAttribute('d', path)
  }

  function syncFullscreenUi() {
    const fullscreen = !!document.fullscreenElement
    const next = nextFullscreenFilmstripState({
      open: state.filmstripOpen,
      restoreOpen: state.filmstripRestoreOpen,
    }, fullscreen)
    state.filmstripRestoreOpen = next.restoreOpen
    setFilmstripOpen(next.open)
    updateFullscreenButtons(fullscreen)
  }

  function bindGlobalControls() {
    $('#prevMediaBtn').onclick = () => goMedia(-1)
    $('#nextMediaBtn').onclick = () => goMedia(1)
    $('#thumbPrevBtn').onclick = () => goMedia(-1)
    $('#thumbNextBtn').onclick = () => goMedia(1)
    mediaCounter.onclick = toggleFilmstrip
    $('#pinBtn').onclick = togglePin
    bindImageTools()
    bindVideoControls()
    bindSettingsPanel()
    const external = $('#externalPlayerBtn')
    if (external) external.onclick = async () => {
      try { await checked(() => invoke('player', 'openExternal', 'mpv')) }
      catch (error) {
        const url = state.video.currentUrl || ''
        if (url && window.pikpak && typeof window.pikpak.writeClipboard === 'function') {
          await window.pikpak.writeClipboard(url).catch(() => {})
        }
        reportControlError(error.message || __i18nRuntime.t("copy.3e1facb3b12a"))
      }
    }
    document.addEventListener('pointermove', showVideoChrome)
    document.addEventListener('focusin', showVideoChrome)
    document.addEventListener('focusout', () => setTimeout(scheduleVideoChromeHide, 0))
    document.addEventListener('pointermove', showPreviewCounter)
    document.addEventListener('pointerdown', showPreviewCounter)
    document.addEventListener('wheel', showPreviewCounter, { passive: true })
    document.addEventListener('focusin', showPreviewCounter)
    document.addEventListener('focusout', () => setTimeout(schedulePreviewCounterHide, 0))
    document.addEventListener('fullscreenchange', syncFullscreenUi)
    document.addEventListener('click', (event) => {
      if (!event.target.closest('#imageMenu,#imageMoreBtn')) closeImageMenu()
      if (state.video.settingsOpen && !event.target.closest('#settingsPanel,#settingsBtn,#videoSettingsBtn')) closeSettingsPanel()
    })
    updatePlayButton()
    updateFullscreenButtons(!!document.fullscreenElement)
  }

  window.addEventListener('keydown', (event) => {
    showVideoChrome()
    showPreviewCounter()
    const inField = event.target && ['INPUT', 'SELECT', 'TEXTAREA'].includes(event.target.tagName)
    if (event.key === 'Escape') {
      if (document.fullscreenElement) return
      if (state.cloudPicker.open) closeCloudSubtitlePicker()
      else if (state.video.settingsOpen) closeSettingsPanel()
      else if (!$('#imageMenu').hidden) closeImageMenu()
      else window.close()
      return
    }
    if (media && media.mediaType === 'image') {
      if (event.key === 'ArrowLeft' && state.gallery.length > 1) { goMedia(-1); event.preventDefault() }
      else if (event.key === 'ArrowRight' && state.gallery.length > 1) { goMedia(1); event.preventDefault() }
      else if (event.key === '0') { state.fit = false; state.zoom = 1; applyImageTransform() }
      else if (event.key === '+' || event.key === '=') imageZoom(1.25)
      else if (event.key === '-') imageZoom(1 / 1.25)
    } else if (media && media.mediaType === 'video' && !inField) {
      if (event.key === ' ') { toggleVideo(); event.preventDefault() }
      else if (event.key === 'ArrowLeft') { seekVideoTo(Math.max(0, state.video.position - 10)); event.preventDefault() }
      else if (event.key === 'ArrowRight') { seekVideoTo(Math.min(state.video.duration || 0, state.video.position + 10)); event.preventDefault() }
      else if (event.key === 'f' || event.key === 'F') toggleFullscreen()
    }
  })

  window.addEventListener('beforeunload', () => {
    clearVideoChromeTimer()
    previewCounterVisibility.dispose()
    imageWheelZoom.cancel()
    imageResources.clear()
    if (media && media.mediaType === 'video') invoke('player', 'stop')
  })

  async function start() {
    if (window.PikPakI18n && !window.PikPakI18n.isReady()) {
      window.addEventListener('languagechange', () => { void start() }, { once: true })
      return
    }
    if (!start._languageListener) {
      start._languageListener = true
      window.addEventListener('languagechange', () => {
        setViewerMode(state.media && state.media.mediaType)
        renderFilmstrip()
        updateGalleryButtons()
      })
    }
    bindGlobalControls()
    if (!initializeGallery(initialPayload)) {
      setViewerMode(null)
      renderFilmstrip()
      updateGalleryButtons()
      showError(__i18nRuntime.t("copy.84b8e7e2f268"))
      return
    }
    await openGalleryIndex(state.index)
  }

  start()
})()
