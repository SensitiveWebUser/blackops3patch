// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { LATEST_API, RELEASES, RELEASES_API } from './links'

export type Download = { version: string, page: string, windows: string, linux: string | null, sums: string | null }
export type Found = { kind: 'ready', download: Download } | { kind: 'none', tests: boolean } | { kind: 'failed' }

type Asset = { name?: unknown, browser_download_url?: unknown } | null
type Release = { tag_name?: unknown, prerelease?: unknown, draft?: unknown, html_url?: unknown, assets?: unknown } | null

const PAGE_SIZE = 100
const TIMEOUT_MS = 10_000

const ours = (url: unknown) => (typeof url === 'string' && url.startsWith(`${RELEASES}/`) ? url : null)

/** Null for anything but a plain X.Y.Z tag: a beta published without its flag is still a beta. */
function stableVersion(tag: unknown): number[] | null {
  const m = typeof tag === 'string' ? /^v?(\d{1,9})\.(\d{1,9})\.(\d{1,9})$/.exec(tag) : null
  return m && m.slice(1).map(Number)
}

function newer(a: number[], b: number[]): boolean {
  const i = a.findIndex((n, at) => n !== b[at])
  return i >= 0 && a[i]! > b[i]!
}

const stable = (release: Release) => !!release && release.draft !== true && release.prerelease !== true

export function pickDownload(list: unknown): Download | null {
  let best: { version: number[], download: Download } | null = null
  for (const release of Array.isArray(list) ? list as Release[] : []) {
    const version = stableVersion(release?.tag_name)
    if (!release || !version || release.draft === true || release.prerelease === true || !Array.isArray(release.assets)) continue
    const file = (name: string) => ours((release.assets as Asset[]).find((a) => a?.name === name)?.browser_download_url)
    const windows = file('BlackOps3Patch.exe')
    if (!windows || (best && !newer(version, best.version))) continue
    best = {
      version,
      download: { version: version.join('.'), page: ours(release.html_url) ?? RELEASES, windows, linux: file('BlackOps3Patch'), sums: file('SHA256SUMS') },
    }
  }
  return best?.download ?? null
}

type Get = (url: string, init: RequestInit) => Promise<Response>

async function search(get: Get, signal: AbortSignal): Promise<Found> {
  const init = { signal, headers: { Accept: 'application/vnd.github+json' } }
  const answer = await get(RELEASES_API, init)
  const list: unknown = answer.ok ? await answer.json() : null
  if (!Array.isArray(list)) return { kind: 'failed' }
  let download = pickDownload(list)
  if (!download && list.length >= PAGE_SIZE) {
    const latest = await get(LATEST_API, init)
    if (!latest.ok && latest.status !== 404) return { kind: 'failed' }
    if (latest.ok) {
      download = pickDownload([await latest.json()])
      if (!download) return { kind: 'failed' }
    }
  }
  if (download) return { kind: 'ready', download }
  return list.some(stable) ? { kind: 'failed' } : { kind: 'none', tests: list.length > 0 }
}

/** Never hangs and never throws: a reply that stalls is a failure, so the page can offer a link instead. */
export async function findDownload(get: Get = fetch, timeoutMs = TIMEOUT_MS): Promise<Found> {
  const stop = new AbortController()
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<Found>((resolve) => {
    timer = setTimeout(() => { resolve({ kind: 'failed' }); stop.abort() }, timeoutMs)
  })
  try { return await Promise.race([search(get, stop.signal).catch((): Found => ({ kind: 'failed' })), late]) }
  finally { clearTimeout(timer) }
}
