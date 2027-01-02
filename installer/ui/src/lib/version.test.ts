// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { compareVersions, isNewerThan, parseVersion } from './version'

test('the tag shapes a release may carry are one release', () => {
  expect(isNewerThan('1.05.0', '1.05')).toBe(false)
  expect(isNewerThan('v1.05', '1.05')).toBe(false)
  expect(isNewerThan('1.05', 'v1.05.0')).toBe(false)
  expect(isNewerThan('v1.05.0', '1.05')).toBe(false)
  expect(isNewerThan('1.5', '1.05')).toBe(false)
  expect(isNewerThan('1.0.0.0', '1')).toBe(false)
})

test('strictly newer is the only thing that reports an update', () => {
  expect(isNewerThan('1.06', '1.05')).toBe(true)
  expect(isNewerThan('v1.5.1', '1.5.0')).toBe(true)
  expect(isNewerThan('2.0', '1.99')).toBe(true)
  expect(isNewerThan('1.05.1', '1.05')).toBe(true)
  expect(isNewerThan('10.0', '9.99')).toBe(true)
})

test('an older tag is never an update', () => {
  expect(isNewerThan('1.04', '1.05')).toBe(false)
  expect(isNewerThan('1.5.0', '1.5.1')).toBe(false)
  expect(isNewerThan('0.99', '1.00')).toBe(false)
  expect(isNewerThan('9.99', '10.0')).toBe(false)
})

test('an unparseable version reports nothing rather than crying wolf', () => {
  expect(isNewerThan('nightly', '1.05')).toBe(null)
  expect(isNewerThan('1.05', '')).toBe(null)
  expect(isNewerThan('', '1.05')).toBe(null)
  expect(isNewerThan('v', '1.05')).toBe(null)
  expect(isNewerThan('latest', 'latest')).toBe(null)
  expect(isNewerThan(undefined, '1.05')).toBe(null)
  expect(isNewerThan(null, '1.05')).toBe(null)
  expect(isNewerThan(1.05, '1.05')).toBe(null)
  expect(isNewerThan({ tag_name: '1.06' }, '1.05')).toBe(null)
})

test('scanning stops at the first non-numeric component', () => {
  expect(parseVersion('1.05.0-beta')).toEqual([1n, 5n, 0n])
  expect(isNewerThan('1.05.0-beta', '1.05')).toBe(false)
  expect(isNewerThan('1.05', '1.05.0-beta')).toBe(true)
  expect(isNewerThan('1.06-beta', '1.05')).toBe(true)

  expect(parseVersion('1.05rc1')).toEqual([1n])
  expect(isNewerThan('1.05rc1', '1.05')).toBe(false)
})

test('a component longer than u64 or Number can hold still compares exactly', () => {
  expect(isNewerThan('1.99999999999999999999', '1.5')).toBe(true)
  expect(isNewerThan('1.5', '1.99999999999999999999')).toBe(false)
  expect(isNewerThan('1.9007199254740993', '1.9007199254740992')).toBe(true)
})

test('nothing is newer than itself', () => {
  for (const tag of ['1.05', 'v1.05', '1.05.0', '0.0.1', '12.34.56']) {
    expect([tag, isNewerThan(tag, tag)]).toEqual([tag, false])
  }
})

test('comparison is antisymmetric and transitive across the tag shapes in play', () => {
  const ordered = ['0.0.1', 'v0.0.2', '0.1', '0.1.1', '1', '1.04', '1.05', 'v1.05.1', '1.06', '2.0.0']
  for (let i = 0; i < ordered.length; i++) {
    for (let j = 0; j < ordered.length; j++) {
      const a = ordered[i]
      const b = ordered[j]
      const expected = i === j ? 0 : i > j ? 1 : -1
      expect([`${a} vs ${b}`, compareVersions(a, b)]).toEqual([`${a} vs ${b}`, expected])
      expect([`${a} newer than ${b}`, isNewerThan(a, b)]).toEqual([`${a} newer than ${b}`, expected > 0])
    }
  }
})

test('compareVersions is null-propagating rather than guessing an order', () => {
  expect(compareVersions('nightly', 'nightly')).toBe(null)
  expect(compareVersions('1.05', 'nightly')).toBe(null)
})

test('build metadata never makes a version newer, and a numeric pre-release is still a pre-release', () => {
  expect(isNewerThan('1.0.0+5', '1.0.0')).toBe(false)
  expect(isNewerThan('1.0.0', '1.0.0+5')).toBe(false)
  expect(isNewerThan('1.0.0-1', '1.0.0')).toBe(false)
  expect(isNewerThan('1.0.0', '1.0.0-1')).toBe(true)
})

test('pre-releases follow the precedence example of the SemVer specification', () => {
  const ordered = ['1.0.0-alpha', '1.0.0-alpha.1', '1.0.0-alpha.beta', '1.0.0-beta', '1.0.0-beta.2', '1.0.0-beta.11', '1.0.0-rc.1', '1.0.0']
  ordered.forEach((a, i) =>
    ordered.forEach((b, j) => {
      expect([a, b, compareVersions(a, b)]).toEqual([a, b, i === j ? 0 : i > j ? 1 : -1])
    }),
  )
})

test('a pre-release is older than its release, and pre-release identifiers compare numerically', () => {
  expect(isNewerThan('0.0.2', '0.0.2-beta.1')).toBe(true)
  expect(isNewerThan('0.0.2-beta.1', '0.0.2')).toBe(false)
  expect(isNewerThan('0.0.2-beta.2', '0.0.2-beta.1')).toBe(true)
  expect(isNewerThan('0.0.2-beta.1', '0.0.2-beta.2')).toBe(false)
  expect(isNewerThan('0.0.2-beta.10', '0.0.2-beta.9')).toBe(true)
  expect(isNewerThan('0.0.2-beta.1', '0.0.2-beta.1')).toBe(false)
  expect(isNewerThan('0.0.2-beta.1', '0.0.1')).toBe(true)
  expect(isNewerThan('0.0.1', '0.0.2-beta.1')).toBe(false)
  expect(isNewerThan('0.0.2-beta.1+build5', '0.0.2-beta.1')).toBe(false)
  expect(isNewerThan('0.0.2-rc.1', '0.0.2-beta.9')).toBe(true)
})
