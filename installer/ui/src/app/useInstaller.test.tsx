// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach } from 'bun:test'
import { act } from 'react'
import * as ipc from '../lib/ipc'
import type { InstallState } from '../lib/ipc'
import { NO_STATE } from '../domain/confDefaults'
import { useInstaller } from './useInstaller'
import { saveTopic } from './useSettings'
import { t } from '../i18n'
import { useDom, noticeRecorder, comeBack } from '../testing/dom'
import { fakeBackend, fails } from '../testing/fakeBackend'
import { CFG, INFO, STATES } from '../testing/fixtures'
import { protectionOf, fileNames } from '../domain/installState'
import en from '../i18n/en'
import { trimmedForSave } from '../lib/trim'

const { renderHook, settle, mountApp } = useDom({ fakeTimers: true })

const { lines, notify } = noticeRecorder()
beforeEach(() => {
  lines.length = 0
})
const saveSettings = (folder: string) => ipc.saveConfig(folder, CFG)
const installer = async () => {
  const h = renderHook(() => useInstaller({ notify, saveSettings }))
  await settle()
  return h
}
const failureOf = (h: { result: { current: ReturnType<typeof useInstaller> } }) => h.result.current.failure
const MOD_A = { sha256: 'ab'.repeat(32), answer: 'allow', name: 'x.dll' }
const MOD_B = { sha256: 'cd'.repeat(32), answer: 'deny', name: 'y.dll' }
const done = { topic: 'install', tone: 'success' as const }
const warned = { topic: 'install', tone: 'warn' as const }

