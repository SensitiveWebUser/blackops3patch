// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export const PASSWORD_ALPHABET =
  'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!@#$%^&*()-_+.,'

export const DEFAULT_PASSWORD_LENGTH = 32

export const SHORT_PASSWORD = 8

export const isShortPassword = (value: string) => {
  const length = [...value.trim()].length
  return length > 0 && length < SHORT_PASSWORD
}

/** No Math.random() fallback: a weak password looks like a strong one on screen. */
function systemRandomBytes(count: number): Uint8Array {
  const webcrypto = globalThis.crypto
  if (!webcrypto || typeof webcrypto.getRandomValues !== 'function') {
    throw new Error('no cryptographic random source available')
  }
  return webcrypto.getRandomValues(new Uint8Array(count))
}

/** Rejection sampling, not a modulo, which would bias the first characters. */
export function generatePassword(
  length = DEFAULT_PASSWORD_LENGTH,
  { randomBytes = systemRandomBytes }: { randomBytes?: (count: number) => Uint8Array } = {},
): string {
  if (!Number.isInteger(length) || length <= 0) {
    throw new RangeError('password length must be a positive integer')
  }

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
