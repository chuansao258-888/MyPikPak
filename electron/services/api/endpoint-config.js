'use strict'

// Port of src/api/EndpointConfig.cpp. Pure endpoint metadata: hosts, pinned
// IPs, backup-domain rotation order, CDN shards. No behavior — just data.

const BACKUP_DOMAINS = ['mypikpak.com', 'mypikpak.net', 'pickpackapp.com']

const IP_TABLE = {
  'user.mypikpak.com': ['43.160.170.231', '43.160.163.241'],
  'api-drive.mypikpak.com': ['43.160.168.77', '43.160.172.63'],
}

const CDN_SHARDS = ['dl-a10b-0859', 'dl-a10b-0860', 'dl-z01a-0026', 'dl-z01a-0027']

function userHost() {
  return 'user.mypikpak.com'
}

function driveHost() {
  return 'api-drive.mypikpak.com'
}

function backupDomains() {
  return BACKUP_DOMAINS
}

function ipTable() {
  return IP_TABLE
}

function pinnedIps(host) {
  return IP_TABLE[host] || []
}

function cdnShards() {
  return CDN_SHARDS
}

module.exports = {
  userHost,
  driveHost,
  backupDomains,
  ipTable,
  pinnedIps,
  cdnShards,
}