test('install while the game runs keeps the failure for the button and reprobes', async () => {
  const b = fakeBackend({
    overrides: {
      install: fails('GAME_IS_RUNNING'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(failureOf(h)).toEqual({ action: 'repair', error: 'GAME_IS_RUNNING' })
  expect(lines).toEqual([])
  expect(b.callsOf('install_state').length).toBe(2)
})

test("a failed install over another program's dsound.dll is not called a repair", async () => {
  const b = fakeBackend({
    state: { ...STATES.notInstalled, foreign_dsound: true },
    confirms: [true],
    overrides: {
      install: fails('GAME_IS_RUNNING'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.callsOf('install')).toHaveLength(1)
  expect(failureOf(h)).toEqual({ action: 'install', error: 'GAME_IS_RUNNING' })
})

test('a refused elevation is a failure that says so', async () => {
  const b = fakeBackend({
    overrides: {
      install: fails(ipc.NEEDS_ELEVATION),
      elevate: () => false,
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.callsOf('elevate')).toEqual([{ dir: '/game', resume: 'install', settingsUnsaved: false }])
  expect(failureOf(h)).toEqual({ action: 'repair', elevation: 'refused' })
  expect(lines).toEqual([])
})

test('while administrator rights are being asked for, nothing says the install failed', async () => {
  fakeBackend({
    overrides: {
      install: fails(ipc.NEEDS_ELEVATION),
      elevate: () => new Promise(() => {}),
    },
  })
  const h = await installer()
  act(() => void h.result.current.install())
  await settle()
  expect([h.result.current.busy, failureOf(h), lines]).toEqual(['install', null, []])
})

test('a damaged payload names the missing export', async () => {
  fakeBackend({
    overrides: {
      install: fails('EMBEDDED_PAYLOAD_INVALID:blackops3patch_activate'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(ipc.errorText(failureOf(h)?.error)).toContain('blackops3patch_activate')
})

test('uninstall that needs elevation offers it, like install', async () => {
  const { on, callsOf, confirmAnswers } = fakeBackend({ state: STATES.full })
  confirmAnswers(true)
  on('uninstall', fails('NEEDS_ELEVATION'))
  on('elevate', () => false)
  const h = await installer()
  expect(h.result.current.dir).toBe('/game')
  await act(() => h.result.current.uninstall())
  expect(callsOf('elevate')).toEqual([{ dir: '/game', resume: 'uninstall', settingsUnsaved: false }])
  expect(failureOf(h)).toEqual({ action: 'uninstall', elevation: 'refused' })
})

test('an accepted elevation closes this window without an error of its own', async () => {
  for (const action of ['install', 'uninstall'] as const) {
    const b = fakeBackend({
      state: STATES.full,
      confirms: action === 'uninstall' ? [true] : [],
      overrides: {
        [action]: fails(ipc.NEEDS_ELEVATION),
        elevate: () => true,
        'plugin:process|exit': () => null,
      },
    })
    const h = await installer()
    await act(() => h.result.current[action]())
    expect(b.callsOf('elevate')).toEqual([{ dir: '/game', resume: action, settingsUnsaved: false }])
    expect(b.callsOf('plugin:process|exit')).toEqual([{ code: 0 }])
    expect([failureOf(h), lines]).toEqual([null, []])
    h.unmount()
  }
})

test('a denied install that is not NEEDS_ELEVATION offers no elevation', async () => {
  const { callsOf } = fakeBackend({
    overrides: {
      install: fails('ACCESS_DENIED'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(callsOf('install')).toEqual([{ dir: '/game' }])
  expect(failureOf(h)).toEqual({ action: 'repair', error: 'ACCESS_DENIED' })
  expect(callsOf('elevate')).toEqual([])
})

test('no folder, no install and no elevation offer', async () => {
  const { callsOf, lastConfirmText } = fakeBackend({ located: null })
  const h = await installer()
  await act(() => h.result.current.install())
  expect([callsOf('install'), callsOf('elevate')]).toEqual([[], []])
  expect(lastConfirmText()).toBe(null)
})

test('an elevate that core refuses is told apart and does not exit', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      install: fails(ipc.NEEDS_ELEVATION),
      elevate: fails('NOT_A_GAME_DIR'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.callsOf('elevate')).toEqual([{ dir: '/game', resume: 'install', settingsUnsaved: false }])
  expect(failureOf(h)).toEqual({ action: 'install', error: 'NOT_A_GAME_DIR', elevation: 'failed' })
})

test('a copy started elevated never offers elevation again', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install' }),
      install: fails(ipc.NEEDS_ELEVATION),
      elevate: () => false,
    },
  })
  expect(fake.callsOf('install')).toHaveLength(1)
  expect(fake.callsOf('elevate')).toEqual([])
})

test('an elevated start adopts the passed folder and resumes the install', async () => {
  const folder = 'C:\\Users\\Zo\u00eb\\BO3\\'
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'install' }),
      install: () => ({}),
    },
  })
  expect(fake.lastConfirmText()).toBe(`${t('install.confirmResumeBody', { folder })} ${t('install.confirmResumeUnsaved')}`)
  expect(fake.callsOf('install')).toEqual([{ dir: folder }])
  expect(fake.callsOf('install_state').every((a) => a.dir === folder)).toBe(true)
  const order = fake.calls.map((c) => c.cmd)
  expect(order.indexOf('load_config')).toBeLessThan(order.indexOf('install'))
  expect(fake.saves).toEqual([{ dir: folder, cfg: trimmedForSave(CFG) }])
})

test('an elevated start whose folder was refused says why its install or uninstall did not run', async () => {
  for (const resume of ['install', 'uninstall'] as const) {
    const b = fakeBackend({
      state: STATES.notInstalled,
      overrides: {
        startup_args: () => ({ dir: null, resume, refused: 'LINKED_GAME_DIR' }),
        install: fails(ipc.NEEDS_ELEVATION),
        elevate: () => false,
      },
    })
    const h = await installer()
    expect(failureOf(h)).toEqual({ action: resume, error: 'LINKED_GAME_DIR' })
    expect(h.result.current.dir).toBe('/game')
    await act(() => h.result.current.install())
    expect(b.callsOf('elevate')).toEqual([])
    h.unmount()
  }
})

test('an elevated start lists the other installs too, and keeps its own folder', async () => {
  fakeBackend({
    state: STATES.full,
    candidates: ['/steam/bo3'],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install' }),
    },
  })
  const h = await installer()
  expect(h.result.current.dir).toBe('/game')
  expect(h.result.current.otherCopy).toBe(true)
})

test('an elevated start still resumes when the search for other installs fails', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install' }),
      locate_games: fails('IO_ERROR'),
      install: () => ({}),
    },
  })
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
})

test('a search for the game that fails at start says why no folder was found', async () => {
  fakeBackend({ overrides: { locate_games: fails('IO_OTHER:5') } })
  const h = await installer()
  const reason = t('error.IO_OTHER', { detail: '5' })
  expect(lines).toEqual([{ topic: 'folder', tone: 'error', text: t('folder.locateFailed', { reason }), error: 'IO_OTHER:5' }])
  expect([h.result.current.dir, h.result.current.probed]).toEqual([null, true])
})

test('an elevated start the user declines writes nothing', async () => {
  const folder = 'C:\\Users\\me\\Downloads\\not-what-I-picked'
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [false],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'install' }),
      install: () => ({}),
    },
  })
  expect(fake.lastConfirmText()).toContain(folder)
  expect(fake.lastConfirmOptions()).toMatchObject({ title: t('install.confirmResumeTitle'), okLabel: t('action.install') })
  expect(fake.callsOf('install')).toEqual([])
  expect(fake.saves).toEqual([])
})

test('an elevated start into a folder with a conf does not say settings were lost', async () => {
  const folder = 'C:\\BO3'
  const { backend: fake } = await mountApp({
    state: { ...STATES.notInstalled, conf_exists: true },
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'install' }),
      install: () => ({}),
    },
  })
  expect(fake.lastConfirmText()).toBe(t('install.confirmResumeBody', { folder }))
  expect(fake.callsOf('install')).toEqual([{ dir: folder }])
  expect(fake.saves).toEqual([])
})

test('an elevated start says that settings were lost when the first window could not save them', async () => {
  const folder = 'C:\\BO3'
  const { backend: fake } = await mountApp({
    state: { ...STATES.notInstalled, conf_exists: true },
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'install', settings_unsaved: true }),
      install: () => ({}),
    },
  })
  expect(fake.lastConfirmText()).toBe(`${t('install.confirmResumeBody', { folder })} ${t('install.confirmResumeUnsaved')}`)
  expect(fake.callsOf('install')).toEqual([{ dir: folder }])
})

