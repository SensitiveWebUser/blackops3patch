// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import en from '../i18n/en'
import { within } from '../testing/render'
import { useDom, expectAbsent, openTab, asFetch } from '../testing/dom'
import { SAVE_WAIT_MS } from './useSettings'
import { CFG, INFO, STATES } from '../testing/fixtures'

const { mountApp, unmount, advance, settle, user } = useDom({ fakeTimers: true })

const CASES: [keyof typeof STATES, string | null, string][] = [
  ['noFolder', null, en['settings.needFolder']],
  ['notGameDir', '/x', en['settings.notGameFolder']],
  ['wrongFolder', '/x', en['settings.notGameFolder']],
]

test.each(CASES)('%s: the whole settings form is locked, with one sentence, and nothing is saved', async (s, located, why) => {
  const { host, backend: fake } = await mountApp({ state: STATES[s], located })
  for (const [tab, said] of [
    ['Basic', 1],
    ['Advanced', 1],
  ] as const) {
    await user.click(within(host).getByRole('tab', { name: tab }))
    const p = within(host).getByRole('tabpanel')
    const confInputs = [...p.querySelectorAll('input')].filter((i) => !i.closest('[data-pref]') && !i.readOnly)
    expect(confInputs.length).toBeGreaterThan(0)
    expect(confInputs.filter((i) => !i.disabled).map((i) => `${tab}: ${i.outerHTML}`)).toEqual([])
    expect((p.textContent ?? '').split(why).length - 1).toBe(said)
  }
  expect(within(host).getByLabelText<HTMLInputElement>('Language').disabled).toBe(false)
  expect(within(host).getByLabelText<HTMLInputElement>(en['settings.checkOnLaunch']).disabled).toBe(false)
  await advance(2000)
  expect(fake.callsOf('save_config')).toHaveLength(0)
  unmount(host)
})

test('a game folder without the patch is editable, and says nothing about a lock', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notInstalled })
  await user.click(within(host).getByRole('tab', { name: 'Basic' }))
  const p = within(host).getByRole('tabpanel')
  expectAbsent(p.querySelector('.pane-lock'))
  const name = within(p).getByLabelText<HTMLInputElement>(en['online.playerName'])
  expect(name.disabled).toBe(false)
  await user.clear(name)
  await user.type(name, 'Zed')
  await advance(750)
  expect(fake.callsOf('save_config')).toHaveLength(1)
})

test('the settings form is locked while an uninstall runs, and nothing is saved', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, confirms: [true], overrides: { uninstall: () => new Promise(() => {}) } })
  await user.click(within(host).getByRole('tab', { name: 'Advanced' }))
  await user.click(within(host).getByRole('button', { name: en['install.uninstall'] }))
  expect(fake.callsOf('uninstall')).toHaveLength(1)
  await user.click(within(host).getByRole('tab', { name: 'Basic' }))
  const p = within(host).getByRole('tabpanel')
  expect(within(p).getByLabelText<HTMLInputElement>(en['online.playerName']).disabled).toBe(true)
  expect(p.textContent).toContain(en['settings.uninstalling'])
  await advance(2000)
  expect(fake.callsOf('save_config')).toHaveLength(0)
  unmount(host)
})

test('a conf that cannot be read locks the form, installs without writing it, and Try again unlocks', async () => {
  const { host, backend: fake } = await mountApp({
    state: { ...STATES.notInstalled, conf_exists: false },
    overrides: {
      load_config: () => {
        throw 'ACCESS_DENIED'
      },
      install: () => ({ exports_verified: 2 }),
    },
  })
  const name = () => within(host).getByLabelText<HTMLInputElement>(en['online.playerName'])
  for (const tab of ['Advanced', 'Basic']) {
    await user.click(within(host).getByRole('tab', { name: tab }))
    expect(within(host).getByRole('tabpanel').textContent).toContain(en['settings.unread'])
  }
  expect(name().disabled).toBe(true)
  await user.click(within(host).getByRole('button', { name: en['action.install'] }))
  expect(fake.callsOf('install')).toHaveLength(1)
  expect(fake.saves).toEqual([])

  fake.on('load_config', () => ({ ...CFG, playername: 'Mine' }))
  await user.click(within(host).getByRole('button', { name: en['action.retry'] }))
  expect(name().disabled).toBe(false)
  expect(name().value).toBe('Mine')
  expect(host.textContent).not.toContain(en['settings.unread'])
})

