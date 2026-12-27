// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach } from 'bun:test'
import { act } from 'react'
import * as ipc from '../lib/ipc'
import type { InstallState } from '../lib/ipc'
import { useInstaller } from './useInstaller'
import { t } from '../i18n'
import { useDom, logRecorder, nth } from '../testing/dom'
import { fakeBackend } from '../testing/fakeBackend'
import { CFG, INFO, STATES } from '../testing/fixtures'
import { protectionOf, fileNames } from '../domain/installState'
import en from '../i18n/en'
import { trimmedForSave } from '../lib/trim'

const { renderHook, settle, mountApp } = useDom({ fakeTimers: true })

const { lines, log } = logRecorder()
beforeEach(() => {
  lines.length = 0
})

test('install while the game runs logs the GAME_IS_RUNNING sentence as an error and reprobes', async () => {
  const b = fakeBackend({
    overrides: {
      install: () => {
        throw 'GAME_IS_RUNNING'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.install())
  expect(lines.at(-1)).toMatchObject({ text: t('install.failed', { reason: t('error.GAME_IS_RUNNING') }), tone: 'error', error: 'GAME_IS_RUNNING' })
  expect(b.callsOf('install_state').length).toBe(2)
})

test('NEEDS_ELEVATION that cannot elevate says so twice, in order', async () => {
  fakeBackend({
    overrides: {
      install: () => {
        throw ipc.NEEDS_ELEVATION
      },
      elevate: () => false,
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.install())
  expect(lines.slice(-2).map((l) => l.text)).toEqual([t('install.failed', { reason: t('error.NEEDS_ELEVATION') }), t('error.elevateFailed')])
})

test('a damaged payload names the missing export', async () => {
  fakeBackend({
    overrides: {
      install: () => {
        throw 'EMBEDDED_PAYLOAD_INVALID:blackops3patch_activate'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.install())
  expect(lines.at(-1)?.text).toContain('blackops3patch_activate')
})

test('uninstall that needs elevation offers it, like install', async () => {
  const { on, callsOf, confirmAnswers } = fakeBackend({ state: STATES.full })
  confirmAnswers(true)
  on('uninstall', () => {
    throw 'NEEDS_ELEVATION'
  })
  on('elevate', () => false)
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  expect(h.result.current.dir).toBe('/game')
  await act(() => h.result.current.uninstall())
  expect(callsOf('elevate')).toEqual([{ dir: '/game', resume: 'uninstall' }])
  expect(lines.filter((l) => l.error === 'NEEDS_ELEVATION').length).toBe(1)
  expect(lines.at(-1)?.text).toBe(t('error.elevateFailed'))
})

test('an accepted elevation closes this window without an error of its own', async () => {
  for (const action of ['install', 'uninstall'] as const) {
    lines.length = 0
    const b = fakeBackend({
      state: STATES.full,
      confirms: action === 'uninstall' ? [true] : [],
      overrides: {
        [action]: () => {
          throw ipc.NEEDS_ELEVATION
        },
        elevate: () => true,
        'plugin:process|exit': () => null,
      },
    })
    const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
    await settle()
    await act(() => h.result.current[action]())
    expect(b.callsOf('elevate')).toEqual([{ dir: '/game', resume: action }])
    expect(b.callsOf('plugin:process|exit')).toEqual([{ code: 0 }])
    expect(lines.map((l) => l.text)).not.toContain(t('error.elevateFailed'))
    h.unmount()
  }
})

test('a denied install that is not NEEDS_ELEVATION offers no elevation', async () => {
  const { callsOf } = fakeBackend({
    overrides: {
      install: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install())
  expect(callsOf('elevate')).toEqual([])
})

test('no folder, no install and no elevation offer', async () => {
  const { callsOf, lastConfirmText } = fakeBackend({ located: null })
  const h = renderHook(() => useInstaller({ log() {}, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect([callsOf('install'), callsOf('elevate')]).toEqual([[], []])
  expect(lastConfirmText()).toBe(null)
})

test('NEEDS_ELEVATION offers elevation for the chosen folder', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    located: '/game',
    overrides: {
      install: () => {
        throw ipc.NEEDS_ELEVATION
      },
      elevate: () => false,
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect(b.callsOf('elevate')).toEqual([{ dir: '/game', resume: 'install' }])
})

test('an elevate that core refuses logs the failure with its code and does not exit', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      install: () => {
        throw ipc.NEEDS_ELEVATION
      },
      elevate: () => {
        throw 'NOT_A_GAME_DIR'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect(b.callsOf('elevate')).toEqual([{ dir: '/game', resume: 'install' }])
  expect(lines.at(-1)).toMatchObject({ tone: 'error', error: 'NOT_A_GAME_DIR' })
  expect(lines.at(-1)?.text).toBe(t('error.elevateFailedReason', { reason: t('error.NOT_A_GAME_DIR') }))
  expect(lines.at(-1)?.text).toContain(t('error.NOT_A_GAME_DIR'))
})

test('a copy started elevated never offers elevation again', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install', wait_pid: 9 }),
      install: () => {
        throw ipc.NEEDS_ELEVATION
      },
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
      startup_args: () => ({ dir: folder, resume: 'install', wait_pid: 9 }),
      install: () => ({ exports_verified: 2 }),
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
    lines.length = 0
    const b = fakeBackend({
      state: STATES.notInstalled,
      overrides: {
        startup_args: () => ({ dir: null, resume, wait_pid: 9, refused: 'LINKED_GAME_DIR' }),
        install: () => {
          throw ipc.NEEDS_ELEVATION
        },
        elevate: () => false,
      },
    })
    const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
    await settle()
    expect(lines.filter((l) => l.tone === 'error').map((l) => l.text)).toEqual([t(`${resume}.failed`, { reason: t('error.LINKED_GAME_DIR') })])
    expect(h.result.current.dir).toBe('/game')
    await act(() => h.result.current.install(CFG))
    expect(b.callsOf('elevate')).toEqual([])
    h.unmount()
  }
})

test('an elevated start lists the other installs too, and keeps its own folder', async () => {
  fakeBackend({
    state: STATES.full,
    candidates: ['/steam/bo3'],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install', wait_pid: 9 }),
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  expect(h.result.current.dir).toBe('/game')
  expect(h.result.current.otherCopy).toBe(true)
})

test('an elevated start still resumes when the search for other installs fails', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install', wait_pid: 9 }),
      locate_games: () => {
        throw 'IO_ERROR'
      },
      install: () => ({ exports_verified: 2 }),
    },
  })
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
})

test('an elevated start the user declines writes nothing', async () => {
  const folder = 'C:\\Users\\me\\Downloads\\not-what-I-picked'
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    confirms: [false],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'install', wait_pid: 9 }),
      install: () => ({ exports_verified: 2 }),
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
      startup_args: () => ({ dir: folder, resume: 'install', wait_pid: 9 }),
      install: () => ({ exports_verified: 2 }),
    },
  })
  expect(fake.lastConfirmText()).toBe(t('install.confirmResumeBody', { folder }))
  expect(fake.callsOf('install')).toEqual([{ dir: folder }])
  expect(fake.saves).toEqual([])
})

test('an elevated start resuming an uninstall asks the uninstall confirm and uninstalls', async () => {
  const folder = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\BO3'
  const { backend: fake } = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'uninstall', wait_pid: 9 }),
      uninstall: () => ({ restored_dsound: false, foreign_dsound_left: false }),
      install: () => ({ exports_verified: 2 }),
    },
  })
  expect(fake.lastConfirmText()).toBe(t('uninstall.confirmResumeBody', { folder }))
  expect(fake.lastConfirmOptions()).toMatchObject({ title: t('uninstall.confirmResumeTitle'), okLabel: t('uninstall.confirmOk') })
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
      startup_args: () => ({ dir: folder, resume: 'uninstall', wait_pid: 9 }),
    },
  })
  expect(declined.backend.callsOf('uninstall')).toEqual([])
  expect(declined.backend.callsOf('install')).toEqual([])
  const denied = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: folder, resume: 'uninstall', wait_pid: 9 }),
      uninstall: () => {
        throw ipc.NEEDS_ELEVATION
      },
      elevate: () => false,
    },
  })
  expect(denied.backend.callsOf('uninstall')).toHaveLength(1)
  expect(denied.backend.callsOf('elevate')).toEqual([])
})

