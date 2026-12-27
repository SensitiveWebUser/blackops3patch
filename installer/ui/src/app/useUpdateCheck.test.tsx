// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach, jest } from 'bun:test'
import { act } from 'react'
import { useUpdateCheck } from './useUpdateCheck'
import { t } from '../i18n'
import en from '../i18n/en'
import { errorText, type AppInfo, type Prefs } from '../lib/ipc'
import { useDom, logRecorder, asFetch, nth } from '../testing/dom'
import { fakeBackend } from '../testing/fakeBackend'
import { INFO, PREFS } from '../testing/fixtures'
import { apiRelease, latestReply, reply } from '../testing/releases'

const { renderHook, settle } = useDom({ fakeTimers: true })

const { lines, log } = logRecorder()
beforeEach(() => {
  lines.length = 0
})

test('a newer release logs it and reports the tag as seen', async () => {
  const onSeen = jest.fn()
  const fetchImpl = asFetch(async () => latestReply('v1.0.0'))
  const h = renderHook(() => useUpdateCheck({ info: { ...INFO, update_repo: 'acme/proj' }, log, onSeen, fetchImpl }))
  await act(() => h.result.current.check())
  expect(onSeen).toHaveBeenCalledWith('v1.0.0')
  expect(lines).toEqual([{ text: t('update.available', { tag: 'v1.0.0' }), tone: 'success' }])
})

test('no update repo logs UPDATE_NOT_CONFIGURED as information, not as a failure', async () => {
  const h = renderHook(() => useUpdateCheck({ info: INFO, log, onSeen: () => {} }))
  await act(() => h.result.current.check())
  expect(lines).toEqual([{ text: t('error.UPDATE_NOT_CONFIGURED'), tone: 'info' }])
})

test("a failed check logs the code's sentence as an error", async () => {
  const fetchImpl = asFetch(async () => reply({}, 502))
  const h = renderHook(() => useUpdateCheck({ info: { ...INFO, update_repo: 'acme/proj' }, log, onSeen: () => {}, fetchImpl }))
  await act(() => h.result.current.check())
  expect(lines.at(-1)).toMatchObject({ text: t('update.failed', { reason: t('error.UPDATE_HTTP', { detail: 502 }) }), tone: 'error' })
})

const UPDATE_INFO: AppInfo = { ...INFO, version: '0.0.1', update_repo: 'o/n' }
let fetchCount = 0
let fetchImpl: typeof fetch
type Answer = () => Promise<unknown>
const counting = (answer: Answer) =>
  asFetch(() => {
    fetchCount += 1
    return answer()
  })
const release = (tag: string) => counting(async () => reply({ ...apiRelease({ tag }), html_url: 'https://evil.invalid/' }))
beforeEach(() => {
  fetchCount = 0
  fetchImpl = release('v0.1.0')
})

const launchHook = (prefs: Prefs, info = UPDATE_INFO, onSeen: (tag: string) => void = () => {}) =>
  renderHook(() => useUpdateCheck({ info, log, prefs: { ...PREFS, ...prefs }, onSeen, fetchImpl }))
const errorLines = () => lines.filter((l) => l.tone === 'error')

test('the launch check does not run while unanswered or off', async () => {
  for (const v of [null, false]) {
    const h = launchHook({ checkupdatesonlaunch: v })
    await settle()
    h.unmount()
  }
  expect(fetchCount).toBe(0)
  expect(lines).toEqual([])
})

test('the launch check runs once when on and a repo exists, and shows the tag', async () => {
  const onSeen = jest.fn()
  const h = launchHook({ checkupdatesonlaunch: true }, UPDATE_INFO, onSeen)
  await settle()
  h.rerender()
  await settle()
  h.rerender()
  await settle()
  expect(fetchCount).toBe(1)
  expect(h.result.current.status).toBe('available')
  expect(h.result.current.tag).toBe('v0.1.0')
  expect(onSeen).toHaveBeenCalledWith('v0.1.0')
  expect(lines).toEqual([{ text: 'Version v0.1.0 is available.', tone: 'success' }])
})

test('the launch check never runs without a repo', async () => {
  launchHook({ checkupdatesonlaunch: true }, { ...UPDATE_INFO, update_repo: null })
  await settle()
  expect(fetchCount).toBe(0)
  expect(lines).toEqual([])
})

