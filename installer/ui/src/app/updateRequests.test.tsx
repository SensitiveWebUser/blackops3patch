// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import en from '../i18n/en'
import { within } from '../testing/render'
import { useDom, expectAbsent, asFetch } from '../testing/dom'
import { INFO, PREFS, STATES, ANSWERED } from '../testing/fixtures'
import { latestReply } from '../testing/releases'

const { mountApp, user } = useDom({ fakeTimers: true })

const WITH_REPO = { ...INFO, update_repo: 'acme/proj' }
const realFetch = globalThis.fetch
let urls: string[] = []
function spyFetch() {
  urls = []
  globalThis.fetch = asFetch(async (url) => {
    urls.push(String(url))
    return latestReply('v0.0.0')
  })
}
afterEach(() => {
  globalThis.fetch = realFetch
})

const flowOf = (host: HTMLElement) => host.querySelector<HTMLElement>('.setup')
const press = (root: HTMLElement | null, key: 'setup.continue' | 'setup.done') => user.click(within(root!).getByRole('button', { name: en[key] }))

test('opted in, setup open: no request until Done, then exactly one', async () => {
  spyFetch()
  const { host } = await mountApp({
    setup: 'auto',
    state: STATES.notInstalled,
    info: WITH_REPO,
    prefs: { ...PREFS, checkupdatesonlaunch: true },
  })
  expect(flowOf(host)).not.toBeNull()
  expect(urls).toEqual([])
  await press(flowOf(host), 'setup.continue')
  await press(flowOf(host), 'setup.continue')
  expect(flowOf(host)).not.toBeNull()
  expect(urls).toEqual([])
  await press(flowOf(host), 'setup.done')
  expectAbsent(flowOf(host))
  expect(urls).toEqual(['https://api.github.com/repos/acme/proj/releases/latest'])
})

test('off or unanswered: never a request, with setup open or after Done', async () => {
  for (const v of [false, null]) {
    spyFetch()
    const { host } = await mountApp({
      setup: 'auto',
      state: STATES.notInstalled,
      info: WITH_REPO,
      prefs: { ...PREFS, checkupdatesonlaunch: v },
    })
    await press(flowOf(host), 'setup.continue')
    await press(flowOf(host), 'setup.continue')
    await press(flowOf(host), 'setup.done')
    expectAbsent(flowOf(host))
    expect(urls).toEqual([])
  }
})

test('with setup closed and the choice off, mounting sends nothing', async () => {
  spyFetch()
  await mountApp({ state: STATES.full, info: WITH_REPO, prefs: ANSWERED })
  expect(urls).toEqual([])
})

test('checkForUpdate has one importer outside its own tests: useUpdateCheck', () => {
  const root = join(import.meta.dir, '..')
  const hits: string[] = []
  const walk = (dir: string) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = join(dir, e.name)
      if (e.isDirectory()) walk(p)
      else if (/\.[jt]sx?$/.test(e.name) && !/\.test\./.test(e.name) && /\bcheckForUpdate\b/.test(readFileSync(p, 'utf8')))
        hits.push(p.slice(root.length + 1).replace(/\.[jt]sx?$/, ''))
    }
  }
  walk(root)
  expect(hits.sort()).toEqual(['app/useUpdateCheck', 'lib/updates'])
})
