// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { expect, test } from 'bun:test'
import { LINUX_FILE, RELEASES, SUMS_FILE, WINDOWS_FILE } from './links'
import { findDetails, readDetails } from './releases'

const release = (tag: string, extra: object = {}) => ({
  tag_name: tag,
  prerelease: false,
  draft: false,
  assets: [
    ['BlackOps3Patch.exe', 7766016],
    ['BlackOps3Patch', 10277792],
    [`BlackOps3Patch-${tag.slice(1)}-dlls.zip`, 2166964],
  ].map(([name, size]) => ({ name, size, browser_download_url: `${RELEASES}/download/${tag}/${name}` })),
  ...extra,
})

test('the download links name the files a release holds', () => {
  expect([WINDOWS_FILE, LINUX_FILE, SUMS_FILE]).toEqual(['BlackOps3Patch.exe', 'BlackOps3Patch', 'SHA256SUMS'].map((file) => `${RELEASES}/latest/download/${file}`))
})

test('a stable release gives its version, sizes and zip', () => {
  expect(readDetails(release('v0.1.0', { published_at: '2026-12-05T18:30:00Z' }))).toEqual({
    version: '0.1.0',
    published: '5 December 2026',
    windowsSize: '7.8 MB',
    linuxSize: '10.3 MB',
    zip: `${RELEASES}/download/v0.1.0/BlackOps3Patch-0.1.0-dlls.zip`,
  })
})

test('betas, drafts and unexpected answers give no details', () => {
  const others = [release('v0.2.0-beta.1'), release('v0.2.0', { prerelease: true }), release('v0.2.0', { draft: true })]
  for (const answer of [...others, null, [], { message: 'Not Found' }, { tag_name: 1 }]) expect(readDetails(answer)).toBeNull()
})

test('missing files and files from elsewhere are left out', () => {
  const none = { version: '1.0.0', published: null, windowsSize: null, linuxSize: null, zip: null }
  expect(readDetails(release('v1.0.0', { assets: null }))).toEqual(none)
  const elsewhere = [null, { name: 'BlackOps3Patch-1.0.0-dlls.zip', browser_download_url: 'https://example.invalid/a.zip' }]
  expect(readDetails(release('v1.0.0', { assets: elsewhere }))).toEqual(none)
})

test('an error, no network and a stalled reply give no details, and soon', async () => {
  expect(await findDetails(async () => Response.json(release('v0.1.0')))).toMatchObject({ version: '0.1.0' })
  expect(await findDetails(async () => Response.json(release('v0.1.0'), { status: 403 }))).toBeNull()
  expect(
    await findDetails(async () => {
      throw new TypeError('offline')
    }),
  ).toBeNull()
  const stalled = (_: string, { signal }: RequestInit) =>
    new Promise<Response>((_, reject) => {
      signal!.addEventListener('abort', () => reject(signal!.reason))
    })
  expect(await findDetails(stalled, 20)).toBeNull()
})