test('the launch check waits for app_info instead of reporting it unconfigured', async () => {
  let info: AppInfo | null = null
  const h = renderHook(() => useUpdateCheck({ info, log, prefs: { ...PREFS, checkupdatesonlaunch: true }, onSeen: () => {}, fetchImpl }))
  await settle()
  expect(fetchCount).toBe(0)
  expect(lines).toEqual([])
  info = UPDATE_INFO
  h.rerender()
  await settle()
  expect(fetchCount).toBe(1)
  expect(h.result.current.status).toBe('available')
})

test('a release no newer than this build is current', async () => {
  fetchImpl = release('v0.0.1')
  const h = launchHook({ checkupdatesonlaunch: true })
  await settle()
  expect(h.result.current.status).toBe('current')
  expect(h.result.current.tag).toBe(null)
  expect(lines.map((l) => l.text)).toEqual([t('update.upToDate', { version: '0.0.1' })])
})

test('a tag the user has already been shown is not announced as news again on launch', async () => {
  const h = launchHook({ checkupdatesonlaunch: true, lastseentag: 'v0.1.0' })
  await settle()
  expect(h.result.current.status).toBe('available')
  expect(lines).toEqual([{ text: 'Version v0.1.0 is available.', tone: 'info' }])
})

test('Check now announces a tag the user has already been shown', async () => {
  const h = launchHook({ checkupdatesonlaunch: false, lastseentag: 'v0.1.0' })
  await act(() => h.result.current.check())
  expect(lines).toEqual([{ text: 'Version v0.1.0 is available.', tone: 'success' }])
})

test('an error is one sentence through errorText, logged once', async () => {
  fetchImpl = counting(async () => reply({}, 429))
  const e = launchHook({ checkupdatesonlaunch: true })
  await settle()
  e.rerender()
  await settle()
  expect(e.result.current.status).toBe('error')
  expect(errorText(e.result.current.error)).toBe(en['error.UPDATE_RATE_LIMITED'])
  expect(errorLines()).toHaveLength(1)
  expect(nth(errorLines(), 0).text).toContain(en['error.UPDATE_RATE_LIMITED'])
})

test('Check now goes through checking to its result', async () => {
  let answer = (_: unknown) => {}
  fetchImpl = counting(
    () =>
      new Promise((resolve) => {
        answer = resolve
      }),
  )
  const h = launchHook({ checkupdatesonlaunch: false })
  expect(h.result.current.status).toBe('idle')
  let done: Promise<void> | undefined
  act(() => {
    done = h.result.current.check()
  })
  expect(h.result.current.status).toBe('checking')
  answer(latestReply('v0.1.0'))
  await act(() => done)
  expect(h.result.current.status).toBe('available')
})

test('a beta build hears of the next beta, and its release page opens by tag alone', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: () => null } })
  fetchImpl = counting(async () => reply([apiRelease({ tag: 'v0.1.0-beta.10' }), apiRelease({ tag: 'v0.1.0-beta.9' })]))
  const h = launchHook({ checkupdatesonlaunch: true }, { ...UPDATE_INFO, version: '0.1.0-beta.2' })
  await settle()
  expect(fetchCount).toBe(1)
  expect(lines.map((l) => l.text)).toEqual(['Version v0.1.0-beta.10 is available.'])
  await act(h.result.current.openRelease)
  expect(fake.callsOf('open_release_page')).toEqual([{ tag: 'v0.1.0-beta.10' }])
})

test('Open release page sends only the tag, never the response URL', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: () => null } })
  const h = launchHook({ checkupdatesonlaunch: true })
  await settle()
  await act(h.result.current.openRelease)
  expect(fake.callsOf('open_release_page')).toEqual([{ tag: 'v0.1.0' }])
})

test('Open release page before a newer tag is known sends nothing', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: () => null } })
  const h = launchHook({ checkupdatesonlaunch: false })
  await act(h.result.current.openRelease)
  expect(fake.callsOf('open_release_page')).toEqual([])
})

test('a refused release page is one error line naming the reason', async () => {
  fakeBackend({
    overrides: {
      open_release_page: () => {
        throw 'OPEN_FAILED'
      },
    },
  })
  const h = launchHook({ checkupdatesonlaunch: true })
  await settle()
  await act(h.result.current.openRelease)
  expect(errorLines()).toHaveLength(1)
  expect(nth(errorLines(), 0).text).toContain(en['error.OPEN_FAILED'])
})
