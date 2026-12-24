// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { contrastRatio } from './contrast'

test('contrastRatio matches the WCAG reference values', () => {
  expect(contrastRatio('#000000', '#ffffff')).toBeCloseTo(21, 1)
  expect(contrastRatio('#666666', '#efefef')).toBeCloseTo(4.99, 2)
  expect(contrastRatio('#ffffff', '#ffffff')).toBe(1)
  expect(contrastRatio('#ffffff', '#000000')).toBe(contrastRatio('#000000', '#ffffff'))
})

test('3-digit hex is accepted; anything else throws', () => {
  expect(contrastRatio('#fff', '#000')).toBeCloseTo(21, 1)
  expect(() => contrastRatio('var(--x)', '#fff')).toThrow()
  expect(() => contrastRatio('rgb(0 0 0)', '#fff')).toThrow()
})
