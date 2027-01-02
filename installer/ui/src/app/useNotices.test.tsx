// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import { noticeText, useNotices } from './useNotices'
import { msg, t } from '../i18n'
import en from '../i18n/en'
import { useDom, nth } from '../testing/dom'

const { renderHook } = useDom()

test('a notice keeps its raw error and is worded when shown, its sentences joined', () => {
  const h = renderHook(() => useNotices())
  act(() => h.result.current.notify('error', [msg('install.succeeded'), msg('config.saveFailed', { folder: '/game' })], { topic: 'install', error: 'DISK_FULL' }))
  const notice = nth(h.result.current.notices, 0)
  expect(notice).toMatchObject({ topic: 'install', tone: 'error', error: 'DISK_FULL' })
  expect(noticeText(notice, t)).toBe(`${en['install.succeeded']} ${t('config.saveFailed', { folder: '/game', reason: en['error.DISK_FULL'] })}`)
})

test('a new notice replaces the last one on its topic and keeps the others; a settled topic loses its notice', () => {
  const h = renderHook(() => useNotices())
  const shown = () => h.result.current.notices.map((n) => [n.id, n.topic])
  act(() => {
    h.result.current.notify('error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: 'DISK_FULL' })
    h.result.current.notify('warn', msg('uninstall.succeeded'), { topic: 'install' })
    h.result.current.notify('error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: 'DISK_FULL' })
  })
  expect(shown()).toEqual([
    [2, 'install'],
    [3, 'prefs.save'],
  ])
  act(() => h.result.current.settled('prefs.save'))
  expect(shown()).toEqual([[2, 'install']])
  act(() => h.result.current.dismiss(2))
  expect(shown()).toEqual([])
})
