// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import { t } from '../i18n'
import { within } from '../testing/render'
import { useDom, expectAbsent, expectSame, panelOf, comeBack, statusCard, field } from '../testing/dom'
import { fails } from '../testing/fakeBackend'
import { ANSWERED, CFG, STATES, AUTO_LAUNCH, LAUNCH_OPTION, checkedReport } from '../testing/fixtures'
import type { InstallState } from '../lib/ipc'

const { mountApp, settle, advance, unmount, user } = useDom({ fakeTimers: true })

const GONE: InstallState = { ...STATES.full, is_game_dir: false, game_build: null }
const play = (host: HTMLElement) => within(statusCard(host)).queryByRole('button', { name: t('action.play') })

test('Play sends the folder, and a refused version shows the notice instead of Play', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  backend.on('launch_game', fails('GAME_VERSION_UNSUPPORTED'))
  backend.on('install_state', () => STATES.unsupported)
  await user.click(play(host)!)
  expect(backend.callsOf('launch_game')).toEqual([{ dir: '/game' }])
  expect(statusCard(host).textContent).toContain(t('build.unsupportedTitle'))
  expect(statusCard(host).querySelector('.build-warn')).not.toBeNull()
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
  expect(statusCard(host).dataset.tone).toBe('warn')
  expect(statusCard(host).textContent).toContain(t('build.unreadable'))
  state = STATES.full
  await user.click(play(host)!)
  expect(backend.callsOf('launch_game')).toHaveLength(2)
  expect(statusCard(host).dataset.tone).toBe('ok')
  expect(statusCard(host).textContent).toContain(t('status.launching'))
})

test('an automatic launch of an updated game ends at the notice', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: AUTO_LAUNCH })
  backend.on('launch_game', fails('GAME_VERSION_UNSUPPORTED'))
  backend.on('install_state', () => STATES.unsupported)
  await advance(20_000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
  expect(statusCard(host).querySelector('.build-warn')).not.toBe(null)
})

test('coming back to the window reads the version again and never shows the checking state', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const answer = Promise.withResolvers<InstallState>()
  backend.on('install_state', () => answer.promise)
  await comeBack(backend)
  expect(backend.callsOf('install_state')).toHaveLength(2)
  expect(statusCard(host).dataset.tone).toBe('ok')
  answer.resolve(STATES.unsupported)
  await settle()
  expect(statusCard(host).dataset.tone).toBe('danger')
  expectAbsent(play(host))
  await advance(60_000)
  expect(backend.callsOf('install_state')).toHaveLength(2)
})

test('coming back keeps what is being typed, and it is still saved', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED, cfg: CFG })
  const name = field(host, t('online.playerName'))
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
  const { backend } = await mountApp({ state: STATES.full, prefs: AUTO_LAUNCH, overrides: { launch_game: () => null } })
  await advance(2000)
  await comeBack(backend)
  await advance(3000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
})

test('coming back never starts the game, even when that read is what allows it', async () => {
  const linux = { launchOption: LAUNCH_OPTION, lastSession: checkedReport({}, { launch_option_confirmed: false }) }
  for (const opts of [{ state: STATES.full, ...linux }, { state: STATES.unreadable }]) {
    const { host, backend } = await mountApp({ ...opts, prefs: AUTO_LAUNCH, overrides: { launch_game: () => null } })
    backend.on('install_state', () => STATES.full)
    backend.on('last_session', () => checkedReport())
    await comeBack(backend)
    expect(statusCard(host).dataset.tone).toBe('ok')
    await advance(20_000)
    expect(backend.callsOf('launch_game')).toEqual([])
    unmount(host)
  }
})

test('a game file that is gone for a moment, as while Steam updates it, is not a wrong folder', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  backend.on('install_state', () => GONE)
  await comeBack(backend)
  expect(statusCard(host).textContent).toContain(t('build.unreadable'))
  expect(host.textContent).not.toContain(t('settings.notGameFolder'))
  expect(host.textContent).toContain(t('settings.updating'))
  expect(field(host, t('online.playerName')).disabled).toBe(true)
  backend.on('install_state', () => STATES.full)
  await comeBack(backend)
  expect(statusCard(host).dataset.tone).toBe('ok')
})

