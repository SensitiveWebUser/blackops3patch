// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'

import en from './en'
import type { Catalogue } from './index'

const EN: Catalogue = en
const text = (key: string): string => {
  const value = EN[key]
  if (typeof value !== 'string') throw new Error(`${key} is not a plain string`)
  return value
}

const strings = Object.entries(en).flatMap(([key, value]): [string, string][] =>
  (typeof value === 'string' ? [[key, value]] : Object.values(value).map((form) => [key, form])))

test('no string names another patch\'s files', () => {
  expect(strings.filter(([, text]) => /t7patch/i.test(text))).toEqual([])
})

test('the uninstall confirm names the patch DLL, the patch folder and the settings file', () => {
  expect(en['uninstall.confirmBody']).toContain('blackops3patch.dll')
  expect(en['uninstall.confirmBody']).toContain('blackops3patch folder')
  expect(en['uninstall.confirmBody']).toContain('blackops3patch.conf')
  expect(en['settings.debugLogInfo']).toContain('{file}')
  expect(en['settings.debugLogInfo']).toContain('{folder}')
})

test('every note about where a log or the backup lives names the blackops3patch folder', () => {
  for (const key of ['diag.crashesInfo', 'install.filesInfo', 'install.confirmForeignBody', 'state.foreignDsound', 'uninstall.foreignDsoundLeft']) {
    expect([key, text(key).includes('blackops3patch folder')]).toEqual([key, true])
  }
})

test('the foreign-dsound notes name the backup file install writes', () => {
  expect(en['state.foreignDsound']).toContain('dsound.dll.before-blackops3patch')
  expect(en['uninstall.foreignDsoundLeft']).toContain('dsound.dll.before-blackops3patch')
})

test('the strings the install flow needs exist', () => {
  for (const key of ['error.EMBEDDED_PAYLOAD_MISSING', 'error.UPDATE_NOT_CONFIGURED']) {
    expect([key, typeof EN[key]]).toEqual([key, 'string'])
  }
})

export const HINT_BUDGET = 60
const hintKeys = Object.keys(en).filter((k) => /(\.h|H)int$/.test(k))

test('every inline hint fits the InfoTip budget: one sentence, at most 60 characters', () => {
  expect(hintKeys.length).toBeGreaterThan(0)
  for (const k of hintKeys) {
    expect([k, text(k).length <= HINT_BUDGET]).toEqual([k, true])
    expect([k, text(k).split(/[.!?] /).length]).toEqual([k, 1])
  }
})

test('a hint never repeats its own label', () => {
  for (const k of hintKeys) {
    const label = k.replace(/(\.h|H)int$/, '')
    if (label in en) expect([k, EN[k]]).not.toEqual([k, EN[label]])
  }
})
