// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import { t } from '../i18n'
import { within } from '../testing/render'
import { useDom, expectAbsent, expectSame } from '../testing/dom'
import { ANSWERED, CFG, STATES } from '../testing/fixtures'
import type { InstallState, LastSessionReport } from '../lib/ipc'

const { mountApp, settle, advance, unmount, user } = useDom({ fakeTimers: true })

const AUTO = { ...ANSWERED, autolaunchgame: true }
const GONE: InstallState = { ...STATES.full, is_game_dir: false, game_build: null }
const card = (host: HTMLElement) => host.querySelector<HTMLElement>('.basic-status')!
const play = (host: HTMLElement) => within(card(host)).queryByRole('button', { name: t('action.play') })
const comeBack = async (backend: { focusWindow: (...changes: boolean[]) => void }) => {
  act(() => backend.focusWindow(false, true))
  await settle()
}

test('Play sends the folder, and a refused version shows the notice instead of Play', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  backend.on('launch_game', () => {
    throw 'GAME_VERSION_UNSUPPORTED'
  })
  backend.on('install_state', () => STATES.unsupported)
  await user.click(play(host)!)
  expect(backend.callsOf('launch_game')).toEqual([{ dir: '/game' }])
  expect(card(host).querySelector('.build-warn')!.textContent).toContain(t('build.unsupportedTitle'))
  expect(host.textContent).toContain(t('error.GAME_VERSION_UNSUPPORTED'))
  expect(host.textContent).not.toContain(t('status.launching'))
  expectAbsent(play(host))
})

test('an unreadable game file can be retried with Play, and a good read launches', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  let state: InstallState = STATES.unreadable
  backend.on('install_state', () => state)
  backend.on('launch_game', () => {
    if (!state.game_build) throw 'GAME_VERSION_UNREADABLE'
    return null
  })
  await user.click(play(host)!)
  expect(card(host).dataset.tone).toBe('warn')
  expect(card(host).textContent).toContain(t('build.unreadable'))
  state = STATES.full
  await user.click(play(host)!)
  expect(backend.callsOf('launch_game')).toHaveLength(2)
  expect(card(host).dataset.tone).toBe('ok')
  expect(card(host).textContent).toContain(t('status.launching'))
})

test('an automatic launch of an updated game ends at the notice', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: AUTO })
  backend.on('launch_game', () => {
    throw 'GAME_VERSION_UNSUPPORTED'
  })
  backend.on('install_state', () => STATES.unsupported)
  await advance(20_000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
  expect(card(host).querySelector('.build-warn')).not.toBe(null)
})

test('coming back to the window reads the version again and never shows the checking state', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  let answer: (s: InstallState) => void = () => {}
  backend.on(
    'install_state',
    () =>
      new Promise((resolve) => {
        answer = resolve
      }),
  )
  await comeBack(backend)
  expect(backend.callsOf('install_state')).toHaveLength(2)
  expect(card(host).dataset.tone).toBe('ok')
  answer(STATES.unsupported)
  await settle()
  expect(card(host).dataset.tone).toBe('danger')
  expectAbsent(play(host))
  await advance(60_000)
  expect(backend.callsOf('install_state')).toHaveLength(2)
})

test('coming back keeps what is being typed, and it is still saved', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED, cfg: CFG })
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'Newname')
  await comeBack(backend)
  expectSame(within(host).getByLabelText(t('online.playerName')), name)
  expectSame(document.activeElement, name)
  expect(name.value).toBe('Newname')
  expect(backend.saves).toEqual([])
  expect(backend.callsOf('load_config')).toHaveLength(1)
  await advance(750)
  expect(backend.saves.map((s) => s.cfg.playername)).toEqual(['Newname'])
})

