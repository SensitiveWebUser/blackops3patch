// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach, setSystemTime } from 'bun:test'
import { act } from 'react'
import { useActivityLog, entryText, activityReducer, INITIAL, MAX_TOASTS, type Entry, type Tone } from './useActivityLog'
import { setClipboardWriter } from '../lib/clipboard'
import { t, msg, __setCataloguesForTest, setLocale, type MessageKey } from '../i18n'
import en from '../i18n/en'
import { useDom, nth } from '../testing/dom'

const { win, renderHook } = useDom()

afterEach(() => {
  setSystemTime()
  __setCataloguesForTest(null)
  setLocale('en')
})

test('log appends an Entry with an increasing id, a timestamp and the default info tone', () => {
  setSystemTime(new Date(2026, 0, 1, 12, 0, 1))
  const h = renderHook(() => useActivityLog())
  act(() => {
    h.result.current.log('Installed.')
    h.result.current.log('Boom', { tone: 'error', error: 'E' })
  })
  const a = nth(h.result.current.entries, 0)
  const b = nth(h.result.current.entries, 1)
  expect(a).toEqual({ id: a.id, at: new Date(2026, 0, 1, 12, 0, 1).getTime(), tone: 'info', text: 'Installed.' })
  expect(b).toMatchObject({ id: a.id + 1, tone: 'error', text: 'Boom', error: 'E' })
})

test('a descriptor is stored as key and args, with the success tone it was given', () => {
  const h = renderHook(() => useActivityLog())
  act(() => h.result.current.log(msg('install.exportsVerified', { count: 2 }), { tone: 'success' }))
  expect(h.result.current.entries[0]).toMatchObject({ key: 'install.exportsVerified', args: { count: 2 }, tone: 'success' })
  expect(nth(h.result.current.entries, 0).text).toBeUndefined()
})

test('errors are stored raw and worded at render', () => {
  const h = renderHook(() => useActivityLog())
  act(() => h.result.current.log(msg('config.saveFailed'), { error: 'DISK_FULL' }))
  const e = nth(h.result.current.entries, 0)
  expect(e.error).toBe('DISK_FULL')
  expect(e.tone).toBe('error')
  expect(entryText(e)).toBe(t('config.saveFailed', { reason: en['error.DISK_FULL'] }))
})

test('an explicit tone wins over the one derived from an error', () => {
  const h = renderHook(() => useActivityLog())
  act(() => h.result.current.log(msg('log.launching'), { tone: 'info', error: 'E' }))
  expect(nth(h.result.current.entries, 0).tone).toBe('info')
})

test('a plain-text entry renders its text', () => {
  expect(entryText({ id: 1, at: 0, tone: 'info', text: 'hello' })).toBe('hello')
})

test('entryText follows the current language', () => {
  __setCataloguesForTest({ en, xx: { ...en, 'log.launching': 'XX launching' } })
  const e: Entry = { id: 1, at: 0, tone: 'info', key: 'log.launching', args: {} }
  expect(entryText(e)).toBe(en['log.launching'])
  act(() => setLocale('xx'))
  expect(entryText(e)).toBe('XX launching')
})

test('the log keeps the newest 500 entries', () => {
  const h = renderHook(() => useActivityLog())
  act(() => {
    for (let i = 0; i < 501; i++) h.result.current.log(msg('log.launching'))
  })
  expect(h.result.current.entries.length).toBe(500)
  expect(nth(h.result.current.entries, 0).id).toBe(2)
})

test('clear empties the log', () => {
  const h = renderHook(() => useActivityLog())
  act(() => h.result.current.log(msg('log.launching')))
  act(() => h.result.current.clear())
  expect(h.result.current.entries).toEqual([])
})

test('copyAndLog logs a re-translatable success line, or the copy failure as an error, and returns the result', async () => {
  const h = renderHook(() => useActivityLog())
  setClipboardWriter({ writeText: async () => {} })
  try {
    expect(await act(() => h.result.current.copyAndLog('secret', msg('log.passwordCopied')))).toBe(true)
    setClipboardWriter({
      writeText: async () => {
        throw new Error('denied')
      },
    })
    win.document.execCommand = () => false
    expect(await act(() => h.result.current.copyAndLog('secret', msg('log.passwordCopied')))).toBe(false)
  } finally {
    setClipboardWriter(null)
    delete (win.document as Partial<Document>).execCommand
  }
  const ok = nth(h.result.current.entries, 0)
  const failed = nth(h.result.current.entries, 1)
  expect([ok.tone, entryText(ok)]).toEqual(['success', t('log.passwordCopied')])
  expect([failed.tone, entryText(failed)]).toEqual(['error', t('action.copyFailed')])
  expect(JSON.stringify(h.result.current.entries)).not.toContain('secret')
})

