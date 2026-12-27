// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import { usePrefs } from './usePrefs'
import type { Log } from './useActivityLog'
import { msg } from '../i18n'
import { useDom } from '../testing/dom'
import { fakeBackend } from '../testing/fakeBackend'
import { PREFS } from '../testing/fixtures'

const { renderHook, settle } = useDom({ fakeTimers: true })

test('setPref saves the whole object', async () => {
  const { prefSaves } = fakeBackend()
  const h = renderHook(() => usePrefs({ log() {} }))
  await settle()
  act(() => h.result.current.setPref('theme', 'dark'))
  await settle()
  expect(prefSaves.at(-1)).toEqual({ ...PREFS, theme: 'dark' })
})

test('setPref before load_prefs resolves is kept on top of the file, not saved over it', async () => {
  let release = () => {}
  const { on, prefSaves } = fakeBackend()
  on(
    'load_prefs',
    () =>
      new Promise((r) => {
        release = () => r({ ...PREFS, theme: 'dark' })
      }),
  )
  const h = renderHook(() => usePrefs({ log() {} }))
  act(() => h.result.current.setPref('autolaunchgame', true))
  await settle()
  expect(prefSaves).toEqual([])
  release()
  await settle()
  expect(prefSaves).toEqual([{ ...PREFS, theme: 'dark', autolaunchgame: true }])
  expect(h.result.current.prefs).toEqual({ ...PREFS, theme: 'dark', autolaunchgame: true })
})

test('a preferences file that cannot be read or written never blocks the tool', async () => {
  const { on } = fakeBackend()
  on('load_prefs', () => {
    throw 'PREFS_DIR_UNAVAILABLE'
  })
  on('save_prefs', () => {
    throw 'ACCESS_DENIED'
  })
  const entries: Parameters<Log>[] = []
  const h = renderHook(() => usePrefs({ log: (m, o) => entries.push([m, o]) }))
  await settle()
  expect(h.result.current.ready).toBe(true)
  expect(h.result.current.prefs).toEqual(PREFS)
  expect(entries).toEqual([[msg('prefs.loadFailed'), { tone: 'error', error: 'PREFS_DIR_UNAVAILABLE' }]])
  act(() => h.result.current.setPref('autolaunchgame', true))
  await settle()
  act(() => h.result.current.setPref('theme', 'dark'))
  await settle()
  expect(h.result.current.prefs.autolaunchgame).toBe(true)
  expect(entries.filter(([, o]) => o?.error === 'ACCESS_DENIED').length).toBe(1)
  expect(entries.at(-1)).toEqual([msg('prefs.saveFailed'), { tone: 'error', error: 'ACCESS_DENIED' }])
})

test('a save that succeeds re-arms the failure line', async () => {
  const { on } = fakeBackend()
  on('save_prefs', () => {
    throw 'ACCESS_DENIED'
  })
  const entries: Parameters<Log>[] = []
  const h = renderHook(() => usePrefs({ log: (m, o) => entries.push([m, o]) }))
  await settle()
  act(() => h.result.current.setPref('theme', 'dark'))
  await settle()
  on('save_prefs', () => null)
  act(() => h.result.current.setPref('theme', 'light'))
  await settle()
  on('save_prefs', () => {
    throw 'ACCESS_DENIED'
  })
  act(() => h.result.current.setPref('theme', 'system'))
  await settle()
  expect(entries.filter(([, o]) => o?.error === 'ACCESS_DENIED').length).toBe(2)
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
  const h = renderHook(() => usePrefs({ log() {} }))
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