test('coming back during a countdown leaves it running', async () => {
  const { backend } = await mountApp({ state: STATES.full, prefs: AUTO, overrides: { launch_game: () => null } })
  await advance(2000)
  await comeBack(backend)
  await advance(3000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
})

const confirmedSession: LastSessionReport = {
  session: { kind: 'checked', at: null, counted: 1, off: 0, not_active_count: 0, not_active: [], online_refused: false, rows_missing: false },
  beta_activity: [],
  activity_counted: true,
  log_modified_secs: null,
  installed_secs: null,
  last_start: null,
  launch_option_confirmed: true,
}

test('coming back never starts the game, even when that read is what allows it', async () => {
  const linux = { launchOption: 'WINEDLLOVERRIDES="dsound=n,b" %command%', lastSession: { ...confirmedSession, launch_option_confirmed: false } }
  for (const opts of [{ state: STATES.full, ...linux }, { state: STATES.unreadable }]) {
    const { host, backend } = await mountApp({ ...opts, prefs: AUTO, overrides: { launch_game: () => null } })
    backend.on('install_state', () => STATES.full)
    backend.on('last_session', () => confirmedSession)
    await comeBack(backend)
    expect(card(host).dataset.tone).toBe('ok')
    await advance(20_000)
    expect(backend.callsOf('launch_game')).toEqual([])
    unmount(host)
  }
})

test('a game file that is gone for a moment, as while Steam updates it, is not a wrong folder', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  backend.on('install_state', () => GONE)
  await comeBack(backend)
  expect(card(host).textContent).toContain(t('build.unreadable'))
  expect(host.textContent).not.toContain(t('settings.notGameFolder'))
  expect(host.textContent).toContain(t('settings.updating'))
  expect(within(host).getByLabelText<HTMLInputElement>(t('online.playerName')).disabled).toBe(true)
  backend.on('install_state', () => STATES.full)
  await comeBack(backend)
  expect(card(host).dataset.tone).toBe('ok')
})

test('a failed last start still asks before Play when Steam was updating the game', async () => {
  for (const [outcome, asks] of [
    ['unsupported_build', true],
    ['active', false],
  ] as const) {
    let state: InstallState = GONE
    const session: LastSessionReport = { ...confirmedSession, last_start: { outcome, secs: 1 } }
    const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED, lastSession: session, confirms: asks ? [false] : [], overrides: { launch_game: () => null } })
    backend.on('install_state', () => state)
    backend.on('last_session', () => (state.is_game_dir ? session : null))
    await comeBack(backend)
    expect(card(host).textContent).toContain(t('build.unreadable'))
    state = STATES.full
    await user.click(play(host)!)
    await settle()
    expect(backend.callsOf('launch_game')).toHaveLength(asks ? 0 : 1)
    unmount(host)
  }
})

test('a setting that could not be saved during an update is saved after it', async () => {
  let state: InstallState = STATES.full
  const { host, backend } = await mountApp({ state, prefs: ANSWERED, cfg: CFG })
  backend.on('install_state', () => state)
  backend.on('save_config', () => {
    if (!state.is_game_dir) throw 'NOT_A_GAME_DIR'
    return null
  })
  const name = within(host).getByLabelText<HTMLInputElement>(t('online.playerName'))
  await user.clear(name)
  await user.type(name, 'Newname')
  state = GONE
  await advance(750)
  await comeBack(backend)
  expect(name.disabled).toBe(true)
  expect(backend.saves).toHaveLength(1)
  state = STATES.full
  await comeBack(backend)
  expect(backend.saves.map((s) => s.cfg.playername)).toEqual(['Newname', 'Newname'])
})

test('a game that stays gone offers another folder', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  backend.on('install_state', () => GONE)
  await comeBack(backend)
  expect(within(host).getAllByRole('button', { name: t('action.chooseFolder') }).length).toBeGreaterThan(0)
})

test('the focus the window gets as it opens does not stop the automatic launch', async () => {
  let platform: (v: null) => void = () => {}
  const { backend } = await mountApp({
    state: STATES.full,
    prefs: AUTO,
    overrides: {
      launch_game: () => null,
      linux_launch_option: () =>
        new Promise((resolve) => {
          platform = resolve
        }),
    },
  })
  act(() => backend.focusWindow(true))
  await settle()
  expect(backend.callsOf('install_state')).toHaveLength(1)
  await advance(10_000)
  expect(backend.callsOf('launch_game')).toEqual([])
  platform(null)
  await settle()
  await advance(6000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
})

test('Play is not followed by an automatic launch once the game file reads well again', async () => {
  const { host, backend } = await mountApp({ state: STATES.unreadable, prefs: AUTO, overrides: { launch_game: () => null } })
  backend.on('install_state', () => STATES.full)
  await user.click(play(host)!)
  await advance(10_000)
  await advance(10_000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
})

test('no folder, no read; and an unmounted app stops listening', async () => {
  const { host, backend } = await mountApp({ state: STATES.noFolder, located: null })
  await comeBack(backend)
  expect(backend.callsOf('install_state')).toEqual([])
  expect(backend.focusListeners()).toBe(1)
  unmount(host)
  await settle()
  expect(backend.focusListeners()).toBe(0)
})
