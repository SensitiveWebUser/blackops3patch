// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, jest } from 'bun:test'
import { act } from 'react'
import { useAutoLaunch } from './useAutoLaunch'
import { t } from '../i18n'
import { setDialogApi } from '../lib/ipc'
import { fireEvent, within } from '../testing/render'
import { useDom, spyFetch, expectSame, openTab } from '../testing/dom'
import { fails } from '../testing/fakeBackend'
import { INFO, PREFS, STATES, AUTO_LAUNCH, LAUNCH_OPTION, checkedReport } from '../testing/fixtures'

const { renderHook, advance, mountApp, unmount, user } = useDom({ fakeTimers: true })

test('counts down 5 s, then launches once', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch }))
  expect(r.result.current.remaining).toBe(5)
  await advance(1000)
  expect(r.result.current.remaining).toBe(4)
  await advance(3999)
  expect(launch).not.toHaveBeenCalled()
  await advance(1)
  expect(launch).toHaveBeenCalledTimes(1)
  expect(r.result.current.remaining).toBe(null)
  await advance(10_000)
  expect(launch).toHaveBeenCalledTimes(1)
})

test('under StrictMode it counts from 5 and launches once', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch }), { reactStrictMode: true })
  expect(r.result.current.remaining).toBe(5)
  await advance(2000)
  expect(r.result.current.remaining).toBe(3)
  await advance(3000)
  expect(launch).toHaveBeenCalledTimes(1)
  await advance(10_000)
  expect(launch).toHaveBeenCalledTimes(1)
})

test('cancel stops it', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch }))
  act(r.result.current.cancel)
  await advance(6000)
  expect(launch).not.toHaveBeenCalled()
  expect(r.result.current.remaining).toBe(null)
  act(r.result.current.cancel)
  expect(r.result.current.cancelled).toBe(true)
})

test('Escape cancels a countdown once, and does nothing without one', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch }))
  await user.keyboard('a')
  expect([r.result.current.remaining, r.result.current.cancelled]).toEqual([5, false])
  await user.keyboard('{Escape}{Escape}')
  expect([r.result.current.remaining, r.result.current.cancelled]).toEqual([null, true])
  await advance(6000)
  expect(launch).not.toHaveBeenCalled()
  const idle = renderHook(() => useAutoLaunch({ enabled: false, allowed: true, launch }))
  await user.keyboard('{Escape}')
  expect(idle.result.current.cancelled).toBe(false)
})

test('not allowed, or not enabled, never starts', async () => {
  const launch = jest.fn()
  for (const opts of [
    { enabled: true, allowed: false },
    { enabled: false, allowed: true },
  ]) {
    const r = renderHook(() => useAutoLaunch({ ...opts, launch }))
    await advance(6000)
    expect(r.result.current.remaining).toBe(null)
    r.unmount()
  }
  expect(launch).not.toHaveBeenCalled()
})

test('losing permission mid-countdown stops it, and it does not start again in this run', async () => {
  const launch = jest.fn()
  let allowed = true
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed, launch }))
  await advance(2000)
  allowed = false
  r.rerender()
  expect(r.result.current.remaining).toBe(null)
  allowed = true
  r.rerender()
  await advance(10_000)
  expect(launch).not.toHaveBeenCalled()
  expect(r.result.current.remaining).toBe(null)
})

const homePanel = (host: HTMLElement) => within(host).getByRole('tabpanel', { name: t('tab.basic') })
const countdown = (host: HTMLElement) =>
  within(homePanel(host))
    .getByRole('button', { name: t('action.cancel') })
    .closest<HTMLElement>('.basic-strip')!
const liveWords = (host: HTMLElement) =>
  within(homePanel(host))
    .getAllByRole('status')
    .map((el) => el.textContent)
const errorToasts = (host: HTMLElement) => within(host).queryAllByRole('alert')

test('auto-launch needs autolaunchgame === true: null (never answered) shows no countdown', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { load_prefs: () => ({ ...PREFS, autolaunchgame: null }) } })
  await advance(6000)
  expect(host.textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('the countdown has a Cancel button, and Cancel stops the launch and leaves focus on the tab', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    overrides: { launch_game: () => null },
  })
  expect(countdown(host).textContent).toContain('Starting the game in 5 seconds')
  await user.click(within(homePanel(host)).getByRole('button', { name: t('action.cancel') }))
  expect(homePanel(host).textContent).not.toContain('Starting the game')
  expect(liveWords(host)).toContain(t('autolaunch.cancelled'))
  expectSame(document.activeElement, within(host).getByRole('tab', { name: t('tab.basic') }))
  await advance(6000)
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('the countdown is said once, not every second', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: AUTO_LAUNCH, overrides: { launch_game: () => null } })
  const said = liveWords(host)
  expect(said).toContain(t('autolaunch.started', { count: 5 }))
  await advance(2000)
  expect(countdown(host).textContent).toContain('Starting the game in 3 seconds')
  expect(liveWords(host)).toEqual(said)
})

test('Escape closes an open tip first, and only the next one cancels the countdown', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: AUTO_LAUNCH, overrides: { launch_game: () => null } })
  const tip = within(homePanel(host)).getByRole('button', { name: t('info.more', { topic: t('online.playerName') }) })
  await user.hover(tip)
  await advance(500)
  expect(within(document.body).queryAllByRole('tooltip')).toHaveLength(1)
  await user.keyboard('{Escape}')
  await advance(500)
  expect(within(document.body).queryAllByRole('tooltip')).toHaveLength(0)
  expect(homePanel(host).textContent).toContain('Starting the game')
  await user.keyboard('{Escape}')
  expect(homePanel(host).textContent).not.toContain('Starting the game')
})

