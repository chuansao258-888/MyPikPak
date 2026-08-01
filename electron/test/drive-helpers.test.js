const test = require('node:test')
const assert = require('node:assert')
const h = require('../services/api/pikpak-helpers')

// Ported from tests/test_drive_list.cpp and tests/test_fileops_request.cpp
// (the pure build*/parse* shapes; the provider-search + HTTP-server upload
// cases belong to the orchestration client / Phase 3 transfers).

// ---- request shapes ----

test('list files request shape (decoded query values)', () => {
  const url = new URL(h.buildListFilesRequest('parentX', 'tokenY').url)
  assert.strictEqual(`${url.origin}${url.pathname}`, 'https://api-drive.mypikpak.com/drive/v1/files')
  const q = url.searchParams
  assert.strictEqual(q.get('limit'), '100')
  assert.strictEqual(q.get('thumbnail_size'), 'SIZE_LARGE')
  assert.strictEqual(q.get('with_audit'), 'true')
  assert.strictEqual(q.get('page_token'), 'tokenY')
  assert.strictEqual(q.get('parent_id'), 'parentX')
  const filters = q.get('filters')
  assert.ok(!filters.includes('parent_id'))
  assert.ok(filters.includes('"trashed":{"eq":false}'))
})

test('root list request omits parent filter', () => {
  const url = new URL(h.buildListFilesRequest('', '').url)
  const q = url.searchParams
  assert.ok(!q.has('page_token'))
  const filters = q.get('filters')
  assert.ok(!filters.includes('parent_id'))
  assert.ok(filters.includes('"phase":{"eq":"PHASE_TYPE_COMPLETE"'))
})

test('trash list request shape', () => {
  const url = new URL(h.buildListTrashRequest('trash-token').url)
  assert.strictEqual(`${url.origin}${url.pathname}`, 'https://api-drive.mypikpak.com/drive/v1/files')
  const filters = url.searchParams.get('filters')
  assert.ok(filters.includes('"trashed":{"eq":true}'))
  assert.ok(filters.includes('"phase":{"eq":"PHASE_TYPE_COMPLETE"'))
  assert.ok(!filters.includes('parent_id'))
})

test('task list / share list / share get request shapes', () => {
  const taskRequest = h.buildListTasksRequest(['PHASE_TYPE_RUNNING'], 'task-page')
  assert.strictEqual(new URL(taskRequest.url).pathname, '/drive/v1/tasks')
  const tlq = new URL(taskRequest.url).searchParams
  assert.strictEqual(tlq.get('type'), 'offline')
  assert.strictEqual(tlq.get('limit'), '100')
  assert.strictEqual(tlq.get('thumbnail_size'), 'SIZE_SMALL')
  assert.strictEqual(tlq.get('with'), 'reference_resource')
  assert.strictEqual(tlq.get('page_token'), 'task-page')
  assert.deepStrictEqual(JSON.parse(tlq.get('filters')), { phase: { in: 'PHASE_TYPE_RUNNING' } })

  assert.strictEqual(new URL(h.buildShareListRequest().url).pathname, '/drive/v1/share/list')
  const slq = new URL(h.buildShareListRequest('share-page').url).searchParams
  assert.strictEqual(slq.get('limit'), '100')
  assert.strictEqual(slq.get('thumbnail_size'), 'SIZE_SMALL')
  assert.strictEqual(slq.get('page_token'), 'share-page')
  assert.strictEqual(new URL(h.buildShareListRequest('', { legacy: true }).url).pathname, '/drive/v1/share')

  const sg = new URL(h.buildShareGetRequest('s1', '2468').url)
  assert.strictEqual(sg.pathname, '/drive/v1/share')
  assert.strictEqual(sg.searchParams.get('share_id'), 's1')
  assert.strictEqual(sg.searchParams.get('pass_code'), '2468')
})

test('download url + medias request shapes encode the file id', () => {
  const dl = new URL(h.buildDownloadUrlRequest('file id/1').url)
  assert.strictEqual(dl.pathname, '/drive/v1/files/file%20id%2F1')
  assert.strictEqual(dl.searchParams.get('_download'), '')

  const med = new URL(h.buildMediasRequest('file id/1').url)
  assert.strictEqual(med.pathname, '/drive/v1/files/file%20id%2F1/medias')
})

