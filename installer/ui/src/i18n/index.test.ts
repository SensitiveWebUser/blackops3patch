// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, beforeEach, afterEach } from 'bun:test'
import assert from 'node:assert/strict'
import { act, createElement } from 'react'

import {
  __setCataloguesForTest,
  __setIntlForTest,
  formatNumber,
  formatDate,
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
  assert.match(formatDate(new Date(2026, 0, 2, 13, 4)), /Jan 2, 2026.*1:04/)
})

test("times follow the system's region, but only in the language on screen", () => {
  const at = new Date(2026, 0, 2, 13, 4)
  const shown = (system: string) => {
    setSystemLocaleSource(() => system)
    setLocale('en')
    return formatDate(at)
  }
  const us = shown('en-US')
  assert.match(us, /^Jan 2, 2026.*1:04.PM$/)
  for (const british of ['en-GB', 'en_GB']) assert.match(shown(british), /^2 Jan 2026.*13:04$/)
  for (const other of ['fr-FR', 'en-!!', 'en_GB.UTF-8']) assert.equal(shown(other), us)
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
  __setIntlForTest({ PluralRules: undefined, NumberFormat: undefined, DateTimeFormat: undefined })
  setLocale('en')
  assert.equal(t(k('x.count'), { count: 1 }), '1 export verified')
  assert.equal(t(k('x.count'), { count: 12345 }), '12345 exports verified')
  assert.equal(formatNumber(12345), '12345')
  assert.equal(formatDate(new Date(2026, 0, 2, 3, 4)), '2026-01-02 03:04')
})

test('a throwing Intl constructor is the same as a missing one', () => {
  const Throws = function () {
    throw new RangeError('Incorrect locale information provided')
  }
  __setIntlForTest({ PluralRules: Throws, NumberFormat: Throws, DateTimeFormat: Throws })
  assert.equal(t(k('x.count'), { count: 2 }), '2 exports verified')
  assert.equal(t(k('x.count'), { count: 1 }), '1 export verified')
  assert.equal(formatDate(new Date(2026, 0, 2, 3, 4)), '2026-01-02 03:04')
})

test('msg and say: a descriptor is rendered by say, and null stays null', () => {
  assert.deepEqual(msg(k('x.hole'), { path: '/g' }), { key: 'x.hole', args: { path: '/g' } })
  assert.equal(say(msg(k('x.hole'), { path: '/g' })), 'Found /g')
  assert.equal(say({ key: k('x.only') }), 'English only')
  assert.equal(say(null), null)
})

test('the real catalogue: plural installs, and the update line names the tag', () => {
  __setCataloguesForTest(null)
  assert.equal(t('folder.foundMany', { count: 1 }), 'Found 1 install')
  assert.equal(t('folder.foundMany', { count: 2 }), 'Found 2 installs')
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
