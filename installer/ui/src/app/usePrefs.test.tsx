// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import { usePrefs, type LoadedPrefs } from './usePrefs'
import type { Notify } from './useNotices'
import { msg } from '../i18n'
import { useDom } from '../testing/dom'
import { fakeBackend, fails } from '../testing/fakeBackend'
import { PREFS } from '../testing/fixtures'

const { renderHook, settle } = useDom({ fakeTimers: true })

test('setPref saves the whole object', async () => {
  const { prefSaves } = fakeBackend()
  const h = renderHook(() => usePrefs({ notify() {}, settled() {} }))
  await settle()
  act(() => h.result.current.setPref('theme', 'dark'))
  await settle()
  expect(prefSaves.at(-1)).toEqual({ ...PREFS, theme: 'dark' })
})

test('a preferences file that cannot be read or written never blocks the tool', async () => {
  const { on, prefSaves } = fakeBackend()
  on('load_prefs', fails('PREFS_DIR_UNAVAILABLE'))
  const lines: Parameters<Notify>[] = []
  const over: string[] = []
  const h = renderHook(() => usePrefs({ notify: (...args) => lines.push(args), settled: (topic) => over.push(topic) }))
  await settle()
  expect(h.result.current.ready).toBe(true)
  expect(h.result.current.prefs).toEqual(PREFS)
  expect(lines.splice(0)).toEqual([['error', msg('prefs.loadFailed'), { topic: 'prefs.load', error: 'PREFS_DIR_UNAVAILABLE' }]])
  act(() => h.result.current.setPref('autolaunchgame', true))
  await settle()
  act(() => h.result.current.setPref('theme', 'dark'))
  await settle()
  expect(h.result.current.prefs.autolaunchgame).toBe(true)
  expect(lines).toEqual([
    ['error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: 'PREFS_DIR_UNAVAILABLE' }],
    ['error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: 'PREFS_DIR_UNAVAILABLE' }],
  ])
  expect(over).toEqual([])
  expect(prefSaves).toEqual([])
  on('load_prefs', () => PREFS)
  act(() => h.result.current.setPref('theme', 'light'))
  await settle()
  expect(over).toEqual(['prefs.load', 'prefs.save'])
  on('save_prefs', fails('ACCESS_DENIED'))
  act(() => h.result.current.setPref('theme', 'dark'))
  await settle()
  expect(lines.at(-1)).toEqual(['error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: 'ACCESS_DENIED' }])
})

test('after a failed read, a change is put on top of what the file holds, never over it', async () => {
  const saved: LoadedPrefs = { locale: null, theme: 'dark', checkupdatesonlaunch: true, autolaunchgame: true }
  const { on, prefSaves, callsOf } = fakeBackend({ overrides: { load_prefs: fails('IO_OTHER:32') } })
  const h = renderHook(() => usePrefs({ notify() {}, settled() {} }))
  await settle()
  expect(h.result.current.unread).toBe(true)
  on('load_prefs', () => saved)
  act(() => {
    h.result.current.setPref('checkupdatesonlaunch', false)
    h.result.current.setPref('autolaunchgame', false)
  })
  await settle()
  const want = { ...saved, checkupdatesonlaunch: false, autolaunchgame: false }
  expect(prefSaves).toEqual([want, want])
  expect(h.result.current.prefs).toEqual(want)
  expect(callsOf('load_prefs')).toHaveLength(2)
})

test('saves go out one at a time, in order, and a failed one does not hold up the next', async () => {
  const waits: { resolve: (v: null) => void; reject: (e: string) => void }[] = []
  const { on, prefSaves } = fakeBackend()
  on(
    'save_prefs',
    () =>
      new Promise((resolve, reject) => {
        waits.push({ resolve, reject })
      }),
  )
  const h = renderHook(() => usePrefs({ notify() {}, settled() {} }))
  await settle()
  act(() => h.result.current.setPref('autolaunchgame', true))
  await settle()
  act(() => h.result.current.setPref('autolaunchgame', false))
  await settle()
  expect(prefSaves.map((p) => p.autolaunchgame)).toEqual([true])
  waits[0]!.reject('ACCESS_DENIED')
  await settle()
  expect(prefSaves.map((p) => p.autolaunchgame)).toEqual([true, false])
})
