// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { trimOuter } from './trim'

export const PASSWORD_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*()-_+.,'

export const DEFAULT_PASSWORD_LENGTH = 32

const SHORT_PASSWORD = 8

export const isShortPassword = (value: string) => {
  const length = [...trimOuter(value)].length
  return length > 0 && length < SHORT_PASSWORD
}

/** Throws when there is no secure source. Must never fall back to `Math.random()`. */
function systemRandomBytes(count: number): Uint8Array {
  const webcrypto = globalThis.crypto
  if (!webcrypto || typeof webcrypto.getRandomValues !== 'function') {
    throw new Error('no cryptographic random source available')
  }
  return webcrypto.getRandomValues(new Uint8Array(count))
}

/** Must use rejection sampling, never a modulo. */
export function generatePassword(length = DEFAULT_PASSWORD_LENGTH, { randomBytes = systemRandomBytes }: { randomBytes?: (count: number) => Uint8Array } = {}): string {
  const n = PASSWORD_ALPHABET.length
  const limit = 256 - (256 % n)

  const batch = Math.max(8, Math.ceil((length * 256) / limit))
  let out = ''
  while (out.length < length) {
    const bytes = randomBytes(batch)
    if (!bytes || bytes.length === 0) {
      throw new Error('random source returned no bytes')
    }
    for (const b of bytes) {
      if (out.length >= length) break
      if (b >= limit) continue
      out += PASSWORD_ALPHABET[b % n]
    }
  }
  return out
}