test('an elevated copy does not launch the game, and says why', async () => {
  const f = fakeBackend({ state: STATES.full, info: { ...INFO, elevated: true }, overrides: { launch_game: () => null } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toEqual([])
  expect(lines.at(-1)).toMatchObject({ tone: 'error', error: 'RUNS_ELEVATED', text: t('log.launchFailed', { reason: t('error.RUNS_ELEVATED') }) })
})

test('an elevated start without resume adopts the folder and installs nothing', async () => {
  const { backend: fake } = await mountApp({
    state: STATES.notInstalled,
    overrides: {
      startup_args: () => ({ dir: 'D:\\BO3', resume: null, wait_pid: null }),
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

test("install(cfg) into a folder that is not the game's writes no conf and logs one error", async () => {
  const b = fakeBackend({
    state: STATES.notGameDir,
    overrides: {
      install: () => {
        throw 'NOT_A_GAME_DIR'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect(b.saves).toEqual([])
  expect(lines.filter((l) => l.tone === 'error').map((l) => l.text)).toEqual([t('install.failed', { reason: t('error.NOT_A_GAME_DIR') })])
})

test('uninstall asks with the folder in the text, and No sends nothing', async () => {
  const b = fakeBackend()
  b.confirmAnswers(false)
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.uninstall())
  expect(b.lastConfirmText()).toBe(t('uninstall.confirmBody', { folder: '/game' }))
  expect(b.callsOf('uninstall')).toEqual([])
})

test('uninstall on Yes removes, logs success and reprobes', async () => {
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: false, foreign_dsound_left: false }) } })
  b.confirmAnswers(true)
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  const before = b.callsOf('install_state').length
  await act(() => h.result.current.uninstall())
  expect(b.callsOf('uninstall')).toEqual([{ dir: '/game' }])
  expect(lines.at(-1)).toEqual({ text: t('uninstall.succeeded', { folder: '/game' }), tone: 'success' })
  expect(b.callsOf('install_state').length).toBe(before + 1)
})

test('an uninstall empties the mod answers it deleted with the patch folder', async () => {
  const b = fakeBackend({ modAnswers: [{ sha256: 'aa', answer: 'allow', name: 'x.dll' }], modAnswersModified: 1 })
  b.confirmAnswers(true)
  b.on('uninstall', () => {
    b.on('list_mod_answers', () => ({ entries: [], modified_secs: null }))
    return { restored_dsound: false, foreign_dsound_left: false }
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect(h.result.current.modAnswers.entries).toHaveLength(1)
  await act(() => h.result.current.uninstall())
  expect(h.result.current.modAnswers).toEqual({ entries: [], modifiedMs: null })
})

test('an uninstall that put the moved-aside dsound.dll back says so after the success line', async () => {
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: true, foreign_dsound_left: false }) } })
  b.confirmAnswers(true)
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.uninstall())
  expect(lines.slice(-2)).toEqual([
    { text: t('uninstall.succeeded', { folder: '/game' }), tone: 'success' },
    { text: t('uninstall.restoredDsound'), tone: 'info' },
  ])
})

test('an uninstall that found another dsound.dll in place says it and the backup were left alone', async () => {
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: false, foreign_dsound_left: true }) } })
  b.confirmAnswers(true)
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.uninstall())
  expect(lines.slice(-2)).toEqual([
    { text: t('uninstall.succeeded', { folder: '/game' }), tone: 'success' },
    { text: t('uninstall.foreignDsoundLeft'), tone: 'info' },
  ])
  expect(lines.at(-1)?.text).toContain('dsound.dll.before-blackops3patch')
  expect(lines.map((l) => l.text)).not.toContain(t('uninstall.restoredDsound'))
})