test("while a newly picked folder's conf is read the form is locked, and an install does not write the last folder's values", async () => {
  let answer: (cfg: typeof CFG) => void = () => {}
  const { host, backend: fake } = await mountApp({
    state: { ...STATES.notInstalled, conf_exists: false },
    picked: '/b',
    overrides: {
      load_config: ({ dir }) =>
        dir === '/b'
          ? new Promise((r) => {
              answer = r
            })
          : { ...CFG, playername: 'A', networkpassword: 'secret' },
      install: () => ({ exports_verified: 2 }),
    },
  })
  const name = () => within(host).getByLabelText<HTMLInputElement>(en['online.playerName'])
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: en['action.browse'] }))
  await settle()
  await openTab(user, host, 'basic')
  expect(host.textContent).toContain(en['settings.loading'])
  expect(name().disabled).toBe(true)
  await user.click(within(host).getByRole('button', { name: en['action.install'] }))
  expect(fake.callsOf('install')).toEqual([{ dir: '/b' }])
  expect(fake.saves).toEqual([])

  await act(async () => answer({ ...CFG, playername: 'B' }))
  await settle()
  expect(host.textContent).not.toContain(en['settings.loading'])
  expect(name().disabled).toBe(false)
  expect(name().value).toBe('B')
})

test("a save to the last folder that never ends leaves the new folder's form locked with Try again, not reading for ever", async () => {
  const { host } = await mountApp({ state: STATES.full, picked: '/local', overrides: { save_config: () => new Promise(() => {}) } })
  await user.click(within(host).getByRole('switch', { name: en['online.friendsOnly'] }))
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: en['action.browse'] }))
  await settle()
  await openTab(user, host, 'basic')
  expect(host.textContent).toContain(en['settings.loading'])
  await advance(SAVE_WAIT_MS)
  expect(host.textContent).not.toContain(en['settings.loading'])
  expect(within(within(host).getByRole('tabpanel')).getByRole('button', { name: en['action.retry'] })).toBeTruthy()
  expect(host.textContent).toContain(en['error.SAVE_UNFINISHED'])
})

const files = (host: HTMLElement) => within(within(host).getByRole('group', { name: en['install.filesTitle'] }))
const dedicated = (host: HTMLElement) => within(host).getByRole<HTMLInputElement>('switch', { name: en['online.allowDedicated'] })

test('an update check that ends during an uninstall does not unlock the form', async () => {
  const realFetch = globalThis.fetch
  let endCheck = () => {}
  globalThis.fetch = asFetch(
    () =>
      new Promise((_, reject) => {
        endCheck = () => reject(new TypeError('offline'))
      }),
  )
  try {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      info: { ...INFO, update_repo: 'o/n' },
      confirms: [true],
      overrides: { uninstall: () => new Promise(() => {}) },
    })
    await openTab(user, host, 'advanced')
    await user.click(within(host).getByRole('button', { name: en['action.checkNow'] }))
    await user.click(files(host).getByRole('button', { name: en['install.uninstall'] }))
    expect(fake.callsOf('uninstall')).toHaveLength(1)
    await act(async () => endCheck())
    await settle()
    expect(host.textContent).toContain(en['error.UPDATE_NETWORK'])
    expect(dedicated(host).disabled).toBe(true)
  } finally {
    globalThis.fetch = realFetch
  }
})

test('while one action runs the others are disabled, and usable again once it ends', async () => {
  let endInstall: (r: unknown) => void = () => {}
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    overrides: {
      install: () =>
        new Promise((r) => {
          endInstall = r
        }),
      uninstall: () => new Promise(() => {}),
    },
  })
  await openTab(user, host, 'advanced')
  await user.click(files(host).getByRole('button', { name: en['action.repair'] }))
  const others = () => [
    files(host).getByRole<HTMLButtonElement>('button', { name: en['install.uninstall'] }),
    within(host).getByRole<HTMLButtonElement>('button', { name: en['action.browse'] }),
  ]
  expect(others().map((b) => [b.disabled, b.hasAttribute('data-loading')])).toEqual([
    [true, false],
    [true, false],
  ])
  await act(async () => endInstall({ exports_verified: 2 }))
  await settle()
  expect(others().map((b) => b.disabled)).toEqual([false, false])

  fake.confirmAnswers(true)
  await user.click(files(host).getByRole('button', { name: en['install.uninstall'] }))
  expect(fake.callsOf('uninstall')).toHaveLength(1)
  expect(dedicated(host).disabled).toBe(true)
})
