// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const bare = (tag: string) => tag.trim().replace(/^[vV]+/, '')

/** Deliberately loose: "1.05", "v1.05" and "1.05.0" are the same release. BigInt avoids precision loss. */
export function parseVersion(tag: unknown): bigint[] | null {
  if (typeof tag !== 'string') return null
  const core = bare(tag).replace(/[-+].*$/s, '')
  const parts: bigint[] = []
  for (const piece of core.split('.')) {
    if (piece.length === 0 || !/^\d+$/.test(piece)) break
    parts.push(BigInt(piece))
  }
  return parts.length === 0 ? null : parts
}

export function compareVersions(a: unknown, b: unknown): -1 | 0 | 1 | null {
  const left = parseVersion(a)
  const right = parseVersion(b)
  if (left === null || right === null) return null
  const width = Math.max(left.length, right.length)
  for (let i = 0; i < width; i++) {
    const x = left[i] ?? 0n
    const y = right[i] ?? 0n
    if (x !== y) return x > y ? 1 : -1
  }
  return comparePrerelease(prereleaseOf(a), prereleaseOf(b))
}

function prereleaseOf(tag: unknown): string[] | null {
  const m = /^\d+(?:\.\d+)*-([^+]+)/.exec(bare(String(tag)))
  return m?.[1]?.split('.') ?? null
}

export const isPrerelease = (version: unknown) => prereleaseOf(version) !== null

const NUMBER = '(?:0|[1-9]\\d*)'
const PRE_ID = `(?:${NUMBER}|\\d*[A-Za-z-][0-9A-Za-z-]*)`
const RELEASE_TAG = new RegExp(`^v?${NUMBER}(?:\\.${NUMBER}){2}(?:-${PRE_ID}(?:\\.${PRE_ID})*)?(?:\\+[0-9A-Za-z.-]+)?$`)

export const isReleaseTag = (tag: unknown): tag is string =>
  typeof tag === 'string' && tag.length <= 64 && RELEASE_TAG.test(tag)

function comparePrerelease(a: string[] | null, b: string[] | null): -1 | 0 | 1 {
  if (a === null || b === null) return a === b ? 0 : a === null ? 1 : -1
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const ai = a[i]
    const bi = b[i]
    if (ai === undefined) return -1
    if (bi === undefined) return 1
    const an = /^\d+$/.test(ai)
    const bn = /^\d+$/.test(bi)
    if (an && bn) {
      const x = BigInt(ai)
      const y = BigInt(bi)
      if (x !== y) return x > y ? 1 : -1
    } else if (an !== bn) {
      return an ? -1 : 1
    } else if (ai !== bi) {
      return ai > bi ? 1 : -1
    }
  }
  return 0
}

/** null when either side cannot be parsed; callers must test `=== true`. */
export function isNewerThan(candidate: unknown, current: unknown): boolean | null {
  const order = compareVersions(candidate, current)
  return order === null ? null : order > 0
}

export function isUnseen(tag: unknown, lastSeenTag: unknown): boolean {
  if (typeof lastSeenTag !== 'string' || lastSeenTag.trim() === '') return true
  const order = compareVersions(tag, lastSeenTag)
  if (order === null) return String(tag).trim() !== lastSeenTag.trim()
  return order !== 0
}