// ---- parsing ----

test('parseFileListResponse maps entries + next page token', () => {
  const raw = JSON.stringify({
    files: [
      { id: 'f1', parent_id: 'p', name: 'Folder', kind: 'drive#folder', mime_type: '', size: '0', created_time: '2026-06-20T10:30:00.000Z', modified_time: '2026-06-21T10:30:00.000Z', starred: false, thumbnail_link: 'https://thumb/f1' },
      { id: 'f2', parent_id: 'p', name: 'Movie', kind: 'drive#file', mime_type: 'video/mp4', size: 1048576, created_time: '1718954000', modified_time: '1718955000', starred: true, thumbnail_url: 'https://thumb/f2' },
      { id: 'f3', name: 'Malformed time', created_time: 'not-a-date' },
    ],
    next_page_token: 'next',
  })
  const r = h.parseFileListResponse(raw)
  assert.ok(r.ok, r.error)
  assert.strictEqual(r.files.length, 3)
  assert.strictEqual(r.files[0].id, 'f1')
  assert.strictEqual(r.files[0].parentId, 'p')
  assert.strictEqual(r.files[0].thumbnailUrl, 'https://thumb/f1')
  assert.ok(r.files[0].modified > 0)
  assert.ok(r.files[0].created > 0)
  assert.strictEqual(r.files[1].created, 1718954000)
  assert.strictEqual(r.files[1].size, 1048576)
  assert.strictEqual(r.files[1].starred, true)
  assert.strictEqual(r.files[2].created, 0)
  assert.strictEqual(r.nextPageToken, 'next')
})

test('parseFileListResponse rejects malformed JSON', () => {
  const r = h.parseFileListResponse('{')
  assert.ok(!r.ok)
  assert.strictEqual(r.files.length, 0)
  assert.ok(r.error)
})

test('parseFileUrlResponse: direct link, nested media, plain string', () => {
  assert.strictEqual(h.parseFileUrlResponse(JSON.stringify({ web_content_link: 'https://cdn.example/a.png' })).url, 'https://cdn.example/a.png')
  const nested = JSON.stringify({ data: { file: { medias: [{ link: { url: 'https://cdn.example/doc.pdf' } }] } } })
  assert.strictEqual(h.parseFileUrlResponse(nested).url, 'https://cdn.example/doc.pdf')
  assert.strictEqual(h.parseFileUrlResponse('https://cdn.example/plain.pdf').url, 'https://cdn.example/plain.pdf')
  const miss = h.parseFileUrlResponse(JSON.stringify({ file: { name: 'no url' } }))
  assert.ok(!miss.ok && miss.url === '')
})

test('parseMediasResponse ranks renditions and resolves preferredUrl', () => {
  const raw = JSON.stringify({
    data: {
      medias: [
        { category: 'live_transcoding', transcode: 'hls', quality: '720p', link: { url: 'https://cdn.example/720.m3u8' } },
        { category: 'live_transcoding', name: '1080p', link: { url: 'https://cdn.example/1080.m3u8' } },
        { category: 'original', transcode: 'none', quality: 'Original', link: { url: 'https://cdn.example/original.mp4' } },
      ],
    },
  })
  const r = h.parseMediasResponse(raw)
  assert.ok(r.ok, r.error)
  assert.strictEqual(r.originalUrl, 'https://cdn.example/original.mp4')
  assert.deepStrictEqual(r.renditions.map((x) => x.quality), ['Original', '1080p', '720p'])
  assert.strictEqual(h.mediasResultToVariantMap(r).preferredUrl, 'https://cdn.example/original.mp4')
})

