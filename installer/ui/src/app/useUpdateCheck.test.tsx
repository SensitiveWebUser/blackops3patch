// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach } from 'bun:test'
import { act } from 'react'
import { useUpdateCheck } from './useUpdateCheck'
import en from '../i18n/en'
import { errorText, type AppInfo, type Prefs } from '../lib/ipc'
import { useDom, asFetch } from '../testing/dom'
import { fakeBackend, fails } from '../testing/fakeBackend'
import { INFO, PREFS } from '../testing/fixtures'
import { apiRelease, latestReply, reply } from '../testing/releases'

const { renderHook, settle } = useDom({ fakeTimers: true })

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

const launchHook = (prefs: Prefs, info = UPDATE_INFO) => renderHook(() => useUpdateCheck({ info, prefs: { ...PREFS, ...prefs }, fetchImpl }))

test('the launch check does not run while unanswered or off', async () => {
  for (const v of [null, false]) {
    const h = launchHook({ checkupdatesonlaunch: v })
    await settle()
    h.unmount()
  }
  expect(fetchCount).toBe(0)
})

test('the launch check runs once when on and a repo exists, and shows the tag', async () => {
  const h = launchHook({ checkupdatesonlaunch: true })
  await settle()
  h.rerender()
  await settle()
  h.rerender()
  await settle()
  expect(fetchCount).toBe(1)
  expect(h.result.current.status).toBe('available')
  expect(h.result.current.tag).toBe('v0.1.0')
})

test('the launch check never runs without a repo', async () => {
  launchHook({ checkupdatesonlaunch: true }, { ...UPDATE_INFO, update_repo: null })
  await settle()
  expect(fetchCount).toBe(0)
})

test('the launch check waits for app_info', async () => {
  let info: AppInfo | null = null
  const h = renderHook(() => useUpdateCheck({ info, prefs: { ...PREFS, checkupdatesonlaunch: true }, fetchImpl }))
  await settle()
  expect(fetchCount).toBe(0)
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
})

test('an error is one sentence through errorText', async () => {
  fetchImpl = counting(async () => reply({}, 429))
  const e = launchHook({ checkupdatesonlaunch: true })
  await settle()
  e.rerender()
  await settle()
  expect(e.result.current.status).toBe('error')
  expect(errorText(e.result.current.error)).toBe(en['error.UPDATE_RATE_LIMITED'])
})

test('Check now goes through checking to its result', async () => {
  const answer = Promise.withResolvers<unknown>()
  fetchImpl = counting(() => answer.promise)
  const h = launchHook({ checkupdatesonlaunch: false })
  expect(h.result.current.status).toBe('idle')
  let done: Promise<void> | undefined
  act(() => {
    done = h.result.current.check()
  })
  expect(h.result.current.status).toBe('checking')
  answer.resolve(latestReply('v0.1.0'))
  await act(() => done)
  expect(h.result.current.status).toBe('available')
})

test('a beta build hears of the next beta, and its release page opens by tag alone', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: () => null } })
  fetchImpl = counting(async () => reply([apiRelease({ tag: 'v0.1.0-beta.10' }), apiRelease({ tag: 'v0.1.0-beta.9' })]))
  const h = launchHook({ checkupdatesonlaunch: true }, { ...UPDATE_INFO, version: '0.1.0-beta.2' })
  await settle()
  expect(fetchCount).toBe(1)
  await act(async () => h.result.current.openRelease())
  expect(fake.callsOf('open_release_page')).toEqual([{ tag: 'v0.1.0-beta.10' }])
})

test('Open release page sends only the tag, never the response URL', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: () => null } })
  const h = launchHook({ checkupdatesonlaunch: true })
  await settle()
  await act(async () => h.result.current.openRelease())
  expect(fake.callsOf('open_release_page')).toEqual([{ tag: 'v0.1.0' }])
})

test('Open release page before a newer tag is known sends nothing', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: () => null } })
  const h = launchHook({ checkupdatesonlaunch: false })
  await act(async () => h.result.current.openRelease())
  expect(fake.callsOf('open_release_page')).toEqual([])
})

test('a refused release page keeps the found version and names the reason, until it opens', async () => {
  const fake = fakeBackend({ overrides: { open_release_page: fails('OPEN_FAILED') } })
  const h = launchHook({ checkupdatesonlaunch: true })
  await settle()
  await act(async () => h.result.current.openRelease())
  await settle()
  expect(h.result.current).toMatchObject({ status: 'available', tag: 'v0.1.0', error: 'OPEN_FAILED' })
  fake.on('open_release_page', () => null)
  await act(async () => h.result.current.openRelease())
  expect(h.result.current).toMatchObject({ status: 'available', tag: 'v0.1.0', error: undefined })
})