test('a failed last start still asks before Play when Steam was updating the game', async () => {
  for (const [outcome, asks] of [
    ['unsupported_build', true],
    ['active', false],
  ] as const) {
    let state: InstallState = GONE
    const session = checkedReport({}, { last_start: { outcome, secs: 1 } })
    const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED, lastSession: session, confirms: asks ? [false] : [], overrides: { launch_game: () => null } })
    backend.on('install_state', () => state)
    backend.on('last_session', () => (state.is_game_dir ? session : null))
    await comeBack(backend)
    expect(statusCard(host).textContent).toContain(t('build.unreadable'))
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
  const name = field(host, t('online.playerName'))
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

test('a folder chosen while the game is missing is read once the game is there, without an error', async () => {
  let state: InstallState = STATES.notGameDir
  const inGameOnly = (value: unknown) => () => {
    if (!state.is_game_dir) throw 'NOT_A_GAME_DIR'
    return value
  }
  const { host, backend } = await mountApp({
    state,
    prefs: ANSWERED,
    overrides: { load_config: inGameOnly({ ...CFG, playername: 'Mine' }), list_mod_answers: inGameOnly([]) },
  })
  backend.on('install_state', () => state)
  await comeBack(backend)
  expect(host.textContent).not.toContain(t('error.NOT_A_GAME_DIR'))
  state = STATES.full
  await comeBack(backend)
  const name = field(host, t('online.playerName'))
  expect(name.disabled).toBe(false)
  expect(name.value).toBe('Mine')
})

test('settings, Labs and mod answers already read stay quiet while the game is missing, and are read again after it', async () => {
  let state: InstallState = STATES.full
  let playername = 'Before'
  let answered: Promise<unknown> = Promise.resolve()
  const inGameOnly = (value: () => unknown) => () => {
    if (!state.is_game_dir) throw 'NOT_A_GAME_DIR'
    return value()
  }
  const { host, backend } = await mountApp({
    state,
    prefs: ANSWERED,
    overrides: {
      load_config: inGameOnly(() => ({ ...CFG, playername })),
      beta_states: inGameOnly(() => [{ id: 'NET-042', mode: 'observe', locked: false, records_only: false }]),
      list_mod_answers: inGameOnly(() => []),
    },
  })
  backend.on('install_state', () => answered.then(() => state))
  const name = () => field(host, t('online.playerName'))
  const choices = () => panelOf(host, 'labs').querySelectorAll('[role="radiogroup"]').length
  expect([name().value, choices()]).toEqual(['Before', 1])
  for (const slow of [false, true]) {
    const answer = Promise.withResolvers<unknown>()
    if (slow) answered = answer.promise
    state = GONE
    await comeBack(backend)
    expect([name().disabled, choices()]).toEqual([true, 0])
    expect(host.querySelectorAll('[role="alert"]')).toHaveLength(0)
    expect(host.textContent).not.toContain(t('error.NOT_A_GAME_DIR'))
    answer.resolve(null)
    await settle()
    expect(panelOf(host, 'labs').textContent).toContain(t('settings.updating'))
    state = STATES.full
    playername = `After ${slow}`
    await comeBack(backend)
    expect([name().disabled, name().value, choices()]).toEqual([false, playername, 1])
  }
  expect(backend.saves).toEqual([])
})

test('a game that stays gone offers another folder', async () => {
  const { host, backend } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  backend.on('install_state', () => GONE)
  await comeBack(backend)
  expect(within(host).getAllByRole('button', { name: t('action.chooseFolder') }).length).toBeGreaterThan(0)
})

test('the focus the window gets as it opens does not stop the automatic launch', async () => {
  const platform = Promise.withResolvers<null>()
  const { backend } = await mountApp({
    state: STATES.full,
    prefs: AUTO_LAUNCH,
    overrides: {
      launch_game: () => null,
      linux_launch_option: () => platform.promise,
    },
  })
  act(() => backend.focusWindow(true))
  await settle()
  expect(backend.callsOf('install_state')).toHaveLength(1)
  await advance(10_000)
  expect(backend.callsOf('launch_game')).toEqual([])
  platform.resolve(null)
  await settle()
  await advance(6000)
  expect(backend.callsOf('launch_game')).toHaveLength(1)
})

test('Play is not followed by an automatic launch once the game file reads well again', async () => {
  const { host, backend } = await mountApp({ state: STATES.unreadable, prefs: AUTO_LAUNCH, overrides: { launch_game: () => null } })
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