test('parseMediasResponse live origin shape (single category_origin item)', () => {
  const raw = JSON.stringify({ medias: [{ category: 'category_origin', link: { url: 'https://dl.example/v1/signature/abc/src/dl-a10b-1.mypikpak.com/download/?fid=X&from=5', token: 'jwt', expire: '2026-06-23T12:35:23.85+08:00' } }] })
  const r = h.parseMediasResponse(raw)
  assert.ok(r.ok, r.error)
  assert.strictEqual(r.renditions.length, 1)
  assert.strictEqual(r.renditions[0].category, 'category_origin')
  assert.strictEqual(r.renditions[0].quality, 'Original')
  assert.ok(r.renditions[0].url.startsWith('https://dl.example/v1/signature/'))
})

test('parseTaskListResponse maps tasks and normalizes percent', () => {
  const raw = JSON.stringify({ tasks: [
    { id: 't1', source_url: 'https://secret.example/a', phase: 'PHASE_TYPE_RUNNING', progress: 50, reference_resource: { id: 'f1', name: 'Ubuntu', size: '1048576', mime_type: 'application/octet-stream' }, message: 'ok' },
    { task_id: 't2', file_name: 'Done', status: 'PHASE_TYPE_COMPLETE', percent: 1 },
    {
      task_id: 't3',
      name: 'https://secret.example/source',
      phase: 'https://phase.secret.example/source',
      message: 'access_token=super-secret-token',
      reference_resource: { mime_type: 'https://mime.secret.example/type' },
    },
  ], next_page_token: 'next' })
  const r = h.parseTaskListResponse(raw)
  assert.ok(r.ok, r.error)
  assert.strictEqual(r.tasks.length, 3)
  assert.strictEqual(r.tasks[0].id, 't1')
  assert.strictEqual(r.tasks[0].fileId, 'f1')
  assert.strictEqual(r.tasks[0].name, 'Ubuntu')
  assert.strictEqual(r.tasks[0].mimeType, 'application/octet-stream')
  assert.strictEqual(r.tasks[0].progress, 0.5)
  assert.strictEqual(r.tasks[0].size, 1048576)
  assert.strictEqual(r.tasks[1].id, 't2')
  assert.strictEqual(r.tasks[1].progress, 1.0)
  assert.strictEqual(r.tasks[2].name, '离线任务')
  assert.strictEqual(r.tasks[2].phase, '')
  assert.strictEqual(r.tasks[2].mimeType, '')
  assert.strictEqual(r.tasks[2].message, '')
  assert.strictEqual(r.nextPageToken, 'next')
  assert.doesNotMatch(JSON.stringify(r), /secret\.example|super-secret-token/)
})

test('parseShareCreateResponse and parseShareListResponse', () => {
  const create = JSON.stringify({ data: { share: { share_id: 's1', share_text: 'Holiday clips', share_url: 'https://mypikpak.com/s/s1', pass_code: '2468', expire_time: '2026-07-01T00:00:00.000Z', files: [{ id: 'f1' }, { id: 'f2' }] } } })
  const s = h.parseShareCreateResponse(create)
  assert.ok(s.ok, s.error)
  assert.strictEqual(s.id, 's1')
  assert.strictEqual(s.title, 'Holiday clips')
  assert.strictEqual(s.url, 'https://mypikpak.com/s/s1')
  assert.strictEqual(s.passCode, '2468')
  assert.strictEqual(s.fileCount, 2)
  assert.deepStrictEqual(s.fileIds, ['f1', 'f2'])

  const list = JSON.stringify({ data: { share_list: [
    { id: 's1', name: 'One', url: 'https://mypikpak.com/s/s1', file_count: '3' },
    { share_id: 's2', share_text: 'Two', shareUrl: 'https://mypikpak.com/s/s2', file_num: 1 },
  ], next_page_token: 'share-next' } })
  const l = h.parseShareListResponse(list)
  assert.ok(l.ok, l.error)
  assert.strictEqual(l.shares.length, 2)
  assert.strictEqual(l.shares[0].id, 's1')
  assert.strictEqual(l.shares[0].title, 'One')
  assert.strictEqual(l.shares[0].fileCount, 3)
  assert.strictEqual(l.shares[1].id, 's2')
  assert.strictEqual(l.shares[1].title, 'Two')
  assert.strictEqual(l.shares[1].fileCount, 1)
  assert.strictEqual(l.nextPageToken, 'share-next')
})