test('an elevated start resuming an uninstall asks the uninstall confirm and uninstalls', async () => {
  const folder = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\BO3'
  const { backend: fake } = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'uninstall' }),
      uninstall: () => ({ restored_dsound: false, foreign_dsound_left: false }),
      install: () => ({}),
    },
  })
  expect(fake.lastConfirmText()).toBe(t('uninstall.confirmResumeBody', { folder }))
  expect(fake.lastConfirmOptions()).toMatchObject({ title: t('uninstall.confirmResumeTitle'), okLabel: t('install.uninstall') })
  expect(fake.callsOf('uninstall')).toEqual([{ dir: folder }])
  expect(fake.callsOf('install')).toEqual([])
  expect(fake.saves).toEqual([])
})

test('an elevated uninstall the user declines removes nothing, and a failed one offers no elevation', async () => {
  const folder = 'D:\\BO3'
  const declined = await mountApp({
    state: STATES.full,
    confirms: [false],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'uninstall' }),
    },
  })
  expect(declined.backend.callsOf('uninstall')).toEqual([])
  expect(declined.backend.callsOf('install')).toEqual([])
  const denied = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'uninstall' }),
      uninstall: fails(ipc.NEEDS_ELEVATION),
      elevate: () => false,
    },
  })
  expect(denied.backend.callsOf('uninstall')).toHaveLength(1)
  expect(denied.backend.callsOf('elevate')).toEqual([])
})

test('an elevated copy does not launch the game, and says why', async () => {
  const f = fakeBackend({ state: STATES.full, info: { ...INFO, elevated: true }, overrides: { launch_game: () => null } })
  const h = await installer()
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toEqual([])
  expect(failureOf(h)).toEqual({ action: 'launch', error: 'RUNS_ELEVATED' })
})

test('an elevated start without resume adopts the folder and installs nothing', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    overrides: {
      startup_args: () => ({ dir: 'D:\\BO3', resume: null }),
    },
  })
  expect(fake.callsOf('load_config')).toEqual([{ dir: 'D:\\BO3' }])
  expect(fake.callsOf('install')).toEqual([])
})

test('a start with no startup folder locates the game', async () => {
  const { backend: fake } = await mountApp({ state: STATES.full })
  expect(fake.callsOf('startup_args')).toHaveLength(1)
  expect(fake.callsOf('locate_games')).toHaveLength(1)
  expect(fake.callsOf('install')).toEqual([])
})

test("install into a folder that is not the game's writes no conf and fails once", async () => {
  const b = fakeBackend({
    state: STATES.notGameDir,
    overrides: {
      install: fails('NOT_A_GAME_DIR'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.saves).toEqual([])
  expect(failureOf(h)).toEqual({ action: 'install', error: 'NOT_A_GAME_DIR' })
  expect(lines).toEqual([])
})

test('uninstall asks with the folder in the text, and No sends nothing', async () => {
  const b = fakeBackend()
  b.confirmAnswers(false)
  const h = await installer()
  await act(() => h.result.current.uninstall())
  expect(b.lastConfirmText()).toBe(t('uninstall.confirmBody', { folder: '/game' }))
  expect(b.callsOf('uninstall')).toEqual([])
})

test('uninstall on Yes removes, says so and reprobes', async () => {
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: false, foreign_dsound_left: false }) } })
  b.confirmAnswers(true)
  const h = await installer()
  const before = b.callsOf('install_state').length
  await act(() => h.result.current.uninstall())
  expect(b.callsOf('uninstall')).toEqual([{ dir: '/game' }])
  expect(lines).toEqual([{ ...done, text: t('uninstall.succeeded', { folder: '/game' }) }])
  expect(b.callsOf('install_state').length).toBe(before + 1)
})

test('an uninstall empties the mod answers it deleted with the patch folder', async () => {
  const b = fakeBackend({ modAnswers: [{ sha256: 'aa', answer: 'allow', name: 'x.dll' }] })
  b.confirmAnswers(true)
  b.on('uninstall', () => {
    b.on('list_mod_answers', () => [])
    return { restored_dsound: false, foreign_dsound_left: false }
  })
  const h = await installer()
  expect(h.result.current.modAnswers.entries).toHaveLength(1)
  await act(() => h.result.current.uninstall())
  expect(h.result.current.modAnswers).toEqual({ entries: [] })
})

test('an uninstall that put the moved-aside dsound.dll back says so with the success', async () => {
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: true, foreign_dsound_left: false }) } })
  b.confirmAnswers(true)
  const h = await installer()
  await act(() => h.result.current.uninstall())
  expect(lines).toEqual([{ ...done, text: `${t('uninstall.succeeded', { folder: '/game' })} ${t('uninstall.restoredDsound')}` }])
})