test('a full install with auto-launch on starts the game once after the countdown', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    overrides: { launch_game: () => null },
  })
  await advance(4999)
  expect(fake.callsOf('launch_game')).toHaveLength(0)
  await advance(1)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
  await advance(10_000)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('no countdown runs while the setup flow is open', async () => {
  const { backend: fake } = await mountApp({
    setup: 'auto',
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: null, autolaunchgame: true },
    overrides: { launch_game: () => null },
  })
  expect(fake.callsOf('launch_game')).toHaveLength(0)
  await advance(6000)
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('a folder that is not fully protected never counts down, and neither does unconfirmed Linux', async () => {
  for (const opts of [{ state: STATES.proxyOnly }, { state: STATES.full, launchOption: LAUNCH_OPTION }]) {
    const { host, backend: fake } = await mountApp({ ...opts, prefs: AUTO_LAUNCH })
    await advance(6000)
    expect(host.textContent).not.toContain('Starting the game')
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    unmount(host)
  }
})

test('a last start that was not fully protected never counts down, asks or launches', async () => {
  const session = { session: { kind: 'no_log' as const }, launch_option_confirmed: false }
  const starts = (['degraded', 'unfinished', 'unsupported_build', 'hooking_failed', 'integrity_failed'] as const).map((outcome) => ({
    ...session,
    last_start: { outcome, secs: 1 },
  }))
  const notActive = checkedReport({ not_active_count: 1 }, { log_modified_secs: 2, last_start: { outcome: 'active', secs: 1 } })
  for (const lastSession of [...starts, notActive]) {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      lastSession,
      prefs: AUTO_LAUNCH,
      overrides: { launch_game: () => null },
    })
    expect(host.textContent).not.toContain('Starting the game')
    await advance(6000)
    expect(fake.lastConfirmText()).toBe(null)
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    unmount(host)
  }
})

test('Linux auto-launch waits for the platform check, and a failed check never starts it', async () => {
  for (const linux_launch_option of [() => new Promise(() => {}), fails('IO_OTHER')]) {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      info: { ...INFO, os: 'linux' },
      prefs: AUTO_LAUNCH,
      overrides: { linux_launch_option, launch_game: () => null },
    })
    expect(host.textContent).not.toContain('Starting the game')
    await advance(10_000)
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    unmount(host)
  }
})

test('Linux auto-launch unlocks only with a confirmed session', async () => {
  const linux = { state: STATES.full, launchOption: LAUNCH_OPTION, prefs: AUTO_LAUNCH }
  let { host, backend: fake } = await mountApp({ ...linux, lastSession: checkedReport({}, { launch_option_confirmed: false }) })
  await advance(6000)
  expect(host.textContent).not.toContain('Starting the game')
  expect(host.querySelector('.basic-status-title')!.textContent).toBe(t('status.installed'))
  expect(fake.callsOf('last_session')).toEqual([{ dir: '/game' }])
  expect(fake.callsOf('launch_game')).toHaveLength(0)
  unmount(host)
  ;({ host, backend: fake } = await mountApp({ ...linux, lastSession: checkedReport(), overrides: { launch_game: () => null } }))
  expect(countdown(host).textContent).toContain('Starting the game')
  expect(host.querySelector('.basic-status-title')!.textContent).toBe(t('status.protected'))
  await advance(6000)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('a copy started elevated to resume an install never counts down', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install' }),
      install: () => ({}),
      launch_game: () => null,
    },
  })
  await advance(10_000)
  expect(fake.callsOf('install')).toHaveLength(1)
  expect(host.textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('an install started during the countdown ends it without launching', async () => {
  const finish = Promise.withResolvers<unknown>()
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    overrides: {
      install: () => finish.promise,
      launch_game: () => null,
    },
  })
  expect(countdown(host).textContent).toContain('Starting the game')
  await advance(2000)
  await openTab(user, host, 'advanced')
  await user.click(within(within(host).getByRole('tabpanel')).getByRole('button', { name: t('action.repair') }))
  await advance(6000)
  expect(fake.callsOf('install')).toHaveLength(1)
  expect(fake.callsOf('launch_game')).toHaveLength(0)
  finish.resolve({})
  await advance(10_000)
  await openTab(user, host, 'basic')
  expect(homePanel(host).textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('the game does not start behind an open Clear all question', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    modAnswers: [{ sha256: 'ab'.repeat(32), answer: 'allow', name: 'x.dll' }],
    overrides: { launch_game: () => null },
  })
  setDialogApi({ open: async () => null, confirm: () => new Promise(() => {}) })
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: t('mods.clearAll') }))
  await advance(7000)
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('a missing or corrupt preferences.conf blocks nothing', async () => {
  const urls = spyFetch()
  for (const load of [fails('NOT_FOUND'), fails('IO_OTHER:5')]) {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      info: { ...INFO, update_repo: 'o/n' },
      overrides: { load_prefs: load },
    })
    await advance(6000)
    expect(within(host).getByRole('tab', { name: t('tab.basic') })).toBeTruthy()
    expect(urls).toEqual([])
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    expect(errorToasts(host)).toHaveLength(1)
    unmount(host)
  }
})

test('preferences that are read late do not start the game', async () => {
  const saved = AUTO_LAUNCH
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { load_prefs: fails('IO_OTHER:32') } })
  fake.on('load_prefs', () => saved)
  await openTab(user, host, 'advanced')
  fireEvent.change(within(host).getByLabelText(t('settings.theme')), { target: { value: 'dark' } })
  await advance(0)
  await advance(6000)
  expect(fake.prefSaves).toEqual([{ ...saved, theme: 'dark' }])
  expect(fake.callsOf('launch_game')).toEqual([])
})
