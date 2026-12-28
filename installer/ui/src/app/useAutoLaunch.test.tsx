// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach, afterEach, jest } from 'bun:test'
import { act } from 'react'
import { useAutoLaunch } from './useAutoLaunch'
import { t } from '../i18n'
import { within } from '../testing/render'
import { useDom, logRecorder, openTab } from '../testing/dom'
import { INFO, PREFS, STATES } from '../testing/fixtures'
import { latestReply } from '../testing/releases'

const { renderHook, advance, mountApp, unmount, user } = useDom({ fakeTimers: true })

const { lines, log } = logRecorder()
beforeEach(() => {
  lines.length = 0
})

test('counts down 5 s, then launches once', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch, log }))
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
  expect(lines).toEqual([{ text: t('autolaunch.countdown', { count: 5 }), tone: 'info' }])
})

test('under StrictMode it still announces once, counts from 5 and launches once', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch, log }), { reactStrictMode: true })
  expect(r.result.current.remaining).toBe(5)
  await advance(2000)
  expect(r.result.current.remaining).toBe(3)
  await advance(3000)
  expect(launch).toHaveBeenCalledTimes(1)
  await advance(10_000)
  expect(launch).toHaveBeenCalledTimes(1)
  expect(lines).toEqual([{ text: t('autolaunch.countdown', { count: 5 }), tone: 'info' }])
})

test('cancel stops it and says so once', async () => {
  const launch = jest.fn()
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed: true, launch, log }))
  act(r.result.current.cancel)
  await advance(6000)
  expect(launch).not.toHaveBeenCalled()
  expect(r.result.current.remaining).toBe(null)
  act(r.result.current.cancel)
  expect(lines.map((l) => l.text)).toEqual([t('autolaunch.countdown', { count: 5 }), t('autolaunch.cancelled')])
})

test('not allowed, or not enabled, never starts', async () => {
  const launch = jest.fn()
  for (const opts of [
    { enabled: true, allowed: false },
    { enabled: false, allowed: true },
  ]) {
    const r = renderHook(() => useAutoLaunch({ ...opts, launch, log }))
    await advance(6000)
    expect(r.result.current.remaining).toBe(null)
    r.unmount()
  }
  expect(launch).not.toHaveBeenCalled()
  expect(lines).toEqual([])
})

test('losing permission mid-countdown stops it, and it does not start again in this run', async () => {
  const launch = jest.fn()
  let allowed = true
  const r = renderHook(() => useAutoLaunch({ enabled: true, allowed, launch, log }))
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

let fetchCount = 0
const realFetch = globalThis.fetch
beforeEach(() => {
  fetchCount = 0
  globalThis.fetch = (async () => {
    fetchCount += 1
    return latestReply('v9.9.9')
  }) as unknown as typeof fetch
})
afterEach(() => {
  globalThis.fetch = realFetch
})

const homePanel = (host: HTMLElement) => within(host).getByRole('tabpanel', { name: t('tab.basic') })
const countdown = (host: HTMLElement) =>
  within(homePanel(host))
    .getAllByRole('status')
    .find((el) => el.classList.contains('basic-autolaunch-text'))!
const errorToasts = (host: HTMLElement) => within(host).queryAllByRole('alert')

test('auto-launch needs autolaunchgame === true: null (never answered) shows no countdown', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { load_prefs: () => ({ ...PREFS, autolaunchgame: null }) } })
  await advance(6000)
  expect(host.textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('the countdown is a status line with a Cancel button, and Cancel stops the launch', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
    overrides: { launch_game: () => null },
  })
  expect(countdown(host).textContent).toContain('Starting the game in 5 seconds')
  await user.click(within(homePanel(host)).getByRole('button', { name: t('autolaunch.cancel') }))
  expect(homePanel(host).textContent).not.toContain('Starting the game')
  expect(host.textContent).toContain(t('autolaunch.cancelled'))
  await advance(6000)
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('a full install with auto-launch on starts the game once after the countdown', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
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
  for (const opts of [{ state: STATES.proxyOnly }, { state: STATES.full, launchOption: 'WINEDLLOVERRIDES="dsound=n,b" %command%' }]) {
    const { host, backend: fake } = await mountApp({ ...opts, prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true } })
    await advance(6000)
    expect(host.textContent).not.toContain('Starting the game')
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    unmount(host)
  }
})

