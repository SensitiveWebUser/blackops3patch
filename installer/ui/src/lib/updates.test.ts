// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, jest } from 'bun:test'

import { UpdateCheckError, checkForUpdate } from './updates'
import { apiRelease, reply } from '../testing/releases'

async function rejects(p: () => Promise<unknown>, check: (err: UpdateCheckError) => boolean, label = '') {
  let err: UpdateCheckError | undefined
  try {
    await p()
  } catch (e) {
    err = e as UpdateCheckError
  }
  if (err === undefined) throw new Error(`expected a rejection ${label}`.trim())
  expect(check(err)).toBe(true)
}

const REPO = 'owner/repo'
const LATEST = 'https://api.github.com/repos/owner/repo/releases/latest'
const LIST = 'https://api.github.com/repos/owner/repo/releases?per_page=20'
const CURRENT = '0.0.1'

type FetchImpl = Parameters<typeof checkForUpdate>[0]['fetchImpl'] & {}
type Init = Parameters<FetchImpl>[1]

const answering =
  (body: unknown, status = 200): FetchImpl =>
  async () =>
    reply(body, status)
const check = (currentVersion: string, fetchImpl: FetchImpl) => checkForUpdate({ currentVersion, repo: REPO, fetchImpl })
const offered = async (version: string, list: unknown[]) => (await check(version, answering(list)))?.tag ?? null
const tags = (...list: string[]) => list.map((tag) => apiRelease({ tag }))

function hangingFetch(_url: string, init: Init) {
  return new Promise<never>((_resolve, reject) => {
    const fail = () => {
      const err = new Error('aborted')
      err.name = 'AbortError'
      reject(err)
    }
    if (init.signal!.aborted) fail()
    else init.signal!.addEventListener('abort', fail, { once: true })
  })
}

test('a stable build asks for the latest stable release, a beta build for the newest page of releases', async () => {
  const calls: { url: string; init: Init }[] = []
  const recording =
    (body: unknown): FetchImpl =>
    async (url, init) => {
      calls.push({ url, init })
      return reply(body)
    }
  expect(await check('1.5.0', recording(apiRelease({ tag: 'v1.6.0' })))).toEqual({ tag: 'v1.6.0' })
  expect(await check('1.5.0-beta.1', recording(tags('v1.6.0')))).toEqual({ tag: 'v1.6.0' })
  expect(calls.map((c) => c.url)).toEqual([LATEST, LIST])
  for (const { init } of calls) {
    expect(init.method).toBe('GET')
    expect(init.body).toBeUndefined()
    expect(init.headers).toEqual({
      'User-Agent': 'BlackOps3Patch-Installer',
      Accept: 'application/vnd.github+json',
      'X-GitHub-Api-Version': '2022-11-28',
    })
  }
})

test('the current release and an older one both report no update', async () => {
  expect(await check('1.5.0', answering(apiRelease({ tag: 'v1.5.0' })))).toBe(null)
  expect(await check('1.5.0', answering(apiRelease({ tag: 'v1.4.9' })))).toBe(null)
})

test('a stable build is never offered a pre-release or a draft, whichever sign of one the reply carries', async () => {
  for (const r of [{ tag: 'v2.0.0-beta.1' }, { tag: 'v2.0.0-beta.1', prerelease: false }, { tag: 'v2.0.0', prerelease: true }, { tag: 'v2.0.0', draft: true }])
    expect([r, await check('1.0.0', answering(apiRelease(r)))]).toEqual([r, null])
})

test('a beta build is offered the newest of the later betas and stable releases', async () => {
  expect(await offered('0.1.0-beta.2', tags('v0.1.0-beta.3'))).toBe('v0.1.0-beta.3')
  expect(await offered('0.1.0-beta.2', tags('v0.1.0-beta.9', 'v0.1.0-beta.10', 'v0.1.0-beta.2'))).toBe('v0.1.0-beta.10')
  expect(await offered('0.1.0-beta.2', tags('v0.1.0-beta.10', 'v0.1.0'))).toBe('v0.1.0')
  expect(await offered('0.1.0-beta.2', tags('v0.1.0', 'v0.2.0-beta.1'))).toBe('v0.2.0-beta.1')
})

