// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export const TRIM_CHARS = ' \t\n\u000B\u000C\r'

export function trimOuter<T>(value: T): T
export function trimOuter(value: unknown): unknown {
  if (typeof value !== 'string') return value
  let start = 0
  let end = value.length
  while (start < end && TRIM_CHARS.includes(value.charAt(start))) start++
  while (end > start && TRIM_CHARS.includes(value.charAt(end - 1))) end--
  return value.slice(start, end)
}

const TRIMMED_KEYS = ['playername', 'networkpassword']

export function trimmedForSave<T extends object>(cfg: T): T {
  const out = { ...cfg } as Record<string, unknown>
  for (const key of TRIMMED_KEYS) if (key in out) out[key] = trimOuter(out[key])
  return out as T
}

export function trimPatch(cfg: object | null | undefined, key: string): Record<string, string> | null {
  const value = (cfg as Record<string, unknown> | null | undefined)?.[key]
  if (typeof value !== 'string') return null
  const trimmed = trimOuter(value)
  return trimmed === value ? null : { [key]: trimmed }
}

const encoder = new TextEncoder()

export const utf8Length = (s: string) => encoder.encode(s).length

type Segmenter = { segment(s: string): Iterable<{ segment: string }> }

let grapheme: Segmenter | null | undefined
const defaultSegmenter = (): Segmenter | null => {
  if (grapheme === undefined) {
    grapheme = typeof Intl !== 'undefined' && typeof Intl.Segmenter === 'function'
      ? new Intl.Segmenter(undefined, { granularity: 'grapheme' })
      : null
  }
  return grapheme
}

// Caps are bytes because the DLL's are, so `maxLength` (UTF-16 units) would be wrong. Cuts between
// graphemes where Intl.Segmenter exists; null `segmenter` forces the code-point fallback.
export function capUtf8(s: string, maxBytes: number, { segmenter = defaultSegmenter() }: { segmenter?: Segmenter | null } = {}) {
  if (utf8Length(s) <= maxBytes) return s
  const pieces = segmenter ? [...segmenter.segment(s)].map((x) => x.segment) : [...s]
  let out = ''
  let used = 0
  for (const piece of pieces) {
    const size = utf8Length(piece)
    if (used + size > maxBytes) break
    out += piece
    used += size
  }
  return out
}