test('an uninstall that found another dsound.dll in place is one warning that says both', async () => {
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: false, foreign_dsound_left: true }) } })
  b.confirmAnswers(true)
  const h = await installer()
  await act(() => h.result.current.uninstall())
  expect(lines).toEqual([{ ...warned, text: `${t('uninstall.succeeded', { folder: '/game' })} ${t('uninstall.foreignDsoundLeft')}` }])
  expect(lines.at(-1)?.text).toContain('Removed BlackOps3Patch from /game.')
  expect(lines.at(-1)?.text).toContain('dsound.dll.before-blackops3patch')
})

test('an uninstall that kept a damaged dsound.dll aside is one warning that names the file', async () => {
  const kept = 'dsound.dll.before-blackops3patch.damaged'
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: false, foreign_dsound_left: false, damaged_backup: kept }) } })
  b.confirmAnswers(true)
  const h = await installer()
  await act(() => h.result.current.uninstall())
  expect(lines).toEqual([{ ...warned, text: `${t('uninstall.succeeded', { folder: '/game' })} ${t('uninstall.damagedBackup', { backup: kept })}` }])
  expect(lines.at(-1)?.text).toContain(kept)
})

test('an install that moved a dsound.dll aside is a warning, and an earlier backup is named too', async () => {
  const moved = 'dsound.dll.before-blackops3patch'
  const kept = 'dsound.dll.before-blackops3patch.older'
  fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      install: () => ({ displaced_dsound: moved, older_backup: kept }),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  const text = [t('install.succeeded'), t('install.displacedDsound', { backup: moved }), t('install.olderBackup', { backup: kept })].join(' ')
  expect(lines).toEqual([{ ...warned, text }])
})

test('a return to the window while a question or the picker is open is made up for once the action ends', async () => {
  for (const action of ['browse', 'uninstall'] as const) {
    const fake = fakeBackend({ state: STATES.full })
    let returns = 0
    const h = renderHook(() => useInstaller({ notify, onReturn: () => (returns += 1) }))
    await settle()
    const answer = Promise.withResolvers<null>()
    ipc.setDialogApi({ open: () => answer.promise, confirm: () => answer.promise.then(() => false) })
    act(() => void h.result.current[action]())
    await settle()
    fake.on('install_state', () => STATES.fullNoConf)
    fake.on('list_mod_answers', () => [MOD_A])
    await comeBack(fake)
    expect([returns, h.result.current.state]).toEqual([0, STATES.full])
    answer.resolve(null)
    await settle()
    expect(returns).toBe(1)
    expect(h.result.current.state).toEqual(STATES.fullNoConf)
    expect(h.result.current.modAnswers.entries).toEqual([MOD_A])
    await act(() => h.result.current.refresh('/game'))
    expect(returns).toBe(1)
    h.unmount()
  }
})

test('a picked folder is read once, also when the window comes back while the picker is open', async () => {
  const fake = fakeBackend({ state: STATES.full })
  const h = renderHook(() => useInstaller({ notify, onReturn: () => lines.push({ topic: 'return', text: '', tone: 'warn' }) }))
  await settle()
  const answer = Promise.withResolvers<string>()
  ipc.setDialogApi({ open: () => answer.promise, confirm: async () => false } as ipc.DialogApi)
  act(() => void h.result.current.browse())
  act(() => fake.focusWindow(false, true))
  answer.resolve('/b')
  await settle()
  expect(fake.callsOf('install_state')).toEqual([{ dir: '/game' }, { dir: '/b' }])
  expect(lines).toEqual([])
})

test('browse adopts the picked folder; a cancelled picker changes nothing', async () => {
  const b = fakeBackend({ picked: 'D:\\Games\\BO3' })
  const h = await installer()
  await act(() => h.result.current.browse())
  expect(h.result.current.dir).toBe('D:\\Games\\BO3')
  expect(b.callsOf('install_state').at(-1)).toEqual({ dir: 'D:\\Games\\BO3' })
  const cancelled = fakeBackend({ picked: null })
  cancelled.on('install_state', () => {
    throw new Error('must not probe after a cancel')
  })
  await act(() => h.result.current.browse())
  expect(h.result.current.dir).toBe('D:\\Games\\BO3')
  expect(cancelled.callsOf('install_state')).toEqual([])
})

test('no folder found leaves no folder and says nothing more', async () => {
  fakeBackend({ located: null })
  const h = await installer()
  expect([h.result.current.dir, h.result.current.probed, lines]).toEqual([null, true, []])
})

test('a successful install is exactly one success notice', async () => {
  fakeBackend({ overrides: { install: () => ({}) } })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(lines).toEqual([{ ...done, text: t('install.succeeded') }])
  expect(failureOf(h)).toBe(null)
})

test('install on a folder without a conf saves the settings, then installs', async () => {
  const b = fakeBackend({ state: STATES.fullNoConf, overrides: { install: () => ({}) } })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.order('save_config', 'install')).toEqual(['save_config', 'install'])
  expect(b.saves).toEqual([{ dir: '/game', cfg: CFG }])
})

test('install does not install when writing the missing conf fails for a reason elevation cannot fix', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      save_config: fails('DISK_FULL'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.callsOf('install')).toEqual([])
  expect(failureOf(h)).toEqual({ action: 'save', error: 'DISK_FULL' })
  expect(lines).toEqual([])
})

