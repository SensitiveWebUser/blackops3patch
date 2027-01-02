// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../i18n/en'
import { within } from '../testing/render'
import { useDom, expectAbsent, spyFetch } from '../testing/dom'
import { INFO, PREFS, STATES, ANSWERED } from '../testing/fixtures'
import { shippedSources } from '../testing/sources'

const { mountApp, user } = useDom({ fakeTimers: true })

const WITH_REPO = { ...INFO, update_repo: 'acme/proj' }

const flowOf = (host: HTMLElement) => host.querySelector<HTMLElement>('.setup')
const press = (root: HTMLElement | null, key: 'setup.continue' | 'setup.notNow') => user.click(within(root!).getByRole('button', { name: en[key] }))

test('opted in, setup open: no request until Not now, then exactly one', async () => {
  const urls = spyFetch()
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
  await press(flowOf(host), 'setup.notNow')
  expectAbsent(flowOf(host))
  expect(urls).toEqual(['https://api.github.com/repos/acme/proj/releases/latest'])
})

test('off or unanswered: never a request, with setup open or after Not now', async () => {
  for (const v of [false, null]) {
    const urls = spyFetch()
    const { host } = await mountApp({
      setup: 'auto',
      state: STATES.notInstalled,
      info: WITH_REPO,
      prefs: { ...PREFS, checkupdatesonlaunch: v },
    })
    await press(flowOf(host), 'setup.continue')
    await press(flowOf(host), 'setup.continue')
    await press(flowOf(host), 'setup.notNow')
    expectAbsent(flowOf(host))
    expect(urls).toEqual([])
  }
})

test('with setup closed and the choice off, mounting sends nothing', async () => {
  const urls = spyFetch()
  await mountApp({ state: STATES.full, info: WITH_REPO, prefs: ANSWERED })
  expect(urls).toEqual([])
})

test('checkForUpdate has one importer outside its own tests: useUpdateCheck', async () => {
  const users = (await shippedSources()).filter(({ text }) => /\bcheckForUpdate\b/.test(text))
  expect(users.map(({ file }) => file).sort()).toEqual(['app/useUpdateCheck.ts', 'lib/updates.ts'])
})
