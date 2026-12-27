// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, beforeEach, afterEach } from 'bun:test'
import assert from 'node:assert/strict'
import { act, createElement } from 'react'

import {
  __setCataloguesForTest,
  __setIntlForTest,
  formatNumber,
  formatRelative,
  formatTime,
  getLocale,
  msg,
  say,
  setLocale,
  setMissingKeyHandler,
  setSystemLocaleSource,
  systemLocale,
  t,
  useT,
  type MessageKey,
} from './index'
import { useDom } from '../testing/dom'

const { mount } = useDom()
const k = (key: string) => key as MessageKey

let previousSource: ReturnType<typeof setSystemLocaleSource>
beforeEach(() => {
  previousSource = setSystemLocaleSource(() => 'en-US')
  __setCataloguesForTest({
    en: {
      'x.hole': 'Found {path}',
      'x.two': '{have} is here but {missing} is not',
      'x.count': { one: '{count} export verified', other: '{count} exports verified' },
      'x.only': 'English only',
    },
    de: { 'x.hole': 'Gefunden: {path}' },
  })
  setLocale('en')
})
afterEach(() => {
  __setIntlForTest(null)
  __setCataloguesForTest(null)
  setSystemLocaleSource(previousSource)
  setLocale('en')
})

test('named holes, plurals, per-key fallback and the system locale', () => {
  assert.equal(t(k('x.hole'), { path: '/g' }), 'Found /g')
  assert.equal(t(k('x.two'), { missing: 'b', have: 'a' }), 'a is here but b is not')
  assert.equal(t(k('x.hole')), 'Found {path}')
  assert.equal(t(k('x.count'), { count: 1 }), '1 export verified')
  assert.equal(t(k('x.count'), { count: 7 }), '7 exports verified')
  assert.equal(t(k('x.count'), { count: 12345 }), '12,345 exports verified')
  const prev = setMissingKeyHandler(() => {})
  try {
    assert.equal(t(k('nope.key')), 'nope.key')
  } finally {
    setMissingKeyHandler(prev)
  }
  setLocale('de-AT')
  assert.equal(getLocale(), 'de')
  assert.equal(t(k('x.only')), 'English only')
  assert.equal(t(k('x.hole'), { path: '/g' }), 'Gefunden: /g')
  setSystemLocaleSource(() => 'de-CH')
  setLocale(null)
  assert.equal(getLocale(), 'de')
  assert.equal(systemLocale(), 'de-CH')
  setSystemLocaleSource(() => undefined)
  setLocale(null)
  assert.equal(getLocale(), 'en')
  setLocale('en')
  assert.match(formatTime(new Date(2026, 0, 2, 13, 4, 5)), /13:04:05|1:04:05/)
})

test('useT re-renders on setLocale', async () => {
  const Probe = () => {
    const tr = useT()
    return createElement('p', null, tr(k('x.hole'), { path: 'p' }))
  }
  const host = mount(createElement(Probe))
  assert.equal(host.textContent, 'Found p')
  await act(async () => setLocale('de'))
  assert.equal(host.textContent, 'Gefunden: p')
})

test('without Intl the output degrades, it does not throw', () => {
  __setIntlForTest({ PluralRules: undefined, NumberFormat: undefined, DateTimeFormat: undefined, RelativeTimeFormat: undefined })
  setLocale('en')
  assert.equal(t(k('x.count'), { count: 1 }), '1 export verified')
  assert.equal(t(k('x.count'), { count: 12345 }), '12345 exports verified')
  assert.equal(formatNumber(12345), '12345')
  assert.equal(formatTime(new Date(2026, 0, 2, 3, 4, 5)), '03:04:05')
  assert.equal(formatRelative(new Date(2026, 0, 2, 3, 4).getTime(), Date.now()), '2026-01-02 03:04')
})

test('a throwing Intl constructor is the same as a missing one', () => {
  const Throws = function () {
    throw new RangeError('Incorrect locale information provided')
  }
  __setIntlForTest({ PluralRules: Throws, NumberFormat: Throws, DateTimeFormat: Throws, RelativeTimeFormat: Throws })
  assert.equal(t(k('x.count'), { count: 2 }), '2 exports verified')
  assert.equal(t(k('x.count'), { count: 1 }), '1 export verified')
  assert.equal(formatTime(new Date(2026, 0, 2, 3, 4, 5)), '03:04:05')
})

test('formatRelative picks the unit', () => {
  const now = Date.UTC(2026, 10, 23, 12)
  setLocale('en')
  assert.equal(formatRelative(now - 30_000, now), '30 seconds ago')
  assert.equal(formatRelative(now - 5 * 60_000, now), '5 minutes ago')
  assert.equal(formatRelative(now - 3 * 3600_000, now), '3 hours ago')
  assert.equal(formatRelative(now - 86400_000, now), 'yesterday')
})

test('formatRelative rounds before it picks the unit, and a NaN gap is absolute', () => {
  const now = Date.UTC(2026, 10, 23, 12)
  setLocale('en')
  assert.equal(formatRelative(now - 59_500, now), '1 minute ago')
  assert.equal(formatRelative(now - (59 * 60_000 + 45_000), now), '1 hour ago')
  assert.equal(formatRelative(now - 23.6 * 3600_000, now), 'yesterday')
  const then = new Date(2026, 0, 2, 3, 4).getTime()
  assert.equal(formatRelative(then, NaN), '2026-01-02 03:04')
})

test('msg and say: a descriptor is rendered by say, and null stays null', () => {
  assert.deepEqual(msg(k('x.hole'), { path: '/g' }), { key: 'x.hole', args: { path: '/g' } })
  assert.equal(say(msg(k('x.hole'), { path: '/g' })), 'Found /g')
  assert.equal(say({ key: k('x.only') }), 'English only')
  assert.equal(say(null), null)
})

test('the real catalogue: plural export count, and the update line names the tag', () => {
  __setCataloguesForTest(null)
  assert.equal(t('install.exportsVerified', { count: 1 }), 'Installed. 1 export verified.')
  assert.equal(t('install.exportsVerified', { count: 2 }), 'Installed. 2 exports verified.')
  assert.match(t('update.available', { tag: 'v1.2.3' }), /v1\.2\.3/)
})

test('a missing key goes to the handler and renders as the key', () => {
  const missed: string[] = []
  const prev = setMissingKeyHandler((key) => {
    missed.push(key)
  })
  try {
    assert.equal(t(k('no.such.key')), 'no.such.key')
    assert.deepEqual(missed, ['no.such.key'])
  } finally {
    setMissingKeyHandler(prev)
  }
})

test('setMissingKeyHandler returns the handler it replaced, and null puts the default back', () => {
  const mine = () => {}
  const original = setMissingKeyHandler(mine)
  assert.equal(setMissingKeyHandler(null), mine)
  assert.equal(setMissingKeyHandler(original), original)
})
