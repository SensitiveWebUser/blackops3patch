// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test } from 'node:test'
import assert from 'node:assert/strict'

import { TRIM_CHARS, trimOuter, trimmedForSave, trimPatch, capUtf8, utf8Length } from './trim'
import { generatePassword } from './password'

async function sharedVectors() {
  const url = new URL('../../../../crates/contracts/src/trim_vectors.txt', import.meta.url)
  const text = await Bun.file(url).text()
  const utf8 = new TextDecoder('utf-8', { fatal: true })
  const unhex = (h: string) => (h === '-' ? '' : utf8.decode(Uint8Array.from(h.match(/../g)!.map((b) => parseInt(b, 16)))))
  return text
    .split('\n')
    .map((l) => l.replace(/#.*/, '').trim())
    .filter(Boolean)
    .map((l) => {
      const [from, to, ...extra] = l.split(/\s+/)
      assert.ok(from !== undefined && to !== undefined && extra.length === 0, `malformed vector line ${JSON.stringify(l)}`)
      return [unhex(from), unhex(to)]
    })
}

test('trimOuter agrees with the Rust trim on every shared vector', async () => {
  const vectors = await sharedVectors()
  assert.ok(vectors.length >= 25, `the vector file was not read: ${vectors.length}`)
  for (const [input, want] of vectors) {
    assert.equal(trimOuter(input), want, JSON.stringify(input))
  }
})

test('the set is exactly the six C-locale isspace characters, not String.prototype.trim', () => {
  assert.equal(TRIM_CHARS, ' \t\n\u000B\u000C\r')
  for (let code = 0; code < 0x3001; code++) {
    const ch = String.fromCharCode(code)
    const want = TRIM_CHARS.includes(ch) ? '' : ch
    assert.equal(trimOuter(ch), want, `U+${code.toString(16).padStart(4, '0')}`)
  }
  for (const ch of ['\u00A0', '\u2000', '\u3000', '\uFEFF', '\u2028']) {
    assert.equal(trimOuter(`${ch}pw${ch}`), `${ch}pw${ch}`)
  }
})

test('inner whitespace is kept, all-whitespace is empty, non-strings pass through', () => {
  assert.equal(trimOuter('  a \t b  '), 'a \t b')
  assert.equal(trimOuter(' \t\r\n\u000B\u000C'), '')
  assert.equal(trimOuter(''), '')
  assert.equal(trimOuter(undefined), undefined)
})

test('trimmedForSave trims only the name and the password', () => {
  const cfg = {
    playername: ' Bob\t',
    networkpassword: '\r\n hunter 2 \n',
    isfriendsonly: true,
    othertext: ' v1 ',
  }
  assert.deepEqual(trimmedForSave(cfg), {
    playername: 'Bob',
    networkpassword: 'hunter 2',
    isfriendsonly: true,
    othertext: ' v1 ',
  })
  assert.equal(cfg.playername, ' Bob\t', 'the input is not mutated')
  assert.deepEqual(trimmedForSave({ playername: '  ', networkpassword: '\t' }), { playername: '', networkpassword: '' })
})

test('trimPatch returns a patch only when blurring would change the value', () => {
  assert.deepEqual(trimPatch({ playername: ' Bob ' }, 'playername'), { playername: 'Bob' })
  assert.equal(trimPatch({ playername: 'Bob' }, 'playername'), null)
  assert.deepEqual(trimPatch({ networkpassword: ' \t ' }, 'networkpassword'), { networkpassword: '' })
  assert.equal(trimPatch({}, 'networkpassword'), null)
})

test('a generated password never has outer whitespace, so trimming never changes it', () => {
  for (let i = 0; i < 200; i++) {
    const pw = generatePassword()
    assert.equal(trimOuter(pw), pw)
  }
})

const E_ACUTE = '\u00E9'
const E_COMBINING = 'e\u0301'
const THUMB_TONE = '\u{1F44D}\u{1F3FD}'
const FAMILY = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}'
const DE = '\u{1F1E9}\u{1F1EA}'
const FR = '\u{1F1EB}\u{1F1F7}'

test('capUtf8 cuts at a byte cap on a character boundary', () => {
  assert.equal(capUtf8('abcdefghijklmnopq', 15), 'abcdefghijklmno')
  assert.equal(capUtf8(E_ACUTE.repeat(9), 15), E_ACUTE.repeat(7))
  assert.equal(utf8Length(E_ACUTE.repeat(7)), 14)
  assert.equal(utf8Length(''), 0)
  assert.equal(capUtf8('short', 15), 'short')
})

test('capUtf8 reads a long text only as far as the cap', () => {
  let read = 0
  const segmenter = {
    *segment(s: string) {
      for (const segment of s) {
        read++
        yield { segment }
      }
    },
  }
  assert.equal(capUtf8('a'.repeat(1000), 5, { segmenter }), 'aaaaa')
  assert.equal(read, 6)
})

test('capUtf8 never splits a user-perceived character', () => {
  assert.equal(capUtf8('abcd' + E_COMBINING, 5), 'abcd')
  assert.equal(capUtf8('ab' + THUMB_TONE, 9), 'ab')
  assert.equal(capUtf8('a' + FAMILY, 15), 'a')
  assert.equal(capUtf8(DE + FR, 12), DE)
  assert.equal(capUtf8('', 15), '')
})

test('capUtf8 without Intl.Segmenter still never leaves a lone surrogate', () => {
  assert.equal(capUtf8('a\u{1F600}', 4, { segmenter: null }), 'a')
  assert.equal(capUtf8('abcd' + E_COMBINING, 5, { segmenter: null }), 'abcde')
})