test('parseShareListResponse accepts the current top-level data array envelope', () => {
  const result = h.parseShareListResponse(JSON.stringify({
    data: [
      { share_id: 'current-1', title: 'Current', share_url: 'https://mypikpak.com/s/current-1', file_num: '2' },
    ],
    next_page_token: 'current-next',
  }))
  assert.ok(result.ok, result.error)
  assert.strictEqual(result.shares.length, 1)
  assert.strictEqual(result.shares[0].id, 'current-1')
  assert.strictEqual(result.shares[0].title, 'Current')
  assert.strictEqual(result.shares[0].fileCount, 2)
  assert.strictEqual(result.nextPageToken, 'current-next')
})

test('parseShareListResponse rejects malformed share rows and page tokens', () => {
  for (const raw of [
    JSON.stringify({ share_list: [null] }),
    JSON.stringify({ share_list: [], next_page_token: 42 }),
  ]) {
    const result = h.parseShareListResponse(raw)
    assert.strictEqual(result.ok, false)
    assert.deepStrictEqual(result.shares, [])
    assert.strictEqual(result.nextPageToken, '')
  }
})

test('extractShareIdFromLink / extractSharePassCodeFromLink', () => {
  const pathLink = 'https://mypikpak.com/s/share123?pass_code=2468'
  assert.strictEqual(h.extractShareIdFromLink(pathLink), 'share123')
  assert.strictEqual(h.extractSharePassCodeFromLink(pathLink), '2468')
  const queryLink = 'https://mypikpak.com/drive?share_id=abc_123&pwd=zz99'
  assert.strictEqual(h.extractShareIdFromLink(queryLink), 'abc_123')
  assert.strictEqual(h.extractSharePassCodeFromLink(queryLink), 'zz99')
  assert.strictEqual(h.extractShareIdFromLink('plain text'), '')
})

// ---- mutations ----

test('mkdir + rename requests', () => {
  const mk = h.buildMkdirRequest('New Folder', 'parentX')
  assert.strictEqual(mk.url, 'https://api-drive.mypikpak.com/drive/v1/files')
  assert.strictEqual(JSON.parse(mk.body).kind, 'drive#folder')

  const rn = h.buildRenameRequest('f1', 'Renamed')
  assert.strictEqual(rn.url, 'https://api-drive.mypikpak.com/drive/v1/files/f1')
  assert.strictEqual(rn.method, 'PATCH')
  assert.strictEqual(JSON.parse(rn.body).name, 'Renamed')
})

test('batchMove uses nested to.parent_id', () => {
  const mv = h.buildBatchMoveRequest(['a'], 'dest')
  assert.strictEqual(mv.url, 'https://api-drive.mypikpak.com/drive/v1/files:batchMove')
  assert.strictEqual(JSON.parse(mv.body).to.parent_id, 'dest')
})

test('star request uses ids body + colon path', () => {
  const st = h.buildStarRequest('a', true)
  assert.strictEqual(st.url, 'https://api-drive.mypikpak.com/drive/v1/files:star')
  assert.strictEqual(JSON.parse(st.body).ids[0], 'a')
})

test('list files request encodes the reviewed server sort options', () => {
  const url = new URL(h.buildListFilesRequest('parentX', 'tokenY', {
    sort: 'modifiedTime',
    sort_direction: 'desc',
  }).url)
  assert.strictEqual(url.searchParams.get('sort'), 'modifiedTime')
  assert.strictEqual(url.searchParams.get('sort_direction'), 'desc')
  assert.strictEqual(new URL(h.buildListFilesRequest('parentX', 'tokenY', {
    sort: 'modifiedTime',
    sort_direction: 'desc',
    signal: new AbortController().signal,
    expectedAuthEpoch: 4,
  }).url).searchParams.get('sort_direction'), 'desc')
})

test('list files request rejects unknown sort keys and directions', () => {
  for (const options of [
    { sort: 'unknown', sort_direction: 'asc' },
    { sort: 'name', sort_direction: 'sideways' },
    { sort: 'size', sort_direction: 0 },
  ]) {
    const url = new URL(h.buildListFilesRequest('', '', options).url)
    assert.ok(!url.searchParams.has('sort'))
    assert.ok(!url.searchParams.has('sort_direction'))
  }
})

