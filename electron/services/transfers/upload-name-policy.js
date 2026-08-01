'use strict'

const path = require('node:path')

function splitName(name) {
  const value = String(name || '').trim() || 'upload'
  const ext = path.extname(value)
  return { stem: ext ? value.slice(0, -ext.length) : value, ext }
}

function chooseRemoteName(name, existingNames, decision = 'keepBoth') {
  const original = String(name || '').trim() || 'upload'
  const names = new Set(Array.from(existingNames || [], value => String(value || '').toLowerCase()))
  if (!names.has(original.toLowerCase())) return { action: 'upload', remoteName: original }
  if (decision === 'skip') return { action: 'skip', remoteName: '' }
  if (decision === 'cancel') {
    const error = new Error('upload canceled by name conflict')
    error.code = 'upload_name_conflict_canceled'
    throw error
  }
  const { stem, ext } = splitName(original)
  let index = 1
  let candidate = `${stem} (${index})${ext}`
  while (names.has(candidate.toLowerCase())) candidate = `${stem} (${++index})${ext}`
  return { action: 'upload', remoteName: candidate }
}

module.exports = { chooseRemoteName }