test('a denied conf write still reaches install, which offers elevation; one failure', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      save_config: fails('ACCESS_DENIED'),
      install: fails(ipc.NEEDS_ELEVATION),
      elevate: () => false,
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.order('save_config', 'install')).toEqual(['save_config', 'install'])
  expect(b.callsOf('elevate').length).toBe(1)
  expect(failureOf(h)).toEqual({ action: 'install', elevation: 'refused' })
  expect(lines).toEqual([])
})

test('a denied conf write followed by a successful install still says the settings were not saved', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      save_config: fails('ACCESS_DENIED'),
      install: () => ({}),
    },
  })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.order('save_config', 'install')).toEqual(['save_config', 'install'])
  expect(lines).toEqual([
    { ...done, text: t('install.succeeded') },
    { topic: saveTopic('/game'), tone: 'error', text: t('config.saveFailed', { folder: '/game', reason: t('error.ACCESS_DENIED') }), error: 'ACCESS_DENIED' },
  ])
})

test('install leaves an existing conf alone', async () => {
  const b = fakeBackend({ state: STATES.proxyOnly, overrides: { install: () => ({}) } })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(b.order('save_config', 'install')).toEqual(['install'])
})

const protOf = (state: InstallState) => protectionOf('/game', state, fileNames(INFO))

