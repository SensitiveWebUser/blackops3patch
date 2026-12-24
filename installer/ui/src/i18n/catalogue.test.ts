// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import en from './en'
import { catalogues, type Plural } from './index'
import { catalogueProblems, holesOf } from './catalogue'
import { DYNAMIC_KEYS } from './dynamicKeys'

const SRC = join(dirname(fileURLToPath(import.meta.url)), '..')

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return name === 'testing' ? [] : sources(path)
    return /\.[jt]sx?$/.test(name) && !/\.test\./.test(name) ? [path] : []
  })
}

test('catalogueProblems names each kind of mismatch', () => {
  const e = { a: 'A {x}', b: { one: '{count} b', other: '{count} bs' }, c: 'C' }
  expect(catalogueProblems({ en: e, xx: { a: 'A', b: 'bs', d: 'D' } }, e).sort()).toEqual([
    'xx: extra d', 'xx: missing c', 'xx:a holes [] != [x]', 'xx:b shape'].sort())
  expect(catalogueProblems({ xx: { ...e, b: { one: '{count} b' } as unknown as Plural } }, e)).toEqual(['xx:b no other'])
  expect(catalogueProblems({ en: e }, e)).toEqual([])
})

test('catalogueProblems catches a plural object where English has a string', () => {
  const e = { a: 'A' }
  expect(catalogueProblems({ xx: { a: { other: 'A' } } }, e)).toEqual(['xx:a shape'])
})

test('holesOf reads every plural form', () => {
  expect(holesOf({ one: '{count} x', other: '{count} xs {name}' })).toEqual(['count', 'name'])
  expect(holesOf('plain')).toEqual([])
})

test('the shipped catalogues agree with English', () => {
  expect(catalogueProblems(catalogues, en)).toEqual([])
})

test('no key is unused', () => {
  const used = new Set<string>()
  for (const file of sources(SRC))
    for (const [, key = ''] of readFileSync(file, 'utf8').matchAll(/\b(?:t|msg)\(\s*'([a-zA-Z0-9_.]+)'/g)) used.add(key)
  const unused = Object.keys(en).filter((k) => !used.has(k) && !DYNAMIC_KEYS.includes(k))
  expect(unused).toEqual([])
})

test('every dynamic key exists', () => {
  expect(DYNAMIC_KEYS.filter((k) => !(k in en))).toEqual([])
})

test('en.ts declares no key twice', () => {
  const seen = new Set<string>()
  const dupes: string[] = []
  for (const [, key = ''] of readFileSync(join(SRC, 'i18n/en.ts'), 'utf8').matchAll(/^\s*'([^']+)'\s*:/gm)) {
    if (seen.has(key)) dupes.push(key)
    seen.add(key)
  }
  expect(dupes).toEqual([])
})
