// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { isNewerThan, isPrerelease, isReleaseTag, parseVersion } from './version'

export { compareVersions, isNewerThan, isUnseen, parseVersion } from './version'

export function isValidRepo(repo: unknown): repo is string {
  if (typeof repo !== 'string') return false
  const parts = repo.split('/')
  return parts.length === 2 && parts.every((p) => /^[A-Za-z0-9._-]+$/.test(p) && p !== '.' && p !== '..')
}

const MAX_RELEASES = 20
const MAX_REPLY_BYTES = 2 * 1024 * 1024

/** `/latest` never answers with a pre-release, so a beta build reads the list instead. */
export function releaseUrlFor(repo: unknown, betas: boolean): string | null {
  if (!isValidRepo(repo)) return null
  return `https://api.github.com/repos/${repo}/releases${betas ? `?per_page=${MAX_RELEASES}` : '/latest'}`
}

const UPDATE_TIMEOUT_MS = 10_000

export type UpdateErrorCode = 'UPDATE_TIMEOUT' | 'UPDATE_NETWORK' | 'UPDATE_HTTP' | 'UPDATE_RATE_LIMITED' | 'UPDATE_MALFORMED' | 'UPDATE_NOT_CONFIGURED'

export class UpdateCheckError extends Error {
  declare code: UpdateErrorCode
  declare status: number | undefined

  constructor(code: UpdateErrorCode, detail: { status?: number; cause?: unknown } = {}) {
    super(code, detail.cause === undefined ? undefined : { cause: detail.cause })
    this.name = 'UpdateCheckError'
    this.code = code
    this.status = detail.status
  }
}

export type Release = { tag: string }

type Body = { getReader(): { read(): Promise<{ done: boolean; value?: Uint8Array | undefined }>; cancel(): Promise<unknown> } }

type FetchLike = (url: string, init: RequestInit & { headers: Record<string, string> }) => Promise<{ ok: boolean; status: number; body: Body | null }>

type FetchOptions = { fetchImpl?: FetchLike | undefined; timeoutMs?: number }

/** Counted as it arrives: `json()` would hold a reply of any size. */
async function readJson(body: Body | null): Promise<unknown> {
  if (body === null) throw new Error('no body')
  const reader = body.getReader()
  const decoder = new TextDecoder()
  let text = ''
  let size = 0
  for (;;) {
    const { done, value } = await reader.read()
    if (done) return JSON.parse(text + decoder.decode())
    size += value?.byteLength ?? 0
    if (size > MAX_REPLY_BYTES) {
      reader.cancel().catch(() => {})
      throw new Error('reply too large')
    }
    text += decoder.decode(value, { stream: true })
  }
}

async function fetchJson(url: string, opts: FetchOptions): Promise<unknown> {
  const { fetchImpl = globalThis.fetch, timeoutMs = UPDATE_TIMEOUT_MS } = opts

  if (typeof fetchImpl !== 'function') {
    throw new UpdateCheckError('UPDATE_NETWORK')
  }

  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)

  const aborted = new Promise<never>((_, reject) => {
    controller.signal.addEventListener('abort', () => reject(new Error('aborted')), { once: true })
  })
  aborted.catch(() => {})
  const failure = (fallback: UpdateErrorCode, cause: unknown) => new UpdateCheckError(controller.signal.aborted ? 'UPDATE_TIMEOUT' : fallback, { cause })

  try {
    let response
    try {
      response = await Promise.race([
        fetchImpl(url, {
          method: 'GET',
          signal: controller.signal,
          headers: {
            'User-Agent': 'BlackOps3Patch-Installer',
            Accept: 'application/vnd.github+json',
            'X-GitHub-Api-Version': '2022-11-28',
          },
        }),
        aborted,
      ])
    } catch (cause) {
      throw failure('UPDATE_NETWORK', cause)
    }

    if (!response.ok) {
      const rateLimited = response.status === 403 || response.status === 429
      throw new UpdateCheckError(rateLimited ? 'UPDATE_RATE_LIMITED' : 'UPDATE_HTTP', {
        status: response.status,
      })
    }

    try {
      return await Promise.race([readJson(response.body), aborted])
    } catch (cause) {
      throw failure('UPDATE_MALFORMED', cause)
    }
  } finally {
    clearTimeout(timer)
  }
}

type ApiRelease = { tag_name?: unknown; draft?: unknown; prerelease?: unknown } | null | undefined

function newestTag(releases: ApiRelease[], betas: boolean): string | null {
  let newest: string | null = null
  for (const r of releases.slice(0, MAX_RELEASES)) {
    const tag = r?.tag_name
    if (!isReleaseTag(tag) || r?.draft === true) continue
    if (!betas && (r?.prerelease === true || isPrerelease(tag))) continue
    if (newest === null || isNewerThan(tag, newest) === true) newest = tag
  }
  return newest
}

export async function checkForUpdate(opts: FetchOptions & { currentVersion?: unknown; repo?: unknown } = {}): Promise<Release | null> {
  const { currentVersion, repo, ...rest } = opts
  const betas = isPrerelease(currentVersion)
  const url = releaseUrlFor(repo, betas)
  if (url === null || parseVersion(currentVersion) === null) {
    throw new UpdateCheckError('UPDATE_NOT_CONFIGURED')
  }
  const reply = await fetchJson(url, rest)
  const latest = (reply as ApiRelease)?.tag_name
  if (betas ? !Array.isArray(reply) : typeof latest !== 'string' || latest === '') {
    throw new UpdateCheckError('UPDATE_MALFORMED')
  }
  const tag = newestTag((betas ? reply : [reply]) as ApiRelease[], betas)
  return tag !== null && isNewerThan(tag, currentVersion) === true ? { tag } : null
}
