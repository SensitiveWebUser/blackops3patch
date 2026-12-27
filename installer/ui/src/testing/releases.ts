// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export type FakeRelease = { tag: string; draft?: boolean; prerelease?: boolean; notes?: string }

export function apiRelease({ tag, draft = false, prerelease = tag.includes('-'), notes = 'Notes.' }: FakeRelease) {
  const api = 'https://api.github.com/repos/owner/repo'
  const web = 'https://github.com/owner/repo'
  const user = { login: 'owner', id: 1, node_id: 'U_1', type: 'User', site_admin: false }
  return {
    url: `${api}/releases/1`,
    assets_url: `${api}/releases/1/assets`,
    upload_url: 'https://uploads.github.com/repos/owner/repo/releases/1/assets{?name,label}',
    html_url: `${web}/releases/tag/${tag}`,
    id: 1,
    author: user,
    node_id: 'RE_1',
    tag_name: tag,
    target_commitish: 'main',
    name: `BlackOps3Patch ${tag}`,
    draft,
    immutable: false,
    prerelease,
    created_at: '2026-12-01T10:00:00Z',
    updated_at: '2026-12-01T11:00:00Z',
    published_at: draft ? null : '2026-12-01T11:00:00Z',
    assets: [
      {
        url: `${api}/releases/assets/1`,
        id: 1,
        node_id: 'RA_1',
        name: 'BlackOps3Patch.exe',
        label: '',
        uploader: user,
        content_type: 'application/octet-stream',
        state: 'uploaded',
        size: 1024,
        digest: `sha256:${'0'.repeat(64)}`,
        download_count: 3,
        created_at: '2026-12-01T10:30:00Z',
        updated_at: '2026-12-01T10:30:00Z',
        browser_download_url: `${web}/releases/download/${tag}/BlackOps3Patch.exe`,
      },
    ],
    tarball_url: `${api}/tarball/${tag}`,
    zipball_url: `${api}/zipball/${tag}`,
    body: notes,
  }
}

export const reply = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json; charset=utf-8' } })

export const latestReply = (tag: string) => reply(apiRelease({ tag }))