test('an uninstall that kept a damaged dsound.dll aside names the file', async () => {
  const kept = 'dsound.dll.before-blackops3patch.damaged'
  const b = fakeBackend({ overrides: { uninstall: () => ({ restored_dsound: false, foreign_dsound_left: false, damaged_backup: kept }) } })
  b.confirmAnswers(true)
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.uninstall())
  expect(lines.at(-1)?.text).toContain(kept)
})

test('an install that kept an earlier backup names both files', async () => {
  const moved = 'dsound.dll.before-blackops3patch'
  const kept = 'dsound.dll.before-blackops3patch.older'
  fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      install: () => ({ exports_verified: 2, displaced_dsound: moved, older_backup: kept }),
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect(lines.map((l) => l.text)).toContain(t('install.displacedDsound', { backup: moved }))
  expect(lines.some((l) => l.text.includes(kept))).toBe(true)
})

test('browse adopts the picked folder; a cancelled picker changes nothing', async () => {
  const b = fakeBackend({ picked: 'D:\\Games\\BO3' })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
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

test('no folder found reports it and hands null to onFirstProbe', async () => {
  fakeBackend({ located: null })
  const seen: unknown[] = []
  renderHook(() => useInstaller({ log, onFirstProbe: (s) => seen.push(s) }))
  await settle()
  expect(seen).toEqual([null])
  expect(lines).toContainEqual({ text: t('log.gameFolderNotFound'), tone: 'info' })
})

test('a successful install logs exactly one success entry and no error', async () => {
  fakeBackend({ overrides: { install: () => ({ exports_verified: 2 }) } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  lines.length = 0
  await act(() => h.result.current.install())
  expect(lines.filter((l) => l.tone === 'success').map((l) => l.text)).toEqual([t('install.exportsVerified', { count: 2 })])
  expect(lines.filter((l) => l.tone === 'error')).toEqual([])
})

test('a failing install logs exactly one error entry and no success', async () => {
  fakeBackend({
    overrides: {
      install: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  lines.length = 0
  await act(() => h.result.current.install())
  expect(lines.filter((l) => l.tone === 'error').map((l) => l.text)).toEqual([t('install.failed', { reason: t('error.ACCESS_DENIED') })])
  expect(lines.filter((l) => l.tone === 'success')).toEqual([])
})

const UNTRIMMED = { ...CFG, playername: ' Bob\t', networkpassword: '\t pass word  ' }
const order = (b: ReturnType<typeof fakeBackend>) => b.calls.map((c) => c.cmd).filter((c) => c === 'save_config' || c === 'install')

test('install(cfg) on a folder without a conf saves the trimmed settings, then installs', async () => {
  const b = fakeBackend({ state: STATES.fullNoConf, overrides: { install: () => ({ exports_verified: 2 }) } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.install(UNTRIMMED))
  expect(order(b)).toEqual(['save_config', 'install'])
  expect(b.saves).toEqual([{ dir: '/game', cfg: trimmedForSave(UNTRIMMED) }])
})

test('install(cfg) does not install when writing the missing conf fails for a reason elevation cannot fix', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      save_config: () => {
        throw 'DISK_FULL'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  lines.length = 0
  await act(() => h.result.current.install(CFG))
  expect(b.callsOf('install')).toEqual([])
  const errors = lines.filter((l) => l.tone === 'error')
  expect(errors.length).toBe(1)
  expect(errors[0]).toMatchObject({ text: t('config.saveFailed', { reason: t('error.DISK_FULL') }), error: 'DISK_FULL' })
})

test('a denied conf write still reaches install, which offers elevation; one error entry', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      save_config: () => {
        throw 'ACCESS_DENIED'
      },
      install: () => {
        throw ipc.NEEDS_ELEVATION
      },
      elevate: () => false,
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  lines.length = 0
  await act(() => h.result.current.install(CFG))
  expect(order(b)).toEqual(['save_config', 'install'])
  expect(b.callsOf('elevate').length).toBe(1)
  expect(lines.filter((l) => l.tone === 'error').map((l) => l.text)).toEqual([t('install.failed', { reason: t('error.NEEDS_ELEVATION') }), t('error.elevateFailed')])
})

test('a denied conf write followed by a successful install still says the settings were not saved', async () => {
  const b = fakeBackend({
    state: STATES.notInstalled,
    overrides: {
      save_config: () => {
        throw 'ACCESS_DENIED'
      },
      install: () => ({ exports_verified: 2 }),
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  lines.length = 0
  await act(() => h.result.current.install(CFG))
  expect(order(b)).toEqual(['save_config', 'install'])
  const errors = lines.filter((l) => l.tone === 'error')
  expect(errors.length).toBe(1)
  expect(errors[0]).toMatchObject({ text: t('config.saveFailed', { reason: t('error.ACCESS_DENIED') }), error: 'ACCESS_DENIED' })
})

test('install(cfg) leaves an existing conf alone', async () => {
  const b = fakeBackend({ state: STATES.proxyOnly, overrides: { install: () => ({ exports_verified: 2 }) } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect(order(b)).toEqual(['install'])
})

const protOf = (state: InstallState) => protectionOf('/game', state, fileNames(INFO))

test('Play on a partial install asks first; No launches nothing, Yes launches', async () => {
  const fake = fakeBackend({ state: STATES.proxyOnly, overrides: { launch_game: () => null } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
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
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  expect(h.result.current.dir).toBe('/a/BO3')
  expect(h.result.current.candidates).toEqual(['/a/BO3', '/b/BO3'])
  expect(fake.callsOf('install_state')).toEqual([{ dir: '/a/BO3' }])
  expect(lines).toContainEqual({ text: t('log.foundGameFolder', { folder: '/a/BO3' }), tone: 'info' })
})

test('choosing a candidate adopts it, logs it and writes nothing', async () => {
  const fake = fakeBackend({ candidates: ['/a/BO3', '/b/BO3'] })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.choose('/b/BO3'))
  expect(h.result.current.dir).toBe('/b/BO3')
  expect(fake.callsOf('install_state').at(-1)).toEqual({ dir: '/b/BO3' })
  expect(lines).toContainEqual({ text: t('log.gameFolderSet', { folder: '/b/BO3' }), tone: 'info' })
  expect(fake.saves).toEqual([])
})

test('Play warns when the adopted copy is not the one Steam starts', async () => {
  const f = fakeBackend({ state: STATES.full, candidates: ['/a/BO3', '/b/BO3'], overrides: { launch_game: () => null } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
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
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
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
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(fake.lastConfirmText()).toBe(null)
  expect(fake.callsOf('launch_game')).toHaveLength(1)
})

test('install asks before moving a foreign dsound.dll; No installs nothing and writes no conf', async () => {
  const fake = fakeBackend({ state: { ...STATES.foreign, conf_exists: false }, overrides: { install: () => ({ exports_verified: 2 }) } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  fake.confirmAnswers(false)
  await act(() => h.result.current.install(CFG))
  expect(fake.callsOf('install')).toHaveLength(0)
  expect(fake.callsOf('save_config')).toHaveLength(0)
  expect(fake.lastConfirmText()).toContain(INFO.proxy_backup)
  expect(fake.lastConfirmText()).toBe(t('install.confirmForeignBody', { file: INFO.proxy_dll, backup: INFO.proxy_backup }))
  expect(fake.lastConfirmOptions()).toMatchObject({ title: en['install.confirmForeignTitle'] })
  fake.confirmAnswers(true)
  await act(() => h.result.current.install(CFG))
  expect(fake.callsOf('install')).toHaveLength(1)
})

test('install into a folder with no foreign dsound.dll asks nothing', async () => {
  const fake = fakeBackend({ state: STATES.proxyOnly, overrides: { install: () => ({ exports_verified: 2 }) } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.install(CFG))
  expect(fake.lastConfirmText()).toBe(null)
  expect(fake.callsOf('install')).toHaveLength(1)
})

const MOD_A = { sha256: 'ab'.repeat(32), answer: 'allow', name: 'x.dll' }
const MOD_B = { sha256: 'cd'.repeat(32), answer: 'deny', name: 'y.dll' }

test('mod answers arrive as entries plus the file time in milliseconds', async () => {
  fakeBackend({ state: STATES.full, modAnswers: [MOD_A, MOD_B], modAnswersModified: 1_790_000_000 })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect(h.result.current.modAnswers).toEqual({ entries: [MOD_A, MOD_B], modifiedMs: 1_790_000_000_000 })
})

test("a new folder whose mod answers cannot be read does not show the last folder's", async () => {
  const fake = fakeBackend({ candidates: ['/a', '/b'], modAnswers: [MOD_A] })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect(h.result.current.modAnswers.entries).toEqual([MOD_A])
  fake.on('list_mod_answers', () => {
    throw 'ACCESS_DENIED'
  })
  await act(() => h.result.current.choose('/b'))
  expect(h.result.current.modAnswers.entries).toEqual([])
  expect(lines.filter((l) => l.tone === 'error').map((l) => l.text)).toEqual([t('mods.loadFailed', { reason: t('error.ACCESS_DENIED') })])
})

test('coming back to the window lists the mod answers given in game, and logs a lasting read failure once', async () => {
  const fake = fakeBackend({ state: STATES.full })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  const comeBack = async () => {
    act(() => fake.focusWindow(false, true))
    await settle()
  }
  fake.on('list_mod_answers', () => ({ entries: [MOD_A], modified_secs: null }))
  await comeBack()
  expect(h.result.current.modAnswers.entries).toEqual([MOD_A])
  fake.on('list_mod_answers', () => {
    throw 'ACCESS_DENIED'
  })
  const failures = () => lines.filter((l) => l.error === 'ACCESS_DENIED').length
  await comeBack()
  await comeBack()
  expect(h.result.current.modAnswers.entries).toEqual([MOD_A])
  expect(failures()).toBe(1)
  fake.on('list_mod_answers', () => ({ entries: [MOD_A], modified_secs: null }))
  await comeBack()
  fake.on('list_mod_answers', () => {
    throw 'ACCESS_DENIED'
  })
  await comeBack()
  expect(failures()).toBe(2)
  await act(() => h.result.current.choose('/b'))
  await settle()
  expect(failures()).toBe(3)
})

test('a mod answers file with no time keeps modifiedMs null', async () => {
  fakeBackend({ state: STATES.full, modAnswers: [MOD_A] })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect(h.result.current.modAnswers).toEqual({ entries: [MOD_A], modifiedMs: null })
})

test('a clear that fails while the game runs is one sentence and leaves the list as it was', async () => {
  const fake = fakeBackend({ state: STATES.full, modAnswers: [MOD_A, MOD_B] })
  fake.on('clear_mod_answers', () => {
    throw 'GAME_IS_RUNNING'
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  await act(() => h.result.current.clearModAnswers())
  const errors = lines.filter((l) => l.tone === 'error')
  expect(errors.length).toBe(1)
  expect(nth(errors, 0).text).toContain(en['error.GAME_IS_RUNNING'])
  expect(h.result.current.modAnswers.entries).toEqual([MOD_A, MOD_B])
})

test('last_session is read with each probe of a game folder, and a failure leaves it null quietly', async () => {
  const report = { session: { kind: 'no_checklist' as const }, log_modified_secs: null, installed_secs: 5, launch_option_confirmed: false }
  const b = fakeBackend({ state: STATES.full, lastSession: report, overrides: { install: () => ({ exports_verified: 2 }) } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect<unknown>(h.result.current.lastSession).toEqual(report)
  await act(() => h.result.current.install())
  expect(b.callsOf('last_session')).toEqual([{ dir: '/game' }, { dir: '/game' }])
  b.on('last_session', () => {
    throw 'ACCESS_DENIED'
  })
  await act(() => h.result.current.refresh('/game'))
  expect(h.result.current.lastSession).toBe(null)
  expect(lines.some((l) => l.tone === 'error')).toBe(false)
})

test("a folder that is not the game's is not asked for a last session", async () => {
  const b = fakeBackend({ state: STATES.notGameDir })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect(b.callsOf('last_session')).toEqual([])
  expect(h.result.current.lastSession).toBe(null)
})

function deferred<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>((r) => {
    resolve = r
  })
  return { promise, resolve: (value: T) => resolve(value) }
}

test('a folder picked while start-up discovery runs is not replaced by the found one', async () => {
  const located = deferred<string[]>()
  const seen: unknown[] = []
  const fake = fakeBackend({ overrides: { locate_games: () => located.promise } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: (s) => seen.push(s) }))
  await act(() => h.result.current.choose('/mine'))
  located.resolve(['/found'])
  await settle()
  expect(h.result.current.dir).toBe('/mine')
  expect(h.result.current.candidates).toEqual(['/found'])
  expect(fake.callsOf('install_state')).toEqual([{ dir: '/mine' }])
  expect(lines.map((l) => l.text)).not.toContain(t('log.foundGameFolder', { folder: '/found' }))
  expect(seen).toEqual([])
})

test("a slow probe of a folder since left does not overwrite the adopted folder's state", async () => {
  const slow = deferred<InstallState>()
  const fake = fakeBackend({ candidates: ['/a', '/b'] })
  fake.on('install_state', ({ dir }) => (dir === '/a' ? slow.promise : STATES.notGameDir))
  fake.on('list_mod_answers', ({ dir }) =>
    dir === '/a' ? slow.promise.then(() => ({ entries: [{ sha256: 'x', name: 'A' }], modified_secs: null })) : { entries: [], modified_secs: null },
  )
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  expect(h.result.current.dir).toBe('/a')
  await act(() => h.result.current.choose('/b'))
  slow.resolve(STATES.full)
  await settle()
  expect(h.result.current.dir).toBe('/b')
  expect(h.result.current.state).toEqual(STATES.notGameDir)
  expect(h.result.current.modAnswers.entries).toEqual([])
})

test('for one folder the newest probe wins even when an older one answers last', async () => {
  const slow = deferred<InstallState>()
  const fake = fakeBackend({ state: STATES.notInstalled })
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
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

test('a folder picker that fails is logged, not left as an unhandled rejection', async () => {
  fakeBackend()
  const h = renderHook(() => useInstaller({ log, onFirstProbe: () => {} }))
  await settle()
  ipc.setDialogApi({
    open: async () => {
      throw 'NO_PORTAL'
    },
    confirm: async () => false,
  })
  await act(() => h.result.current.browse())
  expect(lines.at(-1)).toMatchObject({ tone: 'error', error: 'NO_PORTAL' })
  expect(lines.at(-1)?.text).toStartWith("Couldn't open the folder picker:")
  expect(h.result.current.dir).toBe('/game')
  expect(h.result.current.busy).toBe(null)
})

test('an elevated resume goes on when the conf cannot be read, and leaves it alone', async () => {
  const { backend: fake } = await mountApp({
    state: { ...STATES.notInstalled, conf_exists: false },
    confirms: [true],
    overrides: {
      startup_args: () => ({ dir: '/game', resume: 'install', wait_pid: 9 }),
      load_config: () => {
        throw 'ACCESS_DENIED'
      },
      install: () => ({ exports_verified: 2 }),
    },
  })
  expect(fake.callsOf('install')).toEqual([{ dir: '/game' }])
  expect(fake.saves).toEqual([])
})

test('Play warns for a browsed copy when Steam has only the other one', async () => {
  const f = fakeBackend({ state: STATES.full, candidates: ['/a/BO3'], picked: '/b/BO3', overrides: { launch_game: () => null } })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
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
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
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
      steam_starts: () => {
        throw 'IO_OTHER'
      },
    },
  })
  const h = renderHook(() => useInstaller({ log, onFirstProbe() {} }))
  await settle()
  await act(() => h.result.current.browse())
  await settle()
  expect(h.result.current.otherCopy).toBe(true)
  f.confirmAnswers(false)
  await act(() => h.result.current.launch(protOf(STATES.full)))
  expect(f.callsOf('launch_game')).toHaveLength(0)
})