test('a descriptor-valued argument is translated when the line is worded', () => {
  __setCataloguesForTest({ en: { ...en, 'x.copied': 'Copied {what}.' } })
  expect(entryText({ id: 1, at: 0, tone: 'info', key: 'x.copied' as MessageKey, args: { what: msg('log.passwordCopied') } })).toBe(`Copied ${en['log.passwordCopied']}.`)
})

const e = (id: number, tone: Tone, key = `m${id}`): Entry => ({ id, at: 1_700_000_000_000 + id, tone, text: key })
const run = (...entries: Entry[]) => entries.reduce((s, entry) => activityReducer(s, { type: 'log', entry }), INITIAL)

test('info logs without a toast; success and error toast; only errors count as unread', () => {
  const s = run(e(1, 'info'), e(2, 'success'), e(3, 'error'))
  expect(s.entries.map((x) => x.id)).toEqual([1, 2, 3])
  expect(s.toasts.map((x) => x.id)).toEqual([2, 3])
  expect(s.unreadErrors).toBe(1)
})

test('dismiss removes only that toast and leaves the count', () => {
  const s = activityReducer(run(e(2, 'success'), e(3, 'error')), { type: 'dismiss', id: 2 })
  expect(s.toasts.map((x) => x.id)).toEqual([3])
  expect(s.unreadErrors).toBe(1)
  expect(activityReducer(s, { type: 'dismiss', id: 99 })).toBe(s)
})

test('seen zeroes the count and keeps the toasts', () => {
  const s = activityReducer(run(e(3, 'error'), e(4, 'error')), { type: 'seen' })
  expect(s.unreadErrors).toBe(0)
  expect(s.toasts.length).toBe(2)
})

test('clear empties entries and the count but keeps the toasts', () => {
  const s = activityReducer(run(e(1, 'info'), e(3, 'error')), { type: 'clear' })
  expect(s.entries).toEqual([])
  expect(s.unreadErrors).toBe(0)
  expect(s.toasts.map((x) => x.id)).toEqual([3])
})

test('the same error three times is one toast, one unread, three log lines', () => {
  const s = run(e(1, 'error', 'install failed'), e(2, 'error', 'install failed'), e(3, 'error', 'install failed'))
  expect(s.entries.length).toBe(3)
  expect(s.toasts).toEqual([{ id: 1, entry: nth(s.entries, 0), repeat: 3 }])
  expect(s.unreadErrors).toBe(1)
})

test('a repeat after the toast was dismissed opens a new toast', () => {
  let s = activityReducer(run(e(1, 'error', 'x')), { type: 'dismiss', id: 1 })
  s = activityReducer(s, { type: 'log', entry: e(2, 'error', 'x') })
  expect(s.toasts.map((x) => x.id)).toEqual([2])
  expect(s.unreadErrors).toBe(2)
})

test(`at most MAX_TOASTS toasts show; the oldest goes first`, () => {
  const ids = Array.from({ length: MAX_TOASTS + 1 }, (_, i) => i + 1)
  const s = run(...ids.map((id) => e(id, id % 2 ? 'error' : 'success')))
  expect(s.toasts.map((x) => x.id)).toEqual(ids.slice(1))
})

test('the hook exposes toasts, the unread count, dismiss and markSeen over the same reducer', () => {
  const h = renderHook(() => useActivityLog())
  act(() => {
    h.result.current.log(msg('log.launching'), { tone: 'success' })
    h.result.current.log(msg('config.saveFailed'), { error: 'DISK_FULL' })
  })
  const ok = nth(h.result.current.entries, 0)
  const failed = nth(h.result.current.entries, 1)
  expect(h.result.current.toasts.map((x) => x.id)).toEqual([ok.id, failed.id])
  expect(h.result.current.unreadErrors).toBe(1)
  act(() => h.result.current.markSeen())
  expect(h.result.current.unreadErrors).toBe(0)
  act(() => h.result.current.dismiss(ok.id))
  expect(h.result.current.toasts.map((x) => x.id)).toEqual([failed.id])
})