test('server sort remains identical across the 100-item page boundary', () => {
  const first = new URL(h.buildListFilesRequest('parent', '', { sort: 'name', sort_direction: 'asc' }).url)
  const second = new URL(h.buildListFilesRequest('parent', 'page-2', { sort: 'name', sort_direction: 'asc' }).url)
  assert.strictEqual(first.searchParams.get('limit'), '100')
  assert.strictEqual(second.searchParams.get('limit'), '100')
  assert.strictEqual(first.searchParams.get('sort'), second.searchParams.get('sort'))
  assert.strictEqual(first.searchParams.get('sort_direction'), second.searchParams.get('sort_direction'))
  assert.strictEqual(second.searchParams.get('page_token'), 'page-2')
})

test('batch star request sends every id once', () => {
  const request = h.buildBatchStarRequest(['f1', 'f2'], true)
  assert.strictEqual(new URL(request.url).pathname, '/drive/v1/files:star')
  assert.deepStrictEqual(JSON.parse(request.body), { ids: ['f1', 'f2'] })
})

test('batchTrash ids array', () => {
  const tr = h.buildBatchTrashRequest(['a', 'b'])
  assert.strictEqual(tr.url, 'https://api-drive.mypikpak.com/drive/v1/files:batchTrash')
  assert.deepStrictEqual(JSON.parse(tr.body).ids, ['a', 'b'])
})

test('offline add request shape', () => {
  const oa = h.buildOfflineAddRequest('magnet:?xt=urn:btih:abc', 'parentX')
  assert.strictEqual(oa.url, 'https://api-drive.mypikpak.com/drive/v1/files')
  const body = JSON.parse(oa.body)
  assert.strictEqual(body.upload_type, 'UPLOAD_TYPE_URL')
  assert.strictEqual(body.parent_id, 'parentX')
  assert.ok(!Object.hasOwn(body, 'folder_type'))
  assert.deepStrictEqual(body.url, { url: 'magnet:?xt=urn:btih:abc' })
  assert.deepStrictEqual(body.params, { from: 'manual', with_thumbnail: 'true' })

  const root = JSON.parse(h.buildOfflineAddRequest('https://example.test/a').body)
  assert.strictEqual(root.folder_type, 'DOWNLOAD')
  assert.ok(!Object.hasOwn(root, 'parent_id'))
})

test('folder-create response parser accepts only a bounded file id', () => {
  assert.deepStrictEqual(h.parseCreateFolderResponse('{"file":{"id":" folder-1 "}}'), {
    ok: true,
    error: '',
    id: 'folder-1',
  })
  for (const raw of [
    'not-json',
    '{}',
    '{"file":null}',
    '{"file":{"id":""}}',
    '{"file":{"id":"bad\\u0000id"}}',
    JSON.stringify({ file: { id: 'x'.repeat(1025) } }),
  ]) {
    assert.deepStrictEqual(h.parseCreateFolderResponse(raw), {
      ok: false,
      error: 'mkdir_response_malformed',
      id: '',
    })
  }
})

test('task deletion preserves cloud files unless the caller opts in', () => {
  const del = h.buildDeleteTaskRequest(['task id/1', 'task-2'])
  assert.strictEqual(del.method, 'DELETE')
  const url = new URL(del.url)
  assert.strictEqual(url.pathname, '/drive/v1/tasks')
  assert.deepStrictEqual(url.searchParams.getAll('task_ids'), ['task id/1', 'task-2'])
  assert.strictEqual(url.searchParams.get('delete_files'), 'false')
})

test('omitting options produces a byte-identical request to the previous contract', () => {
  // delete_files lives in the query string, never in the body.
  const before = h.buildDeleteTaskRequest(['task-1'])
  assert.strictEqual(before.body, '')
  assert.strictEqual(
    before.url,
    h.buildDeleteTaskRequest(['task-1'], {}).url
  )
  assert.strictEqual(before.url, h.buildDeleteTaskRequest(['task-1'], { deleteFiles: false }).url)
})

