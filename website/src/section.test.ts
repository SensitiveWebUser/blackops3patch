// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { afterEach, expect, spyOn, test } from 'bun:test'
import { showSection } from './section'

const entries = spyOn(performance, 'getEntriesByType')

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'document')
  Reflect.deleteProperty(globalThis, 'location')
})

test.each([
  ['navigate', ['questions']],
  [undefined, ['questions']],
  ['reload', []],
  ['back_forward', []],
])('a page opened by %p scrolls to %p', (type, want) => {
  entries.mockReturnValue((type ? [{ type }] : []) as unknown as PerformanceEntryList)
  const shown: string[] = []
  Object.assign(globalThis, { location: { hash: '#questions' }, document: { getElementById: (id: string) => ({ scrollIntoView: () => shown.push(id) }) } })
  showSection()
  expect(shown).toEqual(want)
})
