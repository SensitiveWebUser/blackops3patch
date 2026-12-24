// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { nth } from '../testing/dom'

import {
  DEFAULT_PASSWORD_LENGTH,
  PASSWORD_ALPHABET,
  generatePassword,
  isShortPassword,
} from './password'

const N = PASSWORD_ALPHABET.length
const LIMIT = 256 - (256 % N)

function sequence(bytes: number[]) {
  let cursor = 0
  return (count: number) => Uint8Array.from({ length: count }, () => nth(bytes, cursor++ % bytes.length))
}

test('the shipped alphabet cannot corrupt or be silently rewritten by blackops3patch.conf', () => {
  assert.ok(!PASSWORD_ALPHABET.includes('\r'), 'CR would cut the conf line in half')
  assert.ok(!PASSWORD_ALPHABET.includes('\n'), 'LF would cut the conf line in half')
  assert.ok(!PASSWORD_ALPHABET.includes(' '))
  assert.ok(!PASSWORD_ALPHABET.includes('\t'))
  assert.equal(new Set(PASSWORD_ALPHABET).size, N, 'a repeated character is picked twice as often')
  for (const ch of PASSWORD_ALPHABET) {
    const code = ch.charCodeAt(0)
    assert.ok(code > 0x20 && code < 0x7f, `${JSON.stringify(ch)} is not printable ASCII`)
  }
})

test('the alphabet does not divide 256, so a modulo really would be biased', () => {
  assert.notEqual(256 % N, 0)
  assert.ok(LIMIT > 0 && LIMIT < 256)
})

test('every byte value appears once and every character comes out equally often', () => {
  const everyByte = Array.from({ length: 256 }, (_, i) => i)
  const password = generatePassword(LIMIT, { randomBytes: sequence(everyByte) })

  const counts = new Map()
  for (const ch of password) counts.set(ch, (counts.get(ch) ?? 0) + 1)

  assert.equal(counts.size, N, 'every character of the alphabet must be reachable')
  const expected = LIMIT / N
  for (const [ch, seen] of counts) {
    assert.equal(seen, expected, `${JSON.stringify(ch)} appeared ${seen} times, not ${expected}`)
  }
})

test('bytes at or above the rejection limit produce no character at all', () => {
  const rejected = Array.from({ length: 256 - LIMIT }, (_, i) => LIMIT + i)
  const source = sequence([...rejected, 5])
  assert.equal(generatePassword(1, { randomBytes: source }), PASSWORD_ALPHABET[5])
})

test('an accepted byte maps to its modulo position', () => {
  const password = generatePassword(4, { randomBytes: sequence([0, 1, N - 1, N]) })
  assert.equal(
    password,
    PASSWORD_ALPHABET.charAt(0) + PASSWORD_ALPHABET.charAt(1) + PASSWORD_ALPHABET.charAt(N - 1) + PASSWORD_ALPHABET.charAt(0),
  )
})

test('a generated password is the requested length and drawn only from the alphabet', () => {
  for (const length of [1, 8, DEFAULT_PASSWORD_LENGTH, 200]) {
    const password = generatePassword(length)
    assert.equal(password.length, length)
    for (const ch of password) {
      assert.ok(PASSWORD_ALPHABET.includes(ch), `${JSON.stringify(ch)} is not in the alphabet`)
    }
  }
})

test('the default length is what the shipped tool generates', () => {
  assert.equal(generatePassword().length, DEFAULT_PASSWORD_LENGTH)
})

test('two generated passwords are not the same', () => {
  const seen = new Set(Array.from({ length: 32 }, () => generatePassword()))
  assert.equal(seen.size, 32)
})

test('short means one to seven characters, outer spaces aside', () => {
  for (const short of ['a', '1234567', '  1234567  ', 'ééééééé', '😀😀😀😀']) assert.ok(isShortPassword(short), short)
  for (const fine of ['', '   ', '12345678', 'éééééééé', generatePassword()]) assert.ok(!isShortPassword(fine), fine)
})

test('a nonsense length is refused', () => {
  for (const bad of [0, -1, 1.5, NaN, '8', null, undefined]) {
    if (bad === undefined) continue
    assert.throws(() => generatePassword(bad as number), RangeError, String(bad))
  }
})

test('a random source that returns nothing fails loudly instead of looping forever', () => {
  assert.throws(() => generatePassword(4, { randomBytes: () => new Uint8Array(0) }), /no bytes/)
})

test('no cryptographic random source is a hard failure, never a Math.random fallback', () => {
  const realCrypto = globalThis.crypto
  const restore = Object.getOwnPropertyDescriptor(globalThis, 'crypto')
  Object.defineProperty(globalThis, 'crypto', { value: undefined, configurable: true })
  try {
    assert.throws(() => generatePassword(8), /random source/)
  } finally {
    if (restore) Object.defineProperty(globalThis, 'crypto', restore)
    else globalThis.crypto = realCrypto
  }
})