test('only an explicit true opts into cloud file deletion', () => {
  const deleteFiles = (options) =>
    new URL(h.buildDeleteTaskRequest(['task-1'], options).url).searchParams.get('delete_files')
  assert.strictEqual(deleteFiles({ deleteFiles: true }), 'true')
  // Anything truthy-but-not-true must not widen the delete.
  assert.strictEqual(deleteFiles({ deleteFiles: 'true' }), 'false')
  assert.strictEqual(deleteFiles({ deleteFiles: 1 }), 'false')
  assert.strictEqual(deleteFiles({ deleteFiles: undefined }), 'false')
  assert.strictEqual(deleteFiles(undefined), 'false')
})

test('offline create response exposes only task and file identifiers', () => {
  const parsed = h.parseOfflineAddResponse(JSON.stringify({
    task: { id: 'task-1', source_url: 'https://secret.example/a' },
    file: { id: 'file-1', web_content_link: 'https://secret.example/b' },
  }))
  assert.deepStrictEqual(parsed, { ok: true, error: '', taskId: 'task-1', fileId: 'file-1' })
  assert.doesNotMatch(JSON.stringify(parsed), /secret\.example/)
  assert.deepStrictEqual(h.parseOfflineAddResponse('{}'), {
    ok: false,
    error: 'response missing task and file identifiers',
    taskId: '',
    fileId: '',
  })
})

test('share create + batchDelete + save mutations', () => {
  const cr = h.buildShareCreateRequest(['f1', 'f2'], '2468', 7)
  assert.strictEqual(cr.url, 'https://api-drive.mypikpak.com/drive/v1/share')
  const cb = JSON.parse(cr.body)
  assert.strictEqual(cb.share_to, 'publiclink')
  assert.strictEqual(cb.pass_code_option, 'REQUIRED')
  assert.strictEqual(cb.expiration_days, 7)
  assert.deepStrictEqual(cb.file_ids, ['f1', 'f2'])

  const bd = h.buildShareBatchDeleteRequest(['s1', 's2'])
  assert.strictEqual(bd.url, 'https://api-drive.mypikpak.com/drive/v1/share:batchDelete')
  assert.deepStrictEqual(JSON.parse(bd.body).ids, ['s1', 's2'])

  const sv = h.buildShareSaveRequest('share id', '2468', ['f1', 'f2'], 'dest')
  assert.strictEqual(sv.url, 'https://api-drive.mypikpak.com/drive/v1/share/restore')
  const sb = JSON.parse(sv.body)
  assert.strictEqual(sb.share_id, 'share id')
  assert.strictEqual(sb.parent_id, 'dest')
  assert.deepStrictEqual(sb.file_ids, ['f1', 'f2'])
})

test('about + vip request shapes and parsing', () => {
  assert.strictEqual(h.buildAboutRequest().url, 'https://api-drive.mypikpak.com/drive/v1/about')
  assert.strictEqual(h.buildVipRequest().url, 'https://api-drive.mypikpak.com/drive/v1/privilege/vip')
  assert.strictEqual(h.buildUserMeRequest().url, 'https://user.mypikpak.com/v1/user/me')
  const about = h.parseAboutResponse(JSON.stringify({ quota: { usage: '1024', limit: '4096' } }))
  assert.ok(about.ok)
  assert.strictEqual(about.used, 1024)
  assert.strictEqual(about.total, 4096)
  const vip = h.parseVipResponse(JSON.stringify({ data: { status: 'ok', type: 'platinum', expire: '2026-12-31T00:00:00Z' } }))
  assert.ok(vip.ok)
  assert.strictEqual(vip.active, true)
  assert.strictEqual(vip.expiresAt, '2026-12-31T00:00:00Z')
  const me = h.parseUserMeResponse(JSON.stringify({ sub: 'u1', name: 'Sample User', email: 'sample.user@example.com', picture: 'https://avatar.example/u1.png' }))
  assert.ok(me.ok)
  assert.strictEqual(me.id, 'u1')
  assert.strictEqual(me.name, 'Sample User')
  assert.strictEqual(me.email, 'sample.user@example.com')
  assert.strictEqual(me.avatarUrl, 'https://avatar.example/u1.png')
})