test('a last start that was not fully protected never counts down, asks or launches', async () => {
  const session = { session: { kind: 'no_log' as const }, beta_activity: [], activity_counted: true, launch_option_confirmed: false }
  const starts = (['degraded', 'unfinished', 'unsupported_build', 'hooking_failed', 'integrity_failed'] as const).map((outcome) => ({
    ...session,
    last_start: { outcome, secs: 1 },
  }))
  const notActive = {
    session: { kind: 'checked' as const, counted: 1, off: 0, not_active_count: 1, not_active: [], online_refused: false, rows_missing: false },
    beta_activity: [],
    activity_counted: true,
    log_modified_secs: 2,
    launch_option_confirmed: true,
    last_start: { outcome: 'active' as const, secs: 1 },
  }
  for (const lastSession of [...starts, notActive]) {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      lastSession,
      prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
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
  for (const linux_launch_option of [
    () => new Promise(() => {}),
    () => {
      throw 'IO_OTHER'
    },
  ]) {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      info: { ...INFO, os: 'linux' },
      prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
      overrides: { linux_launch_option, launch_game: () => null },
    })
    expect(host.textContent).not.toContain('Starting the game')
    await advance(10_000)
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    unmount(host)
  }
})

test('Linux auto-launch unlocks only with a confirmed session', async () => {
  const linux = { state: STATES.full, launchOption: 'WINEDLLOVERRIDES="dsound=n,b" %command%', prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true } }
  const session = { session: { kind: 'checked' as const, counted: 1, off: 0, not_active_count: 0, not_active: [], online_refused: false, rows_missing: false } }
  let { host, backend: fake } = await mountApp({ ...linux, lastSession: { ...session, launch_option_confirmed: false } })
  await advance(6000)
  expect(host.textContent).not.toContain('Starting the game')
  expect(host.querySelector('.foot-status')!.textContent).toBe(t('footer.installed'))
  expect(fake.callsOf('last_session')).toEqual([{ dir: '/game' }])
  expect(fake.callsOf('launch_game')).toHaveLength(0)
  unmount(host)
  ;({ host, backend: fake } = await mountApp({ ...linux, lastSession: { ...session, launch_option_confirmed: true }, overrides: { launch_game: () => null } }))
  expect(countdown(host).textContent).toContain('Starting the game')
  expect(host.querySelector('.foot-status')!.textContent).toBe(t('footer.protected'))
  await advance(6000)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('a copy started elevated to resume an install never counts down', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install', wait_pid: 9 }),
      install: () => ({ exports_verified: 2 }),
      launch_game: () => null,
    },
  })
  await advance(10_000)
  expect(fake.callsOf('install')).toHaveLength(1)
  expect(host.textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('an install started during the countdown ends it without launching', async () => {
  let finish: (r: unknown) => void = () => {}
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    prefs: { ...PREFS, checkupdatesonlaunch: false, autolaunchgame: true },
    overrides: {
      install: () =>
        new Promise((resolve) => {
          finish = resolve
        }),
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
  finish({ exports_verified: 2 })
  await advance(10_000)
  await openTab(user, host, 'basic')
  expect(homePanel(host).textContent).not.toContain('Starting the game')
  expect(fake.callsOf('launch_game')).toHaveLength(0)
})

test('a missing, corrupt or unwritable preferences.conf blocks nothing', async () => {
  for (const load of [
    () => {
      throw 'NOT_FOUND'
    },
    () => {
      throw 'IO_OTHER:5'
    },
  ]) {
    const { host, backend: fake } = await mountApp({
      state: STATES.full,
      info: { ...INFO, update_repo: 'o/n' },
      overrides: {
        load_prefs: load,
        save_prefs: () => {
          throw 'ACCESS_DENIED'
        },
      },
    })
    await advance(6000)
    expect(within(host).getByRole('tab', { name: t('tab.basic') })).toBeTruthy()
    expect(fetchCount).toBe(0)
    expect(fake.callsOf('launch_game')).toHaveLength(0)
    expect(errorToasts(host).length).toBeLessThanOrEqual(1)
    unmount(host)
  }
})

test('check-on-launch on with a repository checks once at start-up', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    info: { ...INFO, version: '0.0.1', update_repo: 'o/n' },
    prefs: { ...PREFS, checkupdatesonlaunch: true },
  })
  await advance(100)
  expect(fetchCount).toBe(1)
  expect(host.textContent).toContain('Version v9.9.9 is available.')
})
