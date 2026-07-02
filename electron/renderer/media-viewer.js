'use strict';

(function () {
  const $ = (s) => document.querySelector(s)
  const initialPayload = readPayload()
  let media = null
  const viewer = $('.viewer')
  const image = $('#imageView')
  const stage = $('#stage')
  const status = $('#status')
  const zoomText = $('#zoomText')
  const qualitySelect = $('#qualitySelect')
  const videoPlayer = $('#videoPlayer')
  const videoControls = $('#videoControls')
  const filmstrip = $('#filmstrip')
  const thumbTrack = $('#thumbTrack')
  const mediaCounter = $('#mediaCounter')
  const state = {
    gallery: [],
    index: 0,
    loadId: 0,
    zoom: 1,
    fit: true,
    rotate: 0,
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
    },
    imageDrag: null,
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
    const items = (Array.isArray(payload.playlist) ? payload.playlist : [current])
      .map(normalizedItem)
      .filter(Boolean)
      .filter((item) => {
        if (seen.has(item.id)) return false
        seen.add(item.id)
        return true
      })
    if (!items.some((item) => item.id === current.id)) items.unshift(current)
    state.gallery = items.length ? items : [current]
    const payloadIndex = Number(payload.index)
    const idIndex = state.gallery.findIndex((item) => item.id === current.id)
    state.index = payloadIndex >= 0 && payloadIndex < state.gallery.length
      ? payloadIndex
      : Math.max(0, idIndex)
    media = state.gallery[state.index]
    return true
  }

  function invoke(moduleName, methodName, ...args) {
    if (!window.pikpak || typeof window.pikpak.invoke !== 'function') {
      return Promise.resolve({ ok: false, reason: 'IPC bridge unavailable' })
    }
    return Promise.resolve(window.pikpak.invoke(moduleName, methodName, ...args)).catch((err) => ({
      ok: false,
      reason: err && err.message ? err.message : String(err),
    }))
  }

  async function checked(call) {
    const res = await call()
    if (!res || !res.ok) throw new Error((res && res.reason) || '请求失败')
    return res.value
  }

  function setText(id, value) {
    const el = $(id)
    if (el) el.textContent = value
  }

  function setStatus(text, isError) {
    if (!status) return
    status.textContent = text
    status.classList.toggle('error', !!isError)
  }

  function setViewerMode(mediaType) {
    if (!viewer) return
    viewer.classList.toggle('image-active', mediaType === 'image')
    viewer.classList.toggle('video-active', mediaType === 'video')
  }

  function esc(value) {
    return String(value == null ? '' : value).replace(/[&<>"]/g, (c) => ({
      '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;',
    })[c])
  }

  function fmtSize(value) {
    const n = Number(value || 0)
    if (!n) return ''
    const units = ['B', 'KB', 'MB', 'GB', 'TB']
    let v = n
    let i = 0
    while (v >= 1024 && i < units.length - 1) {
      v /= 1024
      i += 1
    }
    return `${v >= 100 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`
  }

  function fmtDur(value) {
    const total = Math.max(0, Math.floor(Number(value || 0)))
    const h = Math.floor(total / 3600)
    const m = Math.floor((total % 3600) / 60)
    const s = total % 60
    const two = (n) => String(n).padStart(2, '0')
    return h ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`
  }

  function showError(message) {
    const empty = $('#empty')
    const emptyText = $('#emptyText')
    if (empty) empty.hidden = false
    if (emptyText) emptyText.textContent = message
    if (image) image.hidden = true
    if (videoPlayer) videoPlayer.hidden = true
    if (videoControls) videoControls.hidden = true
    setStatus(message, true)
  }

  function mediaUrl(value) {
    if (!value) return ''
    if (typeof value === 'string') return value
    if (typeof value.url === 'string') return value.url
    if (typeof value.preferredUrl === 'string') return value.preferredUrl
    if (typeof value.originalUrl === 'string') return value.originalUrl
    return ''
  }

  function updateMediaHeader() {
    document.title = (media && media.name) || 'PikPak Viewer'
    setText('#mediaName', (media && media.name) || 'PikPak Viewer')
    setText('#mediaMeta', media ? [media.mediaType === 'image' ? '图片' : '视频', media.mimeType || '', fmtSize(media.size)].filter(Boolean).join(' · ') : '媒体参数无效')
    if (mediaCounter) {
      mediaCounter.hidden = state.gallery.length <= 1
      mediaCounter.textContent = `${state.index + 1} / ${state.gallery.length}`
    }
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
      const active = index === state.index ? ' active' : ''
      const type = item.mediaType === 'video' ? '视频' : '图片'
      const mediaThumb = item.thumbnailUrl
        ? `<img src="${esc(item.thumbnailUrl)}" alt="">`
        : `<div class="thumb-fallback">${esc(type)}</div>`
      return `<button class="thumb-item${active}" data-gallery-index="${index}" title="${esc(item.name)}">${mediaThumb}<span class="thumb-kind">${esc(type)}</span></button>`
    }).join('')
    thumbTrack.querySelectorAll('[data-gallery-index]').forEach((button) => {
      button.onclick = () => openGalleryIndex(Number(button.dataset.galleryIndex))
    })
    const active = thumbTrack.querySelector('.thumb-item.active')
    if (active && typeof active.scrollIntoView === 'function') {
      active.scrollIntoView({ inline: 'center', block: 'nearest', behavior: 'smooth' })
    }
  }

  function updateGalleryButtons() {
    const disabled = state.gallery.length <= 1
    for (const id of ['#prevMediaBtn', '#nextMediaBtn', '#thumbPrevBtn', '#thumbNextBtn']) {
      const button = $(id)
      if (button) {
        button.disabled = disabled
        button.hidden = disabled
      }
    }
  }

  function resetVideoState() {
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
  }

  function resetCurrentMediaView() {
    state.loadId += 1
    state.zoom = 1
    state.fit = true
    state.rotate = 0
    state.imageDrag = null
    resetVideoState()
    setViewerMode(media && media.mediaType)
    if (image) {
      image.onload = null
      image.onerror = null
      image.removeAttribute('src')
      image.hidden = true
      image.style.width = ''
      image.style.height = ''
      image.style.transform = ''
      image.classList.add('fit')
      image.classList.remove('zoomed')
    }
    if (videoPlayer) videoPlayer.hidden = true
    if (videoControls) videoControls.hidden = true
    const empty = $('#empty')
    const imageTools = $('#imageTools')
    const videoTools = $('#videoTools')
    if (empty) empty.hidden = false
    if (imageTools) imageTools.hidden = true
    if (videoTools) videoTools.hidden = true
    if (qualitySelect) qualitySelect.hidden = true
    setVideoControlsEnabled(false)
    if (stage) stage.classList.remove('image-mode', 'can-pan', 'dragging')
    if (zoomText) zoomText.textContent = ''
    resetVideoCanvas()
  }

  async function goMedia(delta) {
    if (state.gallery.length <= 1) return
    const next = (state.index + delta + state.gallery.length) % state.gallery.length
    await openGalleryIndex(next)
  }

  async function openGalleryIndex(index) {
    if (!state.gallery.length) return
    const nextIndex = Math.max(0, Math.min(state.gallery.length - 1, Number(index) || 0))
    const previous = media
    if (previous && previous.mediaType === 'video') await stopVideo()
    state.index = nextIndex
    media = state.gallery[state.index]
    resetCurrentMediaView()
    updateMediaHeader()
    renderFilmstrip()
    updateGalleryButtons()
    setStatus('正在解析媒体地址')
    try {
      if (media.mediaType === 'image') await showImage()
      else if (media.mediaType === 'video') await showVideo()
      else showError('不支持的媒体类型')
    } catch (err) {
      showError(err && err.message ? err.message : String(err))
    }
  }

  async function resolveImageUrl() {
    return mediaUrl(await checked(() => invoke('client', 'resolveFileUrl', media.id)))
  }

  function videoOptionsFromMedia(result) {
    const options = []
    const renditions = Array.isArray(result && result.renditions) ? result.renditions : []
    if (result && result.preferredUrl) options.push({ key: 'auto', label: '自动', url: result.preferredUrl })
    for (const [index, item] of renditions.entries()) {
      if (!item || !item.url) continue
      options.push({ key: `r${index}`, label: item.quality || item.category || `线路 ${index + 1}`, url: item.url })
    }
    if (!options.length && result && result.originalUrl) options.push({ key: 'original', label: '原画', url: result.originalUrl })
    return options
  }

  async function resolveVideoOptions() {
    try {
      const result = await checked(() => invoke('client', 'getMedias', media.id))
      const options = videoOptionsFromMedia(result)
      if (options.length) return options
    } catch {
      /* Fall through to the direct download URL below. */
    }
    const resolved = mediaUrl(await checked(() => invoke('client', 'resolveFileUrl', media.id)))
    return resolved ? [{ key: 'original', label: '原画', url: resolved }] : []
  }

  function applyImageTransform() {
    if (!image) return
    image.classList.toggle('fit', state.fit)
    image.classList.toggle('zoomed', !state.fit)
    if (stage) stage.classList.toggle('can-pan', !state.fit)
    image.style.transform = `rotate(${state.rotate}deg)`
    if (state.fit) {
      image.style.width = ''
      image.style.height = ''
    } else {
      const width = Math.max(1, image.naturalWidth || 1) * state.zoom
      image.style.width = `${width}px`
      image.style.height = 'auto'
    }
    if (zoomText) zoomText.textContent = state.fit ? '适应窗口' : `${Math.round(state.zoom * 100)}%`
  }

  function currentImageZoom() {
    if (!image || !image.naturalWidth) return state.zoom
    const rect = image.getBoundingClientRect()
    return Math.max(0.1, rect.width / image.naturalWidth)
  }

  function zoomImageAt(factor, clientX, clientY) {
    if (!image || image.hidden) return
    const before = image.getBoundingClientRect()
    const focusX = before.width > 0 ? (clientX - before.left) / before.width : 0.5
    const focusY = before.height > 0 ? (clientY - before.top) / before.height : 0.5
    if (state.fit) state.zoom = currentImageZoom()
    state.fit = false
    state.zoom = Math.max(0.1, Math.min(8, state.zoom * factor))
    applyImageTransform()
    const after = image.getBoundingClientRect()
    if (stage) {
      stage.scrollLeft += (after.left + focusX * after.width) - clientX
      stage.scrollTop += (after.top + focusY * after.height) - clientY
    }
  }

  function handleImageWheel(event) {
    if (!media || media.mediaType !== 'image' || !image || image.hidden) return
    event.preventDefault()
    zoomImageAt(event.deltaY < 0 ? 1.15 : 1 / 1.15, event.clientX, event.clientY)
  }

  function beginImagePan(event) {
    if (!media || media.mediaType !== 'image' || state.fit || event.button !== 0 || !stage) return
    event.preventDefault()
    state.imageDrag = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      scrollLeft: stage.scrollLeft,
      scrollTop: stage.scrollTop,
    }
    stage.classList.add('dragging')
    if (typeof stage.setPointerCapture === 'function' && event.pointerId != null) {
      try { stage.setPointerCapture(event.pointerId) } catch {}
    }
  }

  function moveImagePan(event) {
    const drag = state.imageDrag
    if (!drag || (drag.pointerId != null && event.pointerId !== drag.pointerId) || !stage) return
    event.preventDefault()
    stage.scrollLeft = drag.scrollLeft - (event.clientX - drag.startX)
    stage.scrollTop = drag.scrollTop - (event.clientY - drag.startY)
  }

  function endImagePan(event) {
    const drag = state.imageDrag
    if (!drag || (drag.pointerId != null && event.pointerId !== drag.pointerId)) return
    state.imageDrag = null
    if (stage) {
      stage.classList.remove('dragging')
      if (typeof stage.releasePointerCapture === 'function' && event.pointerId != null) {
        try { stage.releasePointerCapture(event.pointerId) } catch {}
      }
    }
  }

  function bindImageMouse() {
    if (!stage) return
    stage.onwheel = handleImageWheel
    stage.onpointerdown = beginImagePan
    stage.onpointermove = moveImagePan
    stage.onpointerup = endImagePan
    stage.onpointercancel = endImagePan
    stage.ondblclick = (event) => {
      if (!media || media.mediaType !== 'image' || !image || image.hidden) return
      if (state.fit) {
        state.fit = false
        state.zoom = 1
      } else {
        state.fit = true
      }
      applyImageTransform()
      event.preventDefault()
    }
  }

  function bindImageTools() {
    const fit = $('#fitBtn')
    const actual = $('#actualBtn')
    const out = $('#zoomOutBtn')
    const inc = $('#zoomInBtn')
    const left = $('#rotateLeftBtn')
    const right = $('#rotateRightBtn')
    if (fit) fit.onclick = () => { state.fit = true; applyImageTransform() }
    if (actual) actual.onclick = () => { state.fit = false; state.zoom = 1; applyImageTransform() }
    if (out) out.onclick = () => { state.fit = false; state.zoom = Math.max(0.1, state.zoom / 1.25); applyImageTransform() }
    if (inc) inc.onclick = () => { state.fit = false; state.zoom = Math.min(8, state.zoom * 1.25); applyImageTransform() }
    if (left) left.onclick = () => { state.rotate = (state.rotate - 90) % 360; applyImageTransform() }
    if (right) right.onclick = () => { state.rotate = (state.rotate + 90) % 360; applyImageTransform() }
  }

  function updateQualitySelect() {
    if (!qualitySelect) return
    const options = state.video.qualityOptions
    qualitySelect.hidden = options.length <= 1
    qualitySelect.disabled = !state.video.controlsEnabled || options.length <= 1
    qualitySelect.innerHTML = options.map((item) => `<option value="${esc(item.key)}">${esc(item.label)}</option>`).join('')
    qualitySelect.value = state.video.quality
  }

  function setVideoControlsEnabled(enabled) {
    state.video.controlsEnabled = !!enabled
    for (const id of ['#playBtn', '#volumeRange', '#speedBtn', '#fullBtn']) {
      const control = $(id)
      if (control) control.disabled = !state.video.controlsEnabled
    }
    const seek = $('#videoSeek')
    if (seek) {
      seek.classList.toggle('disabled', !state.video.controlsEnabled)
      seek.setAttribute('aria-disabled', state.video.controlsEnabled ? 'false' : 'true')
    }
    if (qualitySelect) qualitySelect.disabled = !state.video.controlsEnabled || qualitySelect.hidden
  }

  function selectedVideoUrl() {
    const active = state.video.qualityOptions.find((item) => item.key === state.video.quality)
    return active ? active.url : ''
  }

  function showVideoBusy(on) {
    const busy = $('#videoBusy')
    if (busy) busy.style.opacity = on ? '1' : ''
  }

  function getVideoCanvasPump() {
    if (state.video.canvasPump) return state.video.canvasPump
    const factory = window.PikPakPlayerCanvas && window.PikPakPlayerCanvas.create
    if (typeof factory !== 'function') return null
    state.video.canvasPump = factory({
      canvas: $('#videoCanvas'),
      player: videoPlayer,
      onBusy: showVideoBusy,
    })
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
    if (state.video.sharedFrameSupport != null) return state.video.sharedFrameSupport
    if (typeof SharedArrayBuffer !== 'function') {
      state.video.sharedFrameSupport = false
      return false
    }
    const probeBuffer = new SharedArrayBuffer(4)
    const probe = await withTimeout(
      invoke('player', 'probeSharedFrameBuffer', probeBuffer),
      1000,
      'shared frame probe timed out'
    )
    state.video.sharedFrameSupport = !!(probe && probe.ok && probe.value && probe.value.supported)
    return state.video.sharedFrameSupport
  }

  function clampVideoPosition(position) {
    const value = Number(position) || 0
    const duration = Math.max(0, state.video.duration || 0)
    return Math.max(0, Math.min(duration || value, value))
  }

  function setVideoSeek(position) {
    const pos = clampVideoPosition(position)
    const duration = Math.max(0, state.video.duration || 0)
    const pct = duration ? Math.min(100, (pos / duration) * 100) : 0
    const fill = $('#videoSeekFill')
    const knob = $('#videoSeekKnob')
    if (fill) fill.style.width = `${pct}%`
    if (knob) knob.style.left = `${pct}%`
    setText('#posText', fmtDur(pos))
    setText('#durText', fmtDur(duration))
  }

  function applyVideoSnapshot(snapshot) {
    if (!snapshot) return
    if (snapshot.current && snapshot.current.fileId && media && snapshot.current.fileId !== media.id) return
    state.video.duration = Number(snapshot.duration || state.video.duration || media.duration || 0)
    if (!state.video.seeking) state.video.position = Number(snapshot.position || 0)
    state.video.paused = !!snapshot.paused
    if (snapshot.volume != null) state.video.volume = Number(snapshot.volume)
    if (snapshot.speed != null) state.video.speed = Number(snapshot.speed)
    const play = $('#playBtn')
    const volume = $('#volumeRange')
    const speed = $('#speedBtn')
    if (play) play.textContent = state.video.paused ? '播放' : '暂停'
    if (volume) volume.value = state.video.volume
    if (speed) speed.textContent = `${state.video.speed}x`
    setVideoSeek(state.video.position)
    setStatus(`播放中 · ${fmtDur(state.video.duration)}`)
  }

  function scheduleVideoFrame() {
    if (state.video.framePending || !videoPlayer || videoPlayer.hidden) return
    state.video.framePending = true
    requestAnimationFrame(async () => {
      state.video.framePending = false
      if (!videoPlayer || videoPlayer.hidden) return
      const res = await invoke('player', 'renderFrame')
      if (res && res.ok) drawVideoFrame(res.value)
    })
  }

  async function startCurrentVideoUrl(keepPosition = 0) {
    const url = selectedVideoUrl()
    if (!url) throw new Error('未找到播放地址')
    if (state.video.stopPromise) await state.video.stopPromise.catch(() => {})
    const shouldRemainPaused = state.video.paused
    const meta = {
      fileId: media.id,
      title: media.name,
      duration: media.duration || 0,
      width: 960,
      height: 540,
      volume: state.video.volume,
      speed: state.video.speed,
    }
    let snapshot = null
    showVideoBusy(true)
    if (await canUseSharedFrameBuffer()) {
      const frameBuffer = new SharedArrayBuffer(meta.width * meta.height * 4)
      const sharedStart = await withTimeout(
        invoke('player', 'start', url, { ...meta, sharedFrames: true, frameBuffer }),
        3000,
        'shared frame start timed out'
      )
      if (sharedStart && sharedStart.ok) {
        snapshot = sharedStart.value
        if (!configureVideoCanvas({ ...(snapshot.renderer || {}), buffer: frameBuffer })) snapshot = null
      }
    }
    if (!snapshot) {
      snapshot = await checked(() => invoke('player', 'start', url, { ...meta, sharedFrames: false }))
      configureVideoCanvas(snapshot.renderer)
    }
    applyVideoSnapshot(snapshot)
    if (keepPosition > 0) {
      const seeked = await checked(() => invoke('player', 'seek', keepPosition))
      applyVideoSnapshot(seeked)
    }
    if (shouldRemainPaused) {
      const paused = await checked(() => invoke('player', 'setPaused', true))
      applyVideoSnapshot(paused)
    }
  }

  async function stopVideo() {
    if (!media || media.mediaType !== 'video') return
    const stop = invoke('player', 'stop')
    state.video.stopPromise = stop.finally(() => {
      if (state.video.stopPromise === stop) state.video.stopPromise = null
    })
    await state.video.stopPromise.catch(() => {})
  }

  async function toggleVideo() {
    try {
      const snapshot = await checked(() => invoke('player', 'setPaused', !state.video.paused))
      applyVideoSnapshot(snapshot)
    } catch (err) {
      showError(err && err.message ? err.message : String(err))
    }
  }

  async function seekVideoTo(position) {
    state.video.seeking = true
    state.video.position = clampVideoPosition(position)
    setVideoSeek(state.video.position)
    try {
      const snapshot = await checked(() => invoke('player', 'seek', state.video.position))
      applyVideoSnapshot(snapshot)
    } catch (err) {
      showError(err && err.message ? err.message : String(err))
    } finally {
      setTimeout(() => { state.video.seeking = false }, 350)
    }
  }

  function seekPositionFromClientX(clientX, wrap) {
    const duration = Math.max(0, state.video.duration || 0)
    if (!duration || !wrap) return 0
    const rect = wrap.getBoundingClientRect()
    const width = Math.max(1, rect.width)
    const x = Math.max(0, Math.min(width, clientX - rect.left))
    return clampVideoPosition(duration * x / width)
  }

  function activeSeekPositionFromPointer(event, wrap) {
    const drag = state.video.seekDrag
    if (drag && drag.fromKnob) {
      const rect = wrap.getBoundingClientRect()
      const width = Math.max(1, rect.width)
      return clampVideoPosition(drag.startPosition + ((event.clientX - drag.startX) / width) * state.video.duration)
    }
    return seekPositionFromClientX(event.clientX, wrap)
  }

  function beginVideoSeekPointer(event) {
    if (!state.video.controlsEnabled) return
    if (event.button != null && event.button !== 0) return
    const wrap = event.currentTarget
    if (!wrap || !Math.max(0, state.video.duration || 0)) return
    event.preventDefault()
    const fromKnob = !!(event.target && event.target.closest && event.target.closest('#videoSeekKnob'))
    const startPosition = fromKnob ? clampVideoPosition(state.video.position) : seekPositionFromClientX(event.clientX, wrap)
    state.video.seekDrag = { pointerId: event.pointerId, fromKnob, startX: event.clientX, startPosition }
    state.video.seeking = true
    state.video.position = startPosition
    if (typeof wrap.setPointerCapture === 'function' && event.pointerId != null) {
      try { wrap.setPointerCapture(event.pointerId) } catch {}
    }
    setVideoSeek(startPosition)
  }

  function moveVideoSeekPointer(event) {
    const drag = state.video.seekDrag
    if (!drag || (drag.pointerId != null && event.pointerId !== drag.pointerId)) return
    event.preventDefault()
    state.video.position = activeSeekPositionFromPointer(event, event.currentTarget)
    setVideoSeek(state.video.position)
  }

  function endVideoSeekPointer(event) {
    const wrap = event.currentTarget
    const drag = state.video.seekDrag
    if (!drag || (drag.pointerId != null && event.pointerId !== drag.pointerId)) return
    event.preventDefault()
    const position = activeSeekPositionFromPointer(event, wrap)
    const shouldCommit = !drag.fromKnob || Math.abs(event.clientX - drag.startX) > 2
    state.video.seekDrag = null
    if (wrap && typeof wrap.releasePointerCapture === 'function' && event.pointerId != null) {
      try { wrap.releasePointerCapture(event.pointerId) } catch {}
    }
    if (shouldCommit) seekVideoTo(position)
    else {
      state.video.seeking = false
      setVideoSeek(state.video.position)
    }
  }

  function cancelVideoSeekPointer(event) {
    const drag = state.video.seekDrag
    if (!drag || (drag.pointerId != null && event.pointerId !== drag.pointerId)) return
    state.video.seekDrag = null
    state.video.seeking = false
    setVideoSeek(state.video.position)
  }

  async function setVideoVolume(value) {
    state.video.volume = Math.max(0, Math.min(100, Math.round(Number(value) || 0)))
    try {
      const snapshot = await checked(() => invoke('player', 'setVolume', state.video.volume))
      applyVideoSnapshot(snapshot)
    } catch (err) {
      showError(err && err.message ? err.message : String(err))
    }
  }

  async function cycleVideoSpeed() {
    const speeds = [1, 1.25, 1.5, 2, 0.75]
    const index = speeds.indexOf(state.video.speed)
    state.video.speed = speeds[(index + 1) % speeds.length]
    try {
      const snapshot = await checked(() => invoke('player', 'setSpeed', state.video.speed))
      applyVideoSnapshot(snapshot)
    } catch (err) {
      showError(err && err.message ? err.message : String(err))
    }
  }

  async function setVideoQuality(key) {
    state.video.quality = key
    updateQualitySelect()
    setVideoControlsEnabled(false)
    try {
      await startCurrentVideoUrl(state.video.position)
      setVideoControlsEnabled(true)
    } catch (err) {
      showError(err && err.message ? err.message : String(err))
    } finally {
      showVideoBusy(false)
    }
  }

  function bindVideoControls() {
    const play = $('#playBtn')
    const seek = $('#videoSeek')
    const volume = $('#volumeRange')
    const speed = $('#speedBtn')
    const full = $('#fullBtn')
    if (play) play.onclick = toggleVideo
    if (seek) {
      seek.onpointerdown = beginVideoSeekPointer
      seek.onpointermove = moveVideoSeekPointer
      seek.onpointerup = endVideoSeekPointer
      seek.onpointercancel = cancelVideoSeekPointer
    }
    if (volume) volume.oninput = (event) => setVideoVolume(event.target.value)
    if (speed) speed.onclick = cycleVideoSpeed
    if (full) full.onclick = () => {
      if (!document.fullscreenElement && videoPlayer && videoPlayer.requestFullscreen) videoPlayer.requestFullscreen()
      else if (document.exitFullscreen) document.exitFullscreen()
    }
    if (qualitySelect) qualitySelect.onchange = () => setVideoQuality(qualitySelect.value)
  }

  function handlePlayerEvent(event) {
    if (!event || !media || media.mediaType !== 'video') return
    if (event.snapshot && event.snapshot.current && event.snapshot.current.fileId && event.snapshot.current.fileId !== media.id) return
    if (event.snapshot) applyVideoSnapshot(event.snapshot)
    if (event.type === 'frame-ready') scheduleVideoFrame()
    else if (event.type === 'error') {
      if (!state.video.refreshedOnError) {
        state.video.refreshedOnError = true
        checked(() => invoke('client', 'refreshMedias', media.id))
          .then((fresh) => {
            const options = videoOptionsFromMedia(fresh)
            if (options.length) {
              state.video.qualityOptions = options
              state.video.quality = options[0].key
              updateQualitySelect()
              return startCurrentVideoUrl(state.video.position)
            }
            throw new Error(event.message || '播放失败')
          })
          .catch((err) => showError(err && err.message ? err.message : String(err)))
      } else {
        showError(event.message || '播放失败')
      }
    } else if (event.type === 'eof') {
      state.video.paused = true
      const play = $('#playBtn')
      if (play) play.textContent = '播放'
    }
  }

  async function showImage() {
    $('#imageTools').hidden = false
    stage.classList.add('image-mode')
    bindImageTools()
    bindImageMouse()
    const loadId = state.loadId
    const url = await resolveImageUrl()
    if (!url) throw new Error('未获取到图片地址')
    image.onload = () => {
      if (loadId !== state.loadId) return
      $('#empty').hidden = true
      image.hidden = false
      applyImageTransform()
      setStatus(`图片已加载${image.naturalWidth ? ` · ${image.naturalWidth} x ${image.naturalHeight}` : ''}`)
    }
    image.onerror = () => {
      if (loadId === state.loadId) showError('图片加载失败')
    }
    image.src = url
  }

  async function showVideo() {
    $('#videoTools').hidden = false
    if (videoControls) videoControls.hidden = false
    setVideoControlsEnabled(false)
    bindVideoControls()
    if (!state.video.eventBound && window.pikpak && typeof window.pikpak.onPlayerEvent === 'function') {
      window.pikpak.onPlayerEvent(handlePlayerEvent)
      state.video.eventBound = true
    }
    const available = await checked(() => invoke('player', 'available'))
    if (!available) throw new Error('播放器不可用')
    const options = await resolveVideoOptions()
    if (!options.length) throw new Error('未获取到视频地址')
    state.video.qualityOptions = options
    state.video.quality = options[0].key
    updateQualitySelect()
    resetVideoCanvas()
    $('#empty').hidden = true
    if (videoPlayer) videoPlayer.hidden = false
    setVideoSeek(0)
    await startCurrentVideoUrl()
    setVideoControlsEnabled(true)
    showVideoBusy(false)
  }

  async function start() {
    if (!initializeGallery(initialPayload)) {
      setViewerMode(null)
      renderFilmstrip()
      updateGalleryButtons()
      showError('媒体参数无效')
      return
    }
    bindGalleryControls()
    await openGalleryIndex(state.index)
  }

  function bindGalleryControls() {
    const prev = $('#prevMediaBtn')
    const next = $('#nextMediaBtn')
    const thumbPrev = $('#thumbPrevBtn')
    const thumbNext = $('#thumbNextBtn')
    if (prev) prev.onclick = () => goMedia(-1)
    if (next) next.onclick = () => goMedia(1)
    if (thumbPrev) thumbPrev.onclick = () => goMedia(-1)
    if (thumbNext) thumbNext.onclick = () => goMedia(1)
  }

  window.addEventListener('keydown', (event) => {
    const inField = event.target && ['INPUT', 'SELECT', 'TEXTAREA'].includes(event.target.tagName)
    if (event.key === 'Escape') {
      window.close()
      return
    }
    if (media && media.mediaType === 'image') {
      if (event.key === 'ArrowLeft' && state.gallery.length > 1) { goMedia(-1); event.preventDefault(); return }
      if (event.key === 'ArrowRight' && state.gallery.length > 1) { goMedia(1); event.preventDefault(); return }
      if (event.key === '0') { state.fit = false; state.zoom = 1; applyImageTransform() }
      if (event.key === '+' || event.key === '=') { state.fit = false; state.zoom = Math.min(8, state.zoom * 1.25); applyImageTransform() }
      if (event.key === '-') { state.fit = false; state.zoom = Math.max(0.1, state.zoom / 1.25); applyImageTransform() }
    } else if (media && media.mediaType === 'video' && !inField) {
      if (event.key === ' ') { toggleVideo(); event.preventDefault() }
      else if (event.key === 'ArrowLeft') { seekVideoTo(Math.max(0, state.video.position - 10)); event.preventDefault() }
      else if (event.key === 'ArrowRight') { seekVideoTo(Math.min(state.video.duration || 0, state.video.position + 10)); event.preventDefault() }
      else if (event.key === 'f' || event.key === 'F') {
        const full = $('#fullBtn')
        if (full) full.click()
      }
    }
  })

  window.addEventListener('beforeunload', () => {
    if (media && media.mediaType === 'video') invoke('player', 'stop')
  })

  start()
})()
