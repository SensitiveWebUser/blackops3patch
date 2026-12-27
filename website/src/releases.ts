// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { LATEST_API, RELEASES } from './links'

export type Details = { version: string; windowsSize: string | null; linuxSize: string | null; zip: string | null }

type Asset = { name?: unknown; size?: unknown; browser_download_url?: unknown } | null
type Release = { tag_name?: unknown; prerelease?: unknown; draft?: unknown; assets?: unknown } | null

const TIMEOUT_MS = 10_000

const megabytes = (size: unknown) => (typeof size === 'number' && size > 0 ? `${(size / 1e6).toFixed(1)} MB` : null)

/** Null for anything but a published X.Y.Z release. */
export function readDetails(answer: unknown): Details | null {
  const release = answer as Release
  const tag = release?.tag_name
  const version = typeof tag === 'string' ? /^v?(\d{1,9}\.\d{1,9}\.\d{1,9})$/.exec(tag)?.[1] : undefined
  if (!release || !version || release.draft === true || release.prerelease === true) return null
  const assets = Array.isArray(release.assets) ? (release.assets as Asset[]) : []
  const find = (name: string) => assets.find((a) => a?.name === name)
  const zip = find(`BlackOps3Patch-${version}-dlls.zip`)?.browser_download_url
  return {
    version,
    windowsSize: megabytes(find('BlackOps3Patch.exe')?.size),
    linuxSize: megabytes(find('BlackOps3Patch')?.size),
    zip: typeof zip === 'string' && zip.startsWith(`${RELEASES}/`) ? zip : null,
  }
}

type Get = (url: string, init: RequestInit) => Promise<Response>

/** Never throws: the download links work without these details. */
export async function findDetails(get: Get = fetch, timeoutMs = TIMEOUT_MS): Promise<Details | null> {
  try {
    const answer = await get(LATEST_API, { signal: AbortSignal.timeout(timeoutMs), headers: { Accept: 'application/vnd.github+json' } })
    return answer.ok ? readDetails(await answer.json()) : null
  } catch {
    return null
  }
}
