'use strict'

;(function expose(root, factory) {
  const api = factory()
  if (typeof module !== 'undefined' && module.exports) module.exports = api
  if (root) root.PikPakTransferCenterState = api
})(typeof window !== 'undefined' ? window : globalThis, () => {
  const CLOUD_ACTIVE_PHASES = new Set([
    'PHASE_TYPE_UNKNOW',
    'PHASE_TYPE_PENDING',
    'PHASE_TYPE_RUNNING',
    'PHASE_TYPE_PAUSED',
  ])
  const LOCAL_UPLOAD_VISIBLE_STATES = new Set(['queued', 'running', 'paused', 'failed'])
  const LOCAL_UPLOAD_ACTIVE_STATES = new Set(['queued', 'running', 'paused'])
  const ROW_WINDOW = 100

  function classifyCloudTask(task) {
    const phase = String(task && task.phase || '').trim()
    if (phase === 'PHASE_TYPE_COMPLETE') return 'completed'
    if (phase === 'PHASE_TYPE_ERROR') return 'failed'
    if (CLOUD_ACTIVE_PHASES.has(phase) || !phase) return 'active'
    return 'active'
  }

  function validItem(item) {
    return !!item && typeof item === 'object' && String(item.id || '').trim().length > 0
  }

  function finiteNumber(value) {
    const number = Number(value)
    return Number.isFinite(number) && number > 0 ? number : 0
  }

  function completedCloudRow(task) {
    return { ...task, kind: 'cloud', source: '云下载', total: finiteNumber(task.size) }
  }

  function completedLocalRow(transfer) {
    return {
      ...transfer,
      kind: 'local',
      source: transfer.direction === 'up' ? '本地上传' : '本地下载',
      total: finiteNumber(transfer.total),
    }
  }

  function buildTransferCenterModel(tasks, transfers) {
    const cloud = []
    const cloudFailed = []
    const cloudCompleted = []
    for (const task of Array.isArray(tasks) ? tasks : []) {
      if (!validItem(task)) continue
      const group = classifyCloudTask(task)
      if (group === 'completed') cloudCompleted.push(completedCloudRow(task))
      else if (group === 'failed') cloudFailed.push(task)
      else cloud.push(task)
    }

    const upload = []
    const localCompleted = []
    let activeUploads = 0
    for (const transfer of Array.isArray(transfers) ? transfers : []) {
      if (!validItem(transfer)) continue
      const state = String(transfer.state || '')
      if (state === 'finished') {
        localCompleted.push(completedLocalRow(transfer))
        continue
      }
      if (transfer.direction !== 'up' || !LOCAL_UPLOAD_VISIBLE_STATES.has(state)) continue
      upload.push(transfer)
      if (LOCAL_UPLOAD_ACTIVE_STATES.has(state)) activeUploads += 1
    }

    const completed = [...cloudCompleted, ...localCompleted]
    return {
      cloud,
      cloudFailed,
      upload,
      completed,
      counts: {
        cloud: cloud.length,
        upload: activeUploads,
        completed: completed.length,
        chip: cloud.length + activeUploads,
        cloudFailed: cloudFailed.length,
      },
    }
  }

  function mergeActiveCloudSnapshot(currentTasks, activeTasks) {
    const current = (Array.isArray(currentTasks) ? currentTasks : []).filter(validItem)
    const incoming = []
    const incomingIds = new Set()
    for (const task of Array.isArray(activeTasks) ? activeTasks : []) {
      if (!validItem(task) || incomingIds.has(task.id)) continue
      incomingIds.add(task.id)
      incoming.push(task)
    }
    const previousLiveIds = current
      .filter((task) => classifyCloudTask(task) !== 'completed')
      .map((task) => task.id)
    const completed = current.filter((task) => (
      classifyCloudTask(task) === 'completed' && !incomingIds.has(task.id)
    ))
    return {
      tasks: [...incoming, ...completed],
      disappeared: previousLiveIds.some((id) => !incomingIds.has(id)),
    }
  }

  function normalizedRowLimit(limit) {
    const value = Math.floor(Number(limit) || ROW_WINDOW)
    return Math.max(ROW_WINDOW, value)
  }

  function visibleTransferRows(rows, limit = ROW_WINDOW) {
    const list = Array.isArray(rows) ? rows : []
    const visible = Math.min(list.length, normalizedRowLimit(limit))
    return {
      rows: list.slice(0, visible),
      total: list.length,
      visible,
      hasMore: visible < list.length,
    }
  }

  function nextTransferRowLimit(current, total) {
    const length = Math.max(0, Math.floor(Number(total) || 0))
    return Math.min(length, normalizedRowLimit(current) + ROW_WINDOW)
  }

  return {
    classifyCloudTask,
    buildTransferCenterModel,
    mergeActiveCloudSnapshot,
    visibleTransferRows,
    nextTransferRowLimit,
    ROW_WINDOW,
  }
})
