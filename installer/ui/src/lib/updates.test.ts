// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, jest } from 'bun:test'

import { UpdateCheckError, checkForUpdate, compareVersions, isNewerThan, isUnseen, isValidRepo, parseVersion, releaseUrlFor } from './updates'
import { apiRelease, reply } from '../testing/releases'

async function rejects(p: Promise<unknown> | (() => Promise<unknown>), check: (err: UpdateCheckError) => boolean, label = '') {
  let err: UpdateCheckError | undefined
  try {
    await (typeof p === 'function' ? p() : p)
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

test('the tag shapes a release may carry are one release', () => {
  expect(isNewerThan('1.05.0', '1.05')).toBe(false)
  expect(isNewerThan('v1.05', '1.05')).toBe(false)
  expect(isNewerThan('1.05', 'v1.05.0')).toBe(false)
  expect(isNewerThan('v1.05.0', '1.05')).toBe(false)
  expect(isNewerThan('1.5', '1.05')).toBe(false)
  expect(isNewerThan('1.0.0.0', '1')).toBe(false)
})

test('strictly newer is the only thing that reports an update', () => {
  expect(isNewerThan('1.06', '1.05')).toBe(true)
  expect(isNewerThan('v1.5.1', '1.5.0')).toBe(true)
  expect(isNewerThan('2.0', '1.99')).toBe(true)
  expect(isNewerThan('1.05.1', '1.05')).toBe(true)
  expect(isNewerThan('10.0', '9.99')).toBe(true)
})

test('an older tag is never an update', () => {
  expect(isNewerThan('1.04', '1.05')).toBe(false)
  expect(isNewerThan('1.5.0', '1.5.1')).toBe(false)
  expect(isNewerThan('0.99', '1.00')).toBe(false)
  expect(isNewerThan('9.99', '10.0')).toBe(false)
})

test('an unparseable version reports nothing rather than crying wolf', () => {
  expect(isNewerThan('nightly', '1.05')).toBe(null)
  expect(isNewerThan('1.05', '')).toBe(null)
  expect(isNewerThan('', '1.05')).toBe(null)
  expect(isNewerThan('v', '1.05')).toBe(null)
  expect(isNewerThan('latest', 'latest')).toBe(null)
  expect(isNewerThan(undefined, '1.05')).toBe(null)
  expect(isNewerThan(null, '1.05')).toBe(null)
  expect(isNewerThan(1.05, '1.05')).toBe(null)
  expect(isNewerThan({ tag_name: '1.06' }, '1.05')).toBe(null)
})

test('scanning stops at the first non-numeric component', () => {
  expect(parseVersion('1.05.0-beta')).toEqual([1n, 5n, 0n])
  expect(isNewerThan('1.05.0-beta', '1.05')).toBe(false)
  expect(isNewerThan('1.05', '1.05.0-beta')).toBe(true)
  expect(isNewerThan('1.06-beta', '1.05')).toBe(true)

  expect(parseVersion('1.05rc1')).toEqual([1n])
  expect(isNewerThan('1.05rc1', '1.05')).toBe(false)
})

test('a component longer than u64 or Number can hold still compares exactly', () => {
  expect(isNewerThan('1.99999999999999999999', '1.5')).toBe(true)
  expect(isNewerThan('1.5', '1.99999999999999999999')).toBe(false)
  expect(isNewerThan('1.9007199254740993', '1.9007199254740992')).toBe(true)
})

test('nothing is newer than itself, including the version this build ships', () => {
  expect(isNewerThan(CURRENT, CURRENT)).toBe(false)
  for (const tag of ['1.05', 'v1.05', '1.05.0', '0.0.1', '12.34.56']) {
    expect([tag, isNewerThan(tag, tag)]).toEqual([tag, false])
  }
})

test('comparison is antisymmetric and transitive across the tag shapes in play', () => {
  const ordered = ['0.0.1', 'v0.0.2', '0.1', '0.1.1', '1', '1.04', '1.05', 'v1.05.1', '1.06', '2.0.0']
  for (let i = 0; i < ordered.length; i++) {
    for (let j = 0; j < ordered.length; j++) {
      const a = ordered[i]
      const b = ordered[j]
      const expected = i === j ? 0 : i > j ? 1 : -1
      expect([`${a} vs ${b}`, compareVersions(a, b)]).toEqual([`${a} vs ${b}`, expected])
      expect([`${a} newer than ${b}`, isNewerThan(a, b)]).toEqual([`${a} newer than ${b}`, expected > 0])
    }
  }
})

test('compareVersions is null-propagating rather than guessing an order', () => {
  expect(compareVersions('nightly', 'nightly')).toBe(null)
  expect(compareVersions('1.05', 'nightly')).toBe(null)
})

test('a tag with no last-seen value has not been seen', () => {
  expect(isUnseen('1.06', '')).toBe(true)
  expect(isUnseen('1.06', '   ')).toBe(true)
  expect(isUnseen('1.06', undefined)).toBe(true)
})

test('the same release re-tagged in the release feed does not nag a second time', () => {
  expect(isUnseen('v1.06', '1.06')).toBe(false)
  expect(isUnseen('1.06.0', '1.06')).toBe(false)
  expect(isUnseen('1.07', '1.06')).toBe(true)
})

test('an exotic tag falls back to an exact string match, so it still announces once', () => {
  expect(isUnseen('nightly', 'nightly')).toBe(false)
  expect(isUnseen('nightly-2', 'nightly')).toBe(true)
})

type FetchImpl = NonNullable<Parameters<typeof checkForUpdate>[0]>['fetchImpl'] & {}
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

test('the release URL is built from an owner/name repository and nothing else', () => {
  expect(releaseUrlFor(REPO, false)).toBe(LATEST)
  expect(releaseUrlFor(REPO, true)).toBe(LIST)
  expect(releaseUrlFor('Some-Org/some.repo_name', false)).toBe('https://api.github.com/repos/Some-Org/some.repo_name/releases/latest')
  for (const bad of [undefined, null, '', '/', 'a/', '/b', 'a/b/c', 'a b/c', 'a/b?x=1', 'a/b#f', '../x', 'a/..', 'a/.', 'https://x/y', 'a\\b', 'a/b\n', 42]) {
    expect([JSON.stringify(bad), isValidRepo(bad)]).toEqual([JSON.stringify(bad), false])
    for (const betas of [false, true]) expect([JSON.stringify(bad), releaseUrlFor(bad, betas)]).toEqual([JSON.stringify(bad), null])
  }
})

test('without a repository or a current version the check refuses before any request', async () => {
  let fetched = 0
  const fetchImpl: FetchImpl = async () => {
    fetched += 1
    return reply(apiRelease({ tag: 'v9.9.9' }))
  }
  for (const opts of [{ currentVersion: CURRENT }, { currentVersion: '0.1.0-beta.1', repo: '' }, { repo: REPO }, { repo: 'not a repo', currentVersion: CURRENT }, {}]) {
    await rejects(
      () => checkForUpdate({ ...opts, fetchImpl }),
      (err) => err instanceof UpdateCheckError && err.code === 'UPDATE_NOT_CONFIGURED',
      JSON.stringify(opts),
    )
  }
  expect(fetched).toBe(0)
})

test('build metadata never makes a version newer, and a numeric pre-release is still a pre-release', () => {
  expect(isNewerThan('1.0.0+5', '1.0.0')).toBe(false)
  expect(isNewerThan('1.0.0', '1.0.0+5')).toBe(false)
  expect(isNewerThan('1.0.0-1', '1.0.0')).toBe(false)
  expect(isNewerThan('1.0.0', '1.0.0-1')).toBe(true)
})

test('pre-releases follow the precedence example of the SemVer specification', () => {
  const ordered = ['1.0.0-alpha', '1.0.0-alpha.1', '1.0.0-alpha.beta', '1.0.0-beta', '1.0.0-beta.2', '1.0.0-beta.11', '1.0.0-rc.1', '1.0.0']
  ordered.forEach((a, i) =>
    ordered.forEach((b, j) => {
      expect([a, b, compareVersions(a, b)]).toEqual([a, b, i === j ? 0 : i > j ? 1 : -1])
    }),
  )
})

test('a pre-release is older than its release, and pre-release identifiers compare numerically', () => {
  expect(isNewerThan('0.0.2', '0.0.2-beta.1')).toBe(true)
  expect(isNewerThan('0.0.2-beta.1', '0.0.2')).toBe(false)
  expect(isNewerThan('0.0.2-beta.2', '0.0.2-beta.1')).toBe(true)
  expect(isNewerThan('0.0.2-beta.1', '0.0.2-beta.2')).toBe(false)
  expect(isNewerThan('0.0.2-beta.10', '0.0.2-beta.9')).toBe(true)
  expect(isNewerThan('0.0.2-beta.1', '0.0.2-beta.1')).toBe(false)
  expect(isNewerThan('0.0.2-beta.1', '0.0.1')).toBe(true)
  expect(isNewerThan('0.0.1', '0.0.2-beta.1')).toBe(false)
  expect(isNewerThan('0.0.2-beta.1+build5', '0.0.2-beta.1')).toBe(false)
  expect(isNewerThan('0.0.2-rc.1', '0.0.2-beta.9')).toBe(true)
})