test('a beta build is never offered its own version or an older one', async () => {
  expect(await offered('0.1.0-beta.10', tags('v0.1.0-beta.10', 'v0.1.0-beta.9', 'v0.0.9'))).toBe(null)
  expect(await offered('0.1.0-beta.10', [])).toBe(null)
})

test('drafts and entries that are not releases are skipped, not fatal', async () => {
  const junk = [null, 7, 'v9.9.9', [], {}, { tag_name: 42 }, { tag_name: '' }, apiRelease({ tag: 'v9.9.9', draft: true })]
  expect(await offered('0.1.0-beta.1', junk)).toBe(null)
  expect(await offered('0.1.0-beta.1', [...junk, ...tags('v0.1.0-beta.2')])).toBe('v0.1.0-beta.2')
})

test('only a whole vX.Y.Z or X.Y.Z-pre tag is offered', async () => {
  const malformed = [
    'nightly',
    'v',
    '9',
    'v9.9',
    'v9.9.9.9',
    'vv9.9.9',
    'v9.9.9beta',
    'v9.9.9-',
    'v9.9.9-beta..1',
    'v9.9.9-beta.01',
    'v09.9.9',
    'app-v9.9.9',
    'v9.9.9/../..',
    'v9.9.9?x=1',
    'v9.9.9 ',
    'v9.9.9\n',
    `v9.9.9-${'a'.repeat(64)}`,
    `v${'9'.repeat(70)}.0.0`,
  ]
  for (const tag of malformed) {
    expect([tag, await offered('0.1.0-beta.1', tags(tag))]).toEqual([tag, null])
    expect([tag, await check('0.1.0', answering(apiRelease({ tag, prerelease: false })))]).toEqual([tag, null])
  }
  expect(await offered('0.1.0-beta.1', tags(...malformed, '0.1.0-rc.1'))).toBe('0.1.0-rc.1')
})

test('no more entries are looked at than were asked for', async () => {
  const filler = tags(...Array.from({ length: 20 }, () => 'v0.0.1'))
  expect(await offered('0.1.0-beta.1', [...filler.slice(1), ...tags('v0.2.0')])).toBe('v0.2.0')
  expect(await offered('0.1.0-beta.1', [...filler, ...tags('v0.2.0')])).toBe(null)
})

test('a reply over the size limit is dropped while it arrives', async () => {
  let sent = 0
  let cancelled = false
  const endless: FetchImpl = async () =>
    new Response(
      new ReadableStream({
        pull(c) {
          sent += 1
          c.enqueue(new Uint8Array(256 * 1024).fill(32))
        },
        cancel() {
          cancelled = true
        },
      }),
    )
  await rejects(
    () => check(CURRENT, endless),
    (err) => err.code === 'UPDATE_MALFORMED',
  )
  expect(cancelled).toBe(true)
  expect(sent).toBeLessThan(12)
})

test('a full page of long release notes is within the size limit, and characters may split across chunks', async () => {
  const notes = 'é€😀'.repeat(5_000)
  const list = Array.from({ length: 20 }, (_, i) => apiRelease({ tag: `v0.1.0-beta.${i + 2}`, notes }))
  expect(await offered('0.1.0-beta.1', list)).toBe('v0.1.0-beta.21')

  const bytes = new TextEncoder().encode(JSON.stringify([apiRelease({ tag: 'v0.2.0', notes: 'é€😀' })]))
  const bytewise: FetchImpl = async () =>
    new Response(
      new ReadableStream({
        start(c) {
          for (const b of bytes) c.enqueue(Uint8Array.of(b))
          c.close()
        },
      }),
    )
  expect(await check('0.1.0-beta.1', bytewise)).toEqual({ tag: 'v0.2.0' })
})

