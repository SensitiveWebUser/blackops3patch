// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { samePath, startsOtherCopy, shortPath } from './paths'

test('Windows paths compare without case, slash direction, a trailing separator or a verbatim prefix', () => {
  expect(samePath('C:\\Games\\BO3\\', 'c:/games/bo3', { windows: true })).toBe(true)
  expect(samePath('\\\\?\\C:\\Games\\BO3', 'C:\\Games\\BO3', { windows: true })).toBe(true)
  expect(samePath('\\\\?\\UNC\\nas\\g\\BO3', '\\\\nas\\g\\BO3', { windows: true })).toBe(true)
  expect(samePath('C:\\Spiele\\Zoë', 'C:\\Spiele\\ZOË', { windows: true })).toBe(true)
  expect(samePath('C:\\Games\\BO3', 'C:\\Games\\BO3 (2)', { windows: true })).toBe(false)
})

test('other systems compare exactly, apart from one trailing separator', () => {
  expect(samePath('/home/a/BO3', '/home/a/bo3', { windows: false })).toBe(false)
  expect(samePath('/home/a/BO3/', '/home/a/BO3', { windows: false })).toBe(true)
  expect(samePath('/', '/', { windows: false })).toBe(true)
  expect(samePath(null, '/a', { windows: false })).toBe(false)
})

test('Steam starts another copy when the adopted one is not the first it found', () => {
  const opts = { windows: false }
  expect(startsOtherCopy('/b/BO3', ['/a/BO3', '/b/BO3'], opts)).toBe(true)
  expect(startsOtherCopy('/a/BO3/', ['/a/BO3', '/b/BO3'], opts)).toBe(false)
  expect(startsOtherCopy('/b/BO3', ['/a/BO3'], opts)).toBe(true)
  expect(startsOtherCopy('/b/BO3', [], opts)).toBe(false)
  expect(startsOtherCopy(null, ['/a/BO3', '/b/BO3'], opts)).toBe(false)
})

test('shortPath keeps a short path whole', () => {
  expect(shortPath('C:\\Games\\BO3')).toBe('C:\\Games\\BO3')
  expect(shortPath(null)).toBe('')
})

test('shortPath keeps the root and the folder name and drops the middle', () => {
  const win = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III'
  expect(shortPath(win)).toBe('C:\\\u2026\\Call of Duty Black Ops III')
  const unc = '\\\\nas\\games\\steamapps\\common\\Call of Duty Black Ops III'
  expect(shortPath(unc)).toBe('\\\\nas\\\u2026\\Call of Duty Black Ops III')
  const posix = '/home/player/.local/share/Steam/steamapps/common/Call of Duty Black Ops III'
  expect(shortPath(posix)).toBe('/home/\u2026/Call of Duty Black Ops III')
})

test('shortPath cuts a folder name too long on its own from the left, never past the limit', () => {
  const long = 'D:\\' + 'x'.repeat(30) + '\\' + 'Call of Duty Black Ops III - a very long folder name indeed'
  const out = shortPath(long, 40)
  expect(out.length).toBeLessThanOrEqual(40)
  expect(out.startsWith('\u2026')).toBe(true)
  expect(out.endsWith('long folder name indeed')).toBe(true)
})
