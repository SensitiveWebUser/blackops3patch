// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { expect, test } from 'bun:test'
import { LATEST_API, RELEASES } from './links'
import { findDownload, pickDownload } from './releases'

const release = (tag: string, extra: object = {}, names = ['BlackOps3Patch.exe', 'BlackOps3Patch', 'SHA256SUMS']) => ({
  tag_name: tag, prerelease: tag.includes('beta'), draft: false, html_url: `${RELEASES}/tag/${tag}`,
  assets: names.map((name) => ({ name, browser_download_url: `${RELEASES}/download/${tag}/${name}` })),
  ...extra,
})

test('the highest stable version wins, whatever the order', () => {
  expect(pickDownload(['v0.1.1', 'v0.9.0', 'v0.10.0', 'v0.2.0'].map((t) => release(t)))).toEqual({
    version: '0.10.0', page: `${RELEASES}/tag/v0.10.0`,
    windows: `${RELEASES}/download/v0.10.0/BlackOps3Patch.exe`,
    linux: `${RELEASES}/download/v0.10.0/BlackOps3Patch`,
    sums: `${RELEASES}/download/v0.10.0/SHA256SUMS`,
  })
})

test('a beta is never offered, even one published without its flag', () => {
  const unflagged = release('v0.3.0-beta.1', { prerelease: false })
  expect(pickDownload([unflagged, release('v0.2.0')])?.version).toBe('0.2.0')
  expect(pickDownload([unflagged, release('v0.4.0', { prerelease: true })])).toBeNull()
})

test('drafts, releases with no installer and files from elsewhere are never offered', () => {
  const elsewhere = [{ name: 'BlackOps3Patch.exe', browser_download_url: 'https://example.invalid/BlackOps3Patch.exe' }]
  expect(pickDownload([release('v2.0.0', { draft: true }), release('v1.0.0', {}, ['notes.txt']), release('v0.9.0', { assets: elsewhere })])).toBeNull()
})

test('an unexpected answer is no release', () => {
  for (const answer of [[], null, { message: 'Not Found' }, [null], [{ tag_name: 1 }]]) expect(pickDownload(answer)).toBeNull()
})

test('no stable release says whether there are test versions', async () => {
  expect(await findDownload(async () => Response.json([]))).toEqual({ kind: 'none', tests: false })
  expect(await findDownload(async () => Response.json([release('v0.1.0-beta.1')]))).toEqual({ kind: 'none', tests: true })
})

test('a stable release behind a full page of betas is still found', async () => {
  const betas = Array.from({ length: 100 }, (_, i) => release(`v0.3.0-beta.${i}`))
  const found = await findDownload(async (url) => Response.json(url === LATEST_API ? release('v0.2.0') : betas))
  expect(found.kind === 'ready' && found.download.version).toBe('0.2.0')
  expect(await findDownload(async (url) => (url === LATEST_API ? new Response('', { status: 404 }) : Response.json(betas)))).toEqual({ kind: 'none', tests: true })
})

test('a latest release that cannot be used is a failure, not "no release"', async () => {
  const betas = Array.from({ length: 100 }, (_, i) => release(`v0.3.0-beta.${i}`))
  const unflagged = release('v0.3.0-beta.100', { prerelease: false })
  expect(await findDownload(async (url) => Response.json(url === LATEST_API ? unflagged : betas))).toEqual({ kind: 'failed' })
})

test('a stable release without a usable installer is a failure, however short the list', async () => {
  for (const names of [[], ['blackops3patch.exe', 'BlackOps3Patch']]) {
    const list = [release('v1.1.0-beta.1'), release('v1.0.0', {}, names)]
    expect(await findDownload(async () => Response.json(list))).toEqual({ kind: 'failed' })
  }
  expect(await findDownload(async () => Response.json([null, release('v1.0.0', { draft: true }, [])]))).toEqual({ kind: 'none', tests: true })
})

test('an error, no network and a stalled reply all fail, and soon', async () => {
  expect(await findDownload(async () => new Response('{}', { status: 403 }))).toEqual({ kind: 'failed' })
  expect(await findDownload(async () => { throw new TypeError('offline') })).toEqual({ kind: 'failed' })
  expect(await findDownload(() => new Promise(() => {}), 20)).toEqual({ kind: 'failed' })
  const stalledBody = async () => new Response(new ReadableStream({}))
  expect(await findDownload(stalledBody, 20)).toEqual({ kind: 'failed' })
})