test('a hung request gives up after the timeout, and says it was a timeout', async () => {
  const started = Date.now()
  await rejects(
    () => checkForUpdate({ currentVersion: CURRENT, repo: REPO, fetchImpl: hangingFetch, timeoutMs: 20 }),
    (err) => err instanceof UpdateCheckError && err.code === 'UPDATE_TIMEOUT',
  )
  expect(Date.now() - started < 5000).toBe(true)
})

test('a check without its own timeout gives up after ten seconds', async () => {
  const flush = async () => {
    for (let i = 0; i < 50; i += 1) await Promise.resolve()
  }
  jest.useFakeTimers()
  try {
    let code: string | null = null
    checkForUpdate({ currentVersion: CURRENT, repo: REPO, fetchImpl: hangingFetch }).catch((e: UpdateCheckError) => {
      code = e.code
    })
    jest.advanceTimersByTime(9_999)
    await flush()
    expect(code).toBe(null)
    jest.advanceTimersByTime(1)
    await flush()
    expect<string | null>(code).toBe('UPDATE_TIMEOUT')
  } finally {
    jest.useRealTimers()
  }
})

const stalledBody: FetchImpl = async () => new Response(new ReadableStream({}))

test('a body that stalls after the headers still times out', async () => {
  await rejects(
    () => checkForUpdate({ currentVersion: CURRENT, repo: REPO, fetchImpl: stalledBody, timeoutMs: 20 }),
    (err) => err.code === 'UPDATE_TIMEOUT',
  )
})

test('rate limiting gets its own code, because it is the failure people actually hit', async () => {
  for (const status of [403, 429]) {
    await rejects(
      () => check(CURRENT, answering({}, status)),
      (err) => err.code === 'UPDATE_RATE_LIMITED' && err.status === status,
    )
  }
})

test('any other HTTP failure carries its status', async () => {
  await rejects(
    () => check(CURRENT, answering({}, 500)),
    (err) => err.code === 'UPDATE_HTTP' && err.status === 500,
  )
})

test('a transport failure - which is what a CSP block looks like - is UPDATE_NETWORK', async () => {
  await rejects(
    () =>
      check(CURRENT, async () => {
        throw new TypeError('Load failed')
      }),
    (err) => err.code === 'UPDATE_NETWORK',
  )
})

test('a reply of the wrong shape is malformed, not "up to date"', async () => {
  for (const body of [{}, { tag_name: '' }, { tag_name: 42 }, null, 'v9.9.9', []]) {
    await rejects(
      () => check('1.0.0', answering(body)),
      (err) => err.code === 'UPDATE_MALFORMED',
      JSON.stringify(body),
    )
  }
  for (const body of [{}, null, 'v9.9.9', apiRelease({ tag: 'v9.9.9' })]) {
    await rejects(
      () => check('1.0.0-beta.1', answering(body)),
      (err) => err.code === 'UPDATE_MALFORMED',
      JSON.stringify(body),
    )
  }
})

test('unreadable JSON and a missing body are malformed too', async () => {
  for (const body of ['<html>', '', null]) {
    await rejects(
      () => check(CURRENT, async () => new Response(body)),
      (err) => err.code === 'UPDATE_MALFORMED',
      String(body),
    )
  }
})

test('an environment with no fetch fails as UPDATE_NETWORK, not as a bare TypeError', async () => {
  const realFetch = globalThis.fetch
  globalThis.fetch = undefined as unknown as typeof fetch
  try {
    await rejects(
      () => checkForUpdate({ currentVersion: CURRENT, repo: REPO, timeoutMs: 10 }),
      (err) => err instanceof UpdateCheckError && err.code === 'UPDATE_NETWORK',
    )
  } finally {
    globalThis.fetch = realFetch
  }
})
