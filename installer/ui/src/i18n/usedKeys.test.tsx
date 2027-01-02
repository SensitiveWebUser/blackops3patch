// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach, afterEach } from 'bun:test'
import * as ipc from '../lib/ipc'
import { setMissingKeyHandler, t } from './index'
import { within } from '../testing/render'
import { useDom, spyFetch, openTab, statusCard } from '../testing/dom'
import { fails } from '../testing/fakeBackend'
import { INFO, STATES } from '../testing/fixtures'

const { mountApp, settle, advance, user } = useDom({ fakeTimers: true })

let missed: Set<string>
beforeEach(() => {
  missed = new Set()
  setMissingKeyHandler((k) => missed.add(k))
})
afterEach(() => setMissingKeyHandler(null))

for (const [name, state] of Object.entries(STATES)) {
  test(`every key rendered for ${name}, on every tab, exists in en.ts`, async () => {
    const { host } = await mountApp({ state, located: name === 'noFolder' ? null : '/game' })
    for (const tab of within(host).getAllByRole('tab')) {
      await user.click(tab)
      await settle()
    }
    expect([...missed]).toEqual([])
  })
}

test('every key shown for the install, uninstall, update, save and launch failures exists in en.ts', async () => {
  spyFetch(async () => {
    throw new TypeError('offline')
  })
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    info: { ...INFO, update_repo: 'o/n' },
    overrides: {
      install: fails(ipc.NEEDS_ELEVATION),
      elevate: () => false,
      uninstall: fails('locked'),
      save_config: fails('disk full'),
      launch_game: fails('no steam'),
    },
  })
  fake.confirmAnswers(true)
  await openTab(user, host, 'advanced')
  for (const name of [t('action.repair'), t('install.uninstall')]) await user.click(within(within(host).getByRole('tabpanel')).getByRole('button', { name }))
  await user.click(within(host).getByRole('button', { name: t('action.checkNow') }))
  await openTab(user, host, 'basic')
  await user.click(within(host).getByRole('switch', { name: t('online.friendsOnly') }))
  await advance(750)
  await user.click(within(statusCard(host)).getByRole('button', { name: t('action.play') }))
  expect(fake.callsOf('elevate').length).toBe(1)
  expect(fake.callsOf('uninstall').length).toBe(1)
  expect(fake.callsOf('save_config').length).toBe(1)
  expect(fake.callsOf('launch_game').length).toBe(1)
  expect(host.textContent).toContain(t('failed.launch'))
  expect(host.textContent).toContain(t('settings.notSaved', { reason: t('error.UNKNOWN', { detail: 'disk full' }) }))
  expect(host.textContent).toContain(t('update.failed', { reason: t('error.UPDATE_NETWORK') }))
  expect([...missed]).toEqual([])
})
