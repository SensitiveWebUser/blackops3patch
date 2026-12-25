// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const VERBATIM_UNC = /^\\\\\?\\UNC\\/i
const VERBATIM = /^\\\\\?\\/

function comparable(path: string, windows: boolean): string {
  let s = String(path)
  if (windows) {
    s = s.replace(/\//g, '\\')
    if (VERBATIM_UNC.test(s)) s = '\\\\' + s.slice(8)
    else if (VERBATIM.test(s)) s = s.slice(4)
  }
  const sep = windows ? '\\' : '/'
  if (s.length > 1 && s.endsWith(sep)) s = s.slice(0, -1)
  return windows ? s.toLowerCase() : s
}

export type PathOptions = { windows?: boolean }

export function samePath(a: string | null | undefined, b: string | null | undefined, { windows = false }: PathOptions = {}): boolean {
  if (a == null || b == null) return false
  return comparable(a, windows) === comparable(b, windows)
}

export const startsOtherCopy = (dir: string | null | undefined, candidates: readonly string[], opts?: PathOptions) =>
  dir != null && candidates.length > 0 && !samePath(dir, candidates[0], opts)

export function shortPath(path: string | null | undefined, max = 44): string {
  if (path == null) return ''
  const s = String(path)
  if (s.length <= max) return s
  const sep = s.includes('\\') ? '\\' : '/'
  const parts = s.split(sep).filter((p, i) => p !== '' || i === 0)
  const head = parts[0] === '' ? (s.startsWith('\\\\') ? '\\\\' : sep) + (parts[1] ?? '') : parts[0]
  const tail = parts.at(-1) ?? ''
  const short = head + sep + '\u2026' + sep + tail
  if (short.length <= max) return short
  return '\u2026' + tail.slice(-(max - 1))
}