test('Play on a partial install asks first; No launches nothing, Yes launches', async () => {
  const fake = fakeBackend({ state: STATES.proxyOnly, overrides: { launch_game: () => null } })
  const h = await installer()
  fake.confirmAnswers(false)
  await act(() => h.result.current.launch(protOf(STATES.proxyOnly)))
  expect(fake.callsOf('launch_game')).toHaveLength(0)
  expect(fake.lastConfirmText()).toBe(en['play.confirmUnprotectedBody'])
  expect(fake.lastConfirmOptions()).toMatchObject({ title: en['play.confirmUnprotectedTitle'], okLabel: en['play.launchAnyway'] })
  fake.confirmAnswers(true)
  await act(() => h.result.current.launch(protOf(STATES.proxyOnly)))
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('several installs found: the first is adopted and the list is kept', async () => {
  const fake = fakeBackend({ candidates: ['/a/BO3', '/b/BO3'] })
  const h = await installer()
  expect(h.result.current.dir).toBe('/a/BO3')
  expect(h.result.current.candidates).toEqual(['/a/BO3', '/b/BO3'])
  expect(fake.callsOf('install_state')).toEqual([{ dir: '/a/BO3' }])
})

test('choosing a candidate adopts it, says nothing and writes nothing', async () => {
  const fake = fakeBackend({ candidates: ['/a/BO3', '/b/BO3'] })
  const h = await installer()
  await act(() => h.result.current.choose('/b/BO3'))
  expect(h.result.current.dir).toBe('/b/BO3')
  expect(fake.callsOf('install_state').at(-1)).toEqual({ dir: '/b/BO3' })
  expect(lines).toEqual([])
  expect(fake.saves).toEqual([])
})

test('Play warns when the adopted copy is not the one Steam starts', async () => {
  const f = fakeBackend({ state: STATES.full, candidates: ['/a/BO3', '/b/BO3'], overrides: { launch_game: () => null } })
  const h = await installer()
  await act(() => h.result.current.choose('/b/BO3'))
  f.confirmAnswers(false)
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toHaveLength(0)
  expect(f.lastConfirmText()).toBe('Steam starts the copy in /a/BO3. The patched copy is /b/BO3.')
  expect(f.lastConfirmOptions()).toMatchObject({ title: en['play.otherCopyTitle'], okLabel: en['play.launchAnyway'] })
  f.confirmAnswers(true)
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toHaveLength(1)
  await act(() => h.result.current.choose('/a/BO3'))
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toHaveLength(2)
})

test('the copy warning comes before the unprotected warning, and No there asks nothing more', async () => {
  const f = fakeBackend({ state: STATES.proxyOnly, candidates: ['/a/BO3', '/b/BO3'], overrides: { launch_game: () => null } })
  const h = await installer()
  await act(() => h.result.current.choose('/b/BO3'))
  f.confirmAnswers(false)
  await act(() => h.result.current.launch(protOf(STATES.proxyOnly)))
  expect(f.lastConfirmOptions()).toMatchObject({ title: en['play.otherCopyTitle'] })
  f.confirmAnswers(true, true)
  await act(() => h.result.current.launch(protOf(STATES.proxyOnly)))
  expect(f.lastConfirmText()).toBe(en['play.confirmUnprotectedBody'])
  expect(f.callsOf('launch_game')).toHaveLength(1)
})

test('Play on a full install never asks', async () => {
  const fake = fakeBackend({ state: STATES.full, overrides: { launch_game: () => null } })
  const h = await installer()
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(fake.lastConfirmText()).toBe(null)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('install asks before moving a foreign dsound.dll; No installs nothing and writes no conf', async () => {
  const fake = fakeBackend({ state: { ...STATES.foreign, conf_exists: false }, overrides: { install: () => ({}) } })
  const h = await installer()
  fake.confirmAnswers(false)
  await act(() => h.result.current.install())
  expect(fake.callsOf('install')).toHaveLength(0)
  expect(fake.callsOf('save_config')).toHaveLength(0)
  expect(fake.lastConfirmText()).toContain(INFO.proxy_backup)
  expect(fake.lastConfirmText()).toBe(t('install.confirmForeignBody', { file: INFO.proxy_dll, backup: INFO.proxy_backup }))
  expect(fake.lastConfirmOptions()).toMatchObject({ title: en['install.confirmForeignTitle'] })
  fake.confirmAnswers(true)
  await act(() => h.result.current.install())
  expect(fake.callsOf('install')).toHaveLength(1)
})

test('install into a folder with no foreign dsound.dll asks nothing', async () => {
  const fake = fakeBackend({ state: STATES.proxyOnly, overrides: { install: () => ({}) } })
  const h = await installer()
  await act(() => h.result.current.install())
  expect(fake.lastConfirmText()).toBe(null)
  expect(fake.callsOf('install')).toHaveLength(1)
})

test("a new folder whose mod answers cannot be read does not show the last folder's", async () => {
  const fake = fakeBackend({ candidates: ['/a', '/b'], modAnswers: [MOD_A] })
  const h = await installer()
  expect(h.result.current.modAnswers.entries).toEqual([MOD_A])
  fake.on('list_mod_answers', fails('ACCESS_DENIED'))
  await act(() => h.result.current.choose('/b'))
  expect(h.result.current.modAnswers.entries).toEqual([])
  expect(h.result.current.modAnswers.error).toBe('ACCESS_DENIED')
})

test('coming back to the window lists the mod answers given in game, and keeps them while they cannot be read', async () => {
  const fake = fakeBackend({ state: STATES.full })
  const h = await installer()
  fake.on('list_mod_answers', () => [MOD_A])
  await comeBack(fake)
  expect(h.result.current.modAnswers).toEqual({ entries: [MOD_A] })
  fake.on('list_mod_answers', fails('ACCESS_DENIED'))
  await comeBack(fake)
  expect(h.result.current.modAnswers).toEqual({ entries: [MOD_A], error: 'ACCESS_DENIED' })
  fake.on('list_mod_answers', () => [MOD_A])
  await comeBack(fake)
  expect(h.result.current.modAnswers).toEqual({ entries: [MOD_A] })
  fake.on('list_mod_answers', fails('NOT_A_GAME_DIR'))
  await comeBack(fake)
  expect(h.result.current.modAnswers).toEqual({ entries: [MOD_A] })
})

test('Clear all asks with the count and names itself on the button; No clears nothing', async () => {
  for (const [modAnswers, question] of [
    [[MOD_A, MOD_B], 'Forget all 2 answers? The game will ask again.'],
    [[MOD_A], 'Forget the 1 answer? The game will ask again.'],
  ] as const) {
    const fake = fakeBackend({ state: STATES.full, modAnswers: [...modAnswers], confirms: [false, true], overrides: { clear_mod_answers: () => null } })
    const h = await installer()
    await act(() => h.result.current.clearModAnswers())
    expect(fake.lastConfirmText()).toBe(question)
    expect(fake.lastConfirmOptions()).toMatchObject({ title: en['mods.clearAllTitle'], okLabel: en['mods.clearAll'] })
    expect([fake.callsOf('clear_mod_answers'), lines]).toEqual([[], []])
    await act(() => h.result.current.clearModAnswers())
    expect(fake.callsOf('clear_mod_answers')).toEqual([{ dir: '/game' }])
    expect(lines.splice(0)).toEqual([{ topic: 'mods', tone: 'success', text: t('mods.clearedAll') }])
    h.unmount()
  }
})

test('clearing one mod answer says so by name, and says nothing when it was already gone', async () => {
  const fake = fakeBackend({ state: STATES.full, modAnswers: [MOD_A], overrides: { clear_mod_answer: () => true } })
  const h = await installer()
  await act(() => h.result.current.clearModAnswer(MOD_A.sha256))
  expect(lines.splice(0)).toEqual([{ topic: 'mods', tone: 'success', text: t('mods.cleared', { name: 'x.dll' }) }])
  fake.on('clear_mod_answer', () => false)
  await act(() => h.result.current.clearModAnswer(MOD_A.sha256))
  expect(fake.callsOf('clear_mod_answer')).toHaveLength(2)
  expect([failureOf(h), lines]).toEqual([null, []])
})

test("a new folder does not show the last folder's state while it is checked, or when the check fails", async () => {
  const slow = Promise.withResolvers<InstallState>()
  const fake = fakeBackend({ state: STATES.full, candidates: ['/a', '/b'], lastSession: { launch_option_confirmed: true } })
  const h = await installer()
  expect([h.result.current.probed, h.result.current.state]).toEqual([true, STATES.full])
  fake.on('install_state', () => slow.promise.then(() => Promise.reject('IO_OTHER:5')))
  act(() => void h.result.current.choose('/b'))
  await settle()
  expect(h.result.current.dir).toBe('/b')
  expect([h.result.current.probed, h.result.current.state, h.result.current.lastSession]).toEqual([false, NO_STATE, null])
  slow.resolve(STATES.full)
  await settle()
  const unread = { key: 'state.unread', args: { reason: t('error.IO_OTHER', { detail: '5' }) } } as const
  expect([h.result.current.probed, h.result.current.state]).toEqual([true, { ...NO_STATE, unread }])
})

test('a folder that stops being readable loses its state, and gets it back once it reads', async () => {
  const fake = fakeBackend({ state: STATES.full })
  const h = await installer()
  fake.on('install_state', fails('ACCESS_DENIED'))
  await comeBack(fake)
  expect(h.result.current.state).toMatchObject({ ...NO_STATE, unread: { key: 'state.unread', args: { reason: t('error.ACCESS_DENIED') } } })
  fake.on('install_state', () => STATES.full)
  await comeBack(fake)
  expect(h.result.current.state).toEqual(STATES.full)
  expect(lines).toEqual([])
})

test('discovery runs once even when the caller passes a new notify every time', async () => {
  const fake = fakeBackend({ state: STATES.full })
  const h = renderHook(() => useInstaller({ notify: (...notice) => notify(...notice) }))
  await settle()
  h.rerender()
  await settle()
  expect(fake.callsOf('locate_games')).toHaveLength(1)
  expect(fake.callsOf('app_info')).toHaveLength(1)
})

test('a failed install keeps its reason until the next try, another folder or a success, and a cancelled picker keeps it', async () => {
  const fake = fakeBackend({ state: STATES.notInstalled })
  fake.on('install', fails('GAME_IS_RUNNING'))
  const h = await installer()
  await act(() => h.result.current.install())
  expect(failureOf(h)).toEqual({ action: 'install', error: 'GAME_IS_RUNNING' })
  await act(() => h.result.current.browse())
  expect(failureOf(h)?.action).toBe('install')
  fake.on('install', () => ({}))
  await act(() => h.result.current.install())
  expect(failureOf(h)).toBe(null)
  fake.on('install', fails('GAME_IS_RUNNING'))
  await act(() => h.result.current.install())
  expect(failureOf(h)).not.toBe(null)
  await act(() => h.result.current.choose('/b'))
  expect(failureOf(h)).toBe(null)
  fake.on('save_config', fails('DISK_FULL'))
  await act(() => h.result.current.install())
  expect(failureOf(h)).toEqual({ action: 'save', error: 'DISK_FULL' })
})

test('while a question is open the action counts as asking, not as running', async () => {
  const answer = Promise.withResolvers<boolean>()
  const fake = fakeBackend({ state: STATES.full, overrides: { uninstall: () => new Promise(() => {}) } })
  const h = await installer()
  ipc.setDialogApi({
    open: async () => null,
    confirm: () => answer.promise,
  })
  act(() => void h.result.current.uninstall())
  await settle()
  expect([h.result.current.uninstalling, h.result.current.busy]).toEqual([true, 'asking'])
  answer.resolve(true)
  await settle()
  expect([h.result.current.uninstalling, h.result.current.busy]).toEqual([true, 'uninstall'])
  expect(fake.callsOf('uninstall')).toHaveLength(1)
})

test('a clear that fails while the game runs is one failure and leaves the list as it was', async () => {
  const fake = fakeBackend({ state: STATES.full, modAnswers: [MOD_A, MOD_B] })
  fake.on('clear_mod_answers', fails('GAME_IS_RUNNING'))
  fake.confirmAnswers(true)
  const h = await installer()
  await act(() => h.result.current.clearModAnswers())
  expect(failureOf(h)).toEqual({ action: 'mods', error: 'GAME_IS_RUNNING' })
  expect(lines).toEqual([])
  expect(h.result.current.modAnswers.entries).toEqual([MOD_A, MOD_B])
})

test('last_session is read with each probe of a game folder, and a failure leaves it null and keeps the reason', async () => {
  const report = { session: { kind: 'no_checklist' as const }, log_modified_secs: null, installed_secs: 5, launch_option_confirmed: false }
  const b = fakeBackend({ state: STATES.full, lastSession: report, overrides: { install: () => ({}) } })
  const h = await installer()
  expect<unknown>(h.result.current.lastSession).toEqual(report)
  await act(() => h.result.current.install())
  expect(b.callsOf('last_session')).toEqual([{ dir: '/game' }, { dir: '/game' }])
  b.on('last_session', fails('ACCESS_DENIED'))
  await act(() => h.result.current.refresh('/game'))
  expect([h.result.current.lastSession, h.result.current.sessionUnread]).toEqual([null, 'ACCESS_DENIED'])
  expect([failureOf(h), lines.filter((l) => l.tone === 'error')]).toEqual([null, []])
  b.on('last_session', fails('NOT_A_GAME_DIR'))
  await act(() => h.result.current.refresh('/game'))
  expect([h.result.current.lastSession, h.result.current.sessionUnread]).toEqual([null, undefined])
})

test("a folder that is not the game's is not asked for a last session", async () => {
  const b = fakeBackend({ state: STATES.notGameDir })
  const h = await installer()
  expect(b.callsOf('last_session')).toEqual([])
  expect(h.result.current.lastSession).toBe(null)
})

test('a folder picked while start-up discovery runs is not replaced by the found one', async () => {
  const located = Promise.withResolvers<string[]>()
  const fake = fakeBackend({ overrides: { locate_games: () => located.promise } })
  const h = renderHook(() => useInstaller({ notify }))
  await act(() => h.result.current.choose('/mine'))
  located.resolve(['/found'])
  await settle()
  expect(h.result.current.dir).toBe('/mine')
  expect(h.result.current.candidates).toEqual(['/found'])
  expect(fake.callsOf('install_state')).toEqual([{ dir: '/mine' }])
})

test("a slow probe of a folder since left does not overwrite the adopted folder's state", async () => {
  const slow = Promise.withResolvers<InstallState>()
  const fake = fakeBackend({ candidates: ['/a', '/b'] })
  fake.on('install_state', ({ dir }) => (dir === '/a' ? slow.promise : STATES.notGameDir))
  fake.on('list_mod_answers', ({ dir }) => (dir === '/a' ? slow.promise.then(() => [{ sha256: 'x', name: 'A' }]) : []))
  const h = await installer()
  expect(h.result.current.dir).toBe('/a')
  await act(() => h.result.current.choose('/b'))
  slow.resolve(STATES.full)
  await settle()
  expect(h.result.current.dir).toBe('/b')
  expect(h.result.current.state).toEqual(STATES.notGameDir)
  expect(h.result.current.modAnswers.entries).toEqual([])
})

test('for one folder the newest probe wins even when an older one answers last', async () => {
  const slow = Promise.withResolvers<InstallState>()
  const fake = fakeBackend({ state: STATES.notInstalled })
  const h = await installer()
  fake.on('install_state', () => slow.promise)
  let older: Promise<unknown> | undefined
  await act(async () => {
    older = h.result.current.refresh('/game')
  })
  fake.on('install_state', () => STATES.full)
  await act(() => h.result.current.refresh('/game'))
  slow.resolve(STATES.notInstalled)
  await act(() => older)
  expect(h.result.current.state).toEqual(STATES.full)
})

test('a folder picker that fails is kept for the button, and one that works again clears it', async () => {
  fakeBackend()
  const h = await installer()
  ipc.setDialogApi({ open: async () => Promise.reject('NO_PORTAL'), confirm: async () => false })
  await act(() => h.result.current.browse())
  expect(failureOf(h)).toEqual({ action: 'browse', error: 'NO_PORTAL' })
  expect([h.result.current.dir, h.result.current.busy]).toEqual(['/game', null])
  ipc.setDialogApi({ open: async () => null, confirm: async () => false })
  await act(() => h.result.current.browse())
  expect([failureOf(h), lines]).toEqual([null, []])
})

test('an elevated resume goes on when the conf cannot be read, and leaves it alone', async () => {
  const { backend: fake } = await mountApp({
    state: { ...STATES.notInstalled, conf_exists: false },
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install' }),
      load_config: fails('ACCESS_DENIED'),
      install: () => ({}),
    },
  })
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
  expect(fake.saves).toEqual([])
})

test('Play warns for a browsed copy when Steam has only the other one', async () => {
  const f = fakeBackend({ state: STATES.full, candidates: ['/a/BO3'], picked: '/b/BO3', overrides: { launch_game: () => null } })
  const h = await installer()
  expect(h.result.current.otherCopy).toBe(false)
  await act(() => h.result.current.browse())
  await settle()
  expect(h.result.current.otherCopy).toBe(true)
  f.confirmAnswers(false)
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.lastConfirmText()).toBe('Steam starts the copy in /a/BO3. The patched copy is /b/BO3.')
  expect(f.callsOf('launch_game')).toHaveLength(0)
})

test('the same install under another spelling is not another copy', async () => {
  const f = fakeBackend({ state: STATES.full, candidates: ['/a/BO3'], picked: '/link/BO3', overrides: { launch_game: () => null, steam_starts: ({ dir }) => dir === '/link/BO3' } })
  const h = await installer()
  await act(() => h.result.current.browse())
  await settle()
  expect(h.result.current.otherCopy).toBe(false)
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.lastConfirmText()).toBe(null)
  expect(f.callsOf('launch_game')).toHaveLength(1)
})

test('when core cannot say which copy Steam starts, a different folder still warns', async () => {
  const f = fakeBackend({
    state: STATES.full,
    candidates: ['/a/BO3'],
    picked: '/b/BO3',
    overrides: {
      steam_starts: fails('IO_OTHER'),
    },
  })
  const h = await installer()
  await act(() => h.result.current.browse())
  await settle()
  expect(h.result.current.otherCopy).toBe(true)
  f.confirmAnswers(false)
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toHaveLength(0)
})
