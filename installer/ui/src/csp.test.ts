// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'

const read = (rel: string) => Bun.file(new URL('../../' + rel, import.meta.url)).text()

const security = async () => JSON.parse(await read('src-tauri/tauri.conf.json')).app.security

test('index.html has no inline <style>', async () => {
  expect(await read('ui/index.html')).not.toMatch(/<style/i)
})

test('the CSP is exactly the reviewed policy', async () => {
  const csp: string = (await security()).csp
  const directives = csp
    .split(';')
    .map((d) => d.trim())
    .filter(Boolean)
    .map((d) => d.split(/\s+/))
  expect(Object.fromEntries(directives.map(([name, ...tokens]) => [name, tokens.sort()]))).toEqual({
    'default-src': ["'none'"],
    'script-src': ["'self'"],
    'img-src': ["'self'"],
    'font-src': ["'self'"],
    'connect-src': ['http://ipc.localhost', 'https://api.github.com/repos/', 'ipc:'],
    'style-src': ["'self'", "'unsafe-inline'"],
    'base-uri': ["'none'"],
    'form-action': ["'none'"],
  })
  expect(directives.length).toBe(8)
})

test('Tauri is told not to add a style-src nonce', async () => {
  expect((await security()).dangerousDisableAssetCspModification).toEqual(['style-src'])
})
