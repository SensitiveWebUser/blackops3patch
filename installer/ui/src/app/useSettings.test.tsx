// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, jest, beforeEach } from 'bun:test'
import { act } from 'react'
import { SAVE_WAIT_MS, saveTopic, useSettings as useSettingsWith } from './useSettings'
import { t } from '../i18n'
import { useDom, noticeRecorder } from '../testing/dom'
import { fakeBackend, fails } from '../testing/fakeBackend'
import { CFG } from '../testing/fixtures'
import * as ipc from '../lib/ipc'
import type { PatchConfig } from '../lib/ipc'

const { renderHook, settle, advance } = useDom({ fakeTimers: true })

const { lines, over, notify, settled } = noticeRecorder()
beforeEach(() => {
  lines.length = 0
  over.length = 0
})
const useSettings = (options: Omit<Parameters<typeof useSettingsWith>[0], 'notify' | 'settled'>) => useSettingsWith({ ...options, notify, settled })
const settings = async () => {
  const h = renderHook(() => useSettings({ dir: '/game', onSaved() {} }))
  await settle()
  return h
}

test("loaded says when the form holds the folder's conf, and stays false when the load fails", async () => {
  const b = fakeBackend({ cfg: { ...CFG, playername: 'Zed' } })
  let dir = '/game'
  const h = renderHook(() => useSettings({ dir, onSaved: () => {} }))
  expect(h.result.current.loaded).toBe(false)
  await settle()
  expect(h.result.current.loaded).toBe(true)
  expect(h.result.current.cfg).toEqual({ ...CFG, playername: 'Zed' })
  b.on('load_config', fails('unreadable'))
  dir = '/other'
  await h.rerender()
  await settle()
  expect(h.result.current.loaded).toBe(false)
  dir = '/game'
  await h.rerender()
  await settle()
  expect(h.result.current.loaded).toBe(false)
})

test('two typed edits inside the debounce save once, merged and trimmed, then reprobe', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const onSaved = jest.fn()
  const h = renderHook(() => useSettings({ dir: '/game', onSaved }))
  await settle()
  act(() => {
    h.result.current.edit({ playername: ' Al ' })
    h.result.current.edit({ networkpassword: 'pw' })
  })
  await advance(749)
  expect(saves).toEqual([])
  await advance(1)
  expect(saves).toEqual([{ dir: '/game', cfg: { ...CFG, playername: 'Al', networkpassword: 'pw' } }])
  expect(onSaved).toHaveBeenCalledWith('/game')
})

test('an edit before a folder exists schedules no save (current behaviour)', async () => {
  const { saves } = fakeBackend()
  const h = renderHook(() => useSettings({ dir: null, onSaved: () => {} }))
  act(() => h.result.current.edit({ playername: 'x' }))
  await advance(750)
  expect(saves).toEqual([])
  expect(h.result.current.cfg.playername).toBe('x')
})

test('a failed save is kept with its error until a save works, and Try again sends the newest values', async () => {
  const { on, saves } = fakeBackend({
    overrides: {
      save_config: fails('DISK_FULL'),
    },
  })
  const h = await settings()
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  expect(h.result.current.unsaved).toMatchObject({ folder: '/game', error: 'DISK_FULL' })
  act(() => h.result.current.edit({ playername: 'newest' }))
  await advance(750)
  expect(h.result.current.unsaved?.error).toBe('DISK_FULL')
  on('save_config', () => null)
  act(() => h.result.current.retrySave())
  await settle()
  expect(h.result.current.unsaved).toBeNull()
  expect([lines, over]).toEqual([[], [saveTopic('/game')]])
  expect(saves.at(-1)?.cfg).toMatchObject({ playername: 'newest', debuglog: true })
})

test('a failed save is not retried after an uninstall', async () => {
  const { on, saves } = fakeBackend({ cfg: CFG })
  on('save_config', fails('ACCESS_DENIED'))
  let locked = false
  const h = renderHook(() => useSettings({ dir: '/game', locked, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'x' }))
  await advance(750)
  await act(() => h.result.current.cancelPending())
  locked = true
  await h.rerender()
  await settle()
  locked = false
  await h.rerender()
  await settle()
  expect(saves).toHaveLength(1)
})

test("a save to the last folder that fails after the switch is a notification, and leaves the new folder's form alone", async () => {
  const failFirst = Promise.withResolvers<null>()
  const { on, saves } = fakeBackend({
    overrides: {
      save_config: ({ dir }) => {
        if (dir === '/b') throw 'ACCESS_DENIED'
        return failFirst.promise
      },
    },
  })
  let dir = '/a'
  let locked = false
  const h = renderHook(() => useSettings({ dir, locked, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  dir = '/b'
  h.rerender()
  await settle()
  failFirst.reject('ACCESS_DENIED')
  await settle()
  expect([h.result.current.loaded, h.result.current.unsaved]).toEqual([true, null])
  const lost = { topic: saveTopic('/a'), tone: 'error' as const, text: t('config.saveFailed', { folder: '/a', reason: t('error.ACCESS_DENIED') }), error: 'ACCESS_DENIED' }
  expect(lines).toEqual([lost])
  locked = true
  h.rerender()
  locked = false
  h.rerender()
  await settle()
  expect(saves).toHaveLength(1)
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  expect(h.result.current.unsaved).toEqual({ folder: '/b', error: 'ACCESS_DENIED' })
  expect(lines).toEqual([lost])
  on('save_config', () => null)
  act(() => h.result.current.retrySave())
  await settle()
  expect(over).toEqual([saveTopic('/b')])
})

test('looking again keeps values that could not be saved, typing that waits, and a space being typed', async () => {
  const b = fakeBackend({ cfg: CFG })
  const h = await settings()
  const look = async () => {
    act(() => h.result.current.lookAgain())
    await settle()
  }
  act(() => h.result.current.edit({ playername: 'Al ' }))
  await look()
  expect([b.callsOf('load_config').length, b.saves.length]).toEqual([1, 0])
  await advance(750)
  b.on('load_config', () => ({ ...CFG, playername: 'Al' }))
  await look()
  expect(b.callsOf('load_config')).toHaveLength(2)
  expect(h.result.current.cfg.playername).toBe('Al ')
  b.on('save_config', fails('DISK_FULL'))
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  await look()
  expect(b.callsOf('load_config')).toHaveLength(2)
  expect(h.result.current.cfg.debuglog).toBe(true)
  expect(h.result.current.unsaved).toEqual({ folder: '/game', error: 'DISK_FULL' })
})

test('a save on its way that fails while looking again keeps the values', async () => {
  const fail = Promise.withResolvers<null>()
  const b = fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: () => fail.promise,
    },
  })
  const h = await settings()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  act(() => h.result.current.lookAgain())
  await settle()
  fail.reject('DISK_FULL')
  await settle()
  expect(b.callsOf('load_config')).toHaveLength(1)
  expect(h.result.current.cfg.debuglog).toBe(true)
})

test('a file that cannot be read while looking again locks the form, and is read once it can be', async () => {
  const b = fakeBackend({ cfg: CFG })
  const h = await settings()
  b.on('load_config', fails('ACCESS_DENIED'))
  act(() => h.result.current.lookAgain())
  await settle()
  expect([h.result.current.loaded, h.result.current.unread?.error]).toEqual([false, 'ACCESS_DENIED'])
  b.on('load_config', () => CFG)
  act(() => h.result.current.lookAgain())
  await settle()
  expect([h.result.current.loaded, h.result.current.unread]).toEqual([true, null])
})

test('a settings save that is denied never offers elevation', async () => {
  const { on, callsOf } = fakeBackend()
  on('save_config', fails('ACCESS_DENIED'))
  const h = await settings()
  act(() => h.result.current.edit({ playername: 'b' }))
  await advance(750)
  expect(callsOf('elevate')).toEqual([])
  expect(h.result.current.unsaved?.error).toBe('ACCESS_DENIED')
})

test('a failed load keeps its error', async () => {
  fakeBackend({
    overrides: {
      load_config: fails('ACCESS_DENIED'),
    },
  })
  const h = await settings()
  expect(h.result.current.unread).toEqual({ folder: '/game', error: 'ACCESS_DENIED' })
})

function answer(pending: Record<string, (cfg: PatchConfig) => void>, dir: string, cfg: PatchConfig) {
  const resolve = pending[dir]
  if (!resolve) throw new Error(`no pending load_config for ${dir}`)
  resolve(cfg)
}

test('a slow load for the previous folder never lands over the new folder', async () => {
  const pending: Record<string, (cfg: PatchConfig) => void> = {}
  fakeBackend({
    overrides: {
      load_config: ({ dir }) =>
        new Promise((r) => {
          pending[dir] = r
        }),
    },
  })
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  dir = '/b'
  await h.rerender()
  await settle()
  answer(pending, '/b', { ...CFG, playername: 'B' })
  await settle()
  answer(pending, '/a', { ...CFG, playername: 'A' })
  await settle()
  expect(h.result.current.cfg.playername).toBe('B')
})

test('a new reload key re-reads the same folder', async () => {
  let name = 'Bob'
  const { callsOf } = fakeBackend({ overrides: { load_config: () => ({ ...CFG, playername: name }) } })
  let reloadKey = 1
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, onSaved() {} }))
  await settle()
  name = 'Zed'
  await h.rerender()
  await settle()
  expect(callsOf('load_config').length).toBe(1)
  reloadKey = 2
  await h.rerender()
  await settle()
  expect(callsOf('load_config')).toEqual([{ dir: '/game' }, { dir: '/game' }])
  expect(h.result.current.cfg.playername).toBe('Zed')
})

test('the default player name fills an empty form until the conf loads, and the conf wins', async () => {
  const release = Promise.withResolvers<unknown>()
  fakeBackend({
    overrides: {
      load_config: () => release.promise,
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', onSaved() {}, defaultPlayername: 'Unknown Soldier' }))
  await settle()
  expect(h.result.current.cfg.playername).toBe('Unknown Soldier')
  release.resolve({ ...CFG, playername: 'Bob' })
  await settle()
  expect(h.result.current.cfg.playername).toBe('Bob')
})

test('a default player name that arrives after the conf changes nothing, even an empty name', async () => {
  fakeBackend({ cfg: { ...CFG, playername: '' } })
  let defaultPlayername: string | undefined
  const h = renderHook(() => useSettings({ dir: '/game', onSaved() {}, defaultPlayername }))
  await settle()
  defaultPlayername = 'Unknown Soldier'
  await h.rerender()
  await settle()
  expect(h.result.current.cfg.playername).toBe('')
})

test('a locked form keeps edits on screen but schedules no save', async () => {
  const { saves } = fakeBackend()
  const h = renderHook(() => useSettings({ dir: '/x', locked: true, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'x' }))
  await advance(2000)
  expect(saves).toEqual([])
  expect(h.result.current.cfg.playername).toBe('x')
})

test("an edit in a new folder inside the debounce does not cancel the old folder's save", async () => {
  const { saves } = fakeBackend()
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'A' }))
  await advance(300)
  dir = '/b'
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'B' }))
  await advance(750)
  expect(saves.map((s) => [s.dir, s.cfg.playername])).toEqual([
    ['/a', 'A'],
    ['/b', 'B'],
  ])
})

test('re-picking the same folder inside the debounce saves the edit before re-reading', async () => {
  let onDisk = { ...CFG }
  const { calls } = fakeBackend({
    overrides: {
      load_config: () => ({ ...onDisk }),
      save_config: ({ cfg }) => {
        onDisk = { ...cfg }
        return null
      },
    },
  })
  let reloadKey = 1
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'Edited' }))
  await advance(300)
  reloadKey = 2
  await h.rerender()
  await settle()
  expect(calls.map((c) => c.cmd)).toEqual(['load_config', 'save_config', 'load_config'])
  expect(h.result.current.cfg.playername).toBe('Edited')
  await advance(750)
  expect(calls.filter((c) => c.cmd === 'save_config')).toHaveLength(1)
})

test('another write to the conf goes after the waiting edit, which the debounce does not save again', async () => {
  const { calls, saves } = fakeBackend({ cfg: CFG, overrides: { set_beta_choice: () => true } })
  const onSaved = jest.fn()
  const h = renderHook(() => useSettings({ dir: '/game', onSaved }))
  await settle()
  act(() => h.result.current.edit({ playername: ' Al ' }))
  await act(async () => void (await h.result.current.writeAlso('/game', () => ipc.setBetaChoice('/game', 'NET-042', 'enforce'))))
  expect(calls.map((c) => c.cmd)).toEqual(['load_config', 'save_config', 'set_beta_choice'])
  expect(saves).toEqual([{ dir: '/game', cfg: { ...CFG, playername: 'Al' } }])
  expect(onSaved).toHaveBeenCalledWith('/game')
  await advance(2000)
  expect(saves).toHaveLength(1)
})

test('another write to the conf with no edit waiting saves nothing', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const h = await settings()
  await act(async () => void (await h.result.current.writeAlso('/game', async () => {})))
  await advance(2000)
  expect(saves).toEqual([])
})

test('flushAll saves what waits in every folder and ends once the writes have, without the reprobe', async () => {
  const finish = Promise.withResolvers<null>()
  const { saves } = fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: ({ dir }) => (dir === '/b' ? finish.promise : null),
    },
  })
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, onSaved: () => new Promise(() => {}) }))
  await settle()
  act(() => h.result.current.edit({ playername: 'A' }))
  dir = '/b'
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'B' }))
  let ended = false
  act(() => {
    void h.result.current.flushAll().then(() => {
      ended = true
    })
  })
  await settle()
  expect(saves.map((s) => [s.dir, s.cfg.playername])).toEqual([
    ['/a', 'A'],
    ['/b', 'B'],
  ])
  expect(ended).toBe(false)
  finish.resolve(null)
  await settle()
  expect(ended).toBe(true)
})

test('flushAll ends when a save fails', async () => {
  fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: fails('GAME_IS_RUNNING'),
    },
  })
  const h = await settings()
  act(() => h.result.current.edit({ playername: 'x' }))
  await act(() => h.result.current.flushAll())
})

test('unmounting drops a waiting edit: no save after the hook is gone', async () => {
  const { saves } = fakeBackend({
    overrides: {
      save_config: fails('DISK_FULL'),
    },
  })
  const h = await settings()
  act(() => h.result.current.edit({ playername: 'x' }))
  h.unmount()
  await advance(750)
  expect(saves).toEqual([])
})

test("an edit before the new folder's conf loads is not saved over it with the last folder's values", async () => {
  const pending: Record<string, (cfg: PatchConfig) => void> = {}
  const { saves } = fakeBackend({
    overrides: {
      load_config: ({ dir }) =>
        dir === '/a'
          ? { ...CFG, playername: 'A' }
          : new Promise((r) => {
              pending[dir] = r
            }),
    },
  })
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  dir = '/b'
  await h.rerender()
  expect(h.result.current.loaded).toBe(false)
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  expect(saves).toEqual([])
  expect(h.result.current.cfg.debuglog).toBe(CFG.debuglog)
  answer(pending, '/b', { ...CFG, playername: 'B' })
  await settle()
  expect(h.result.current.loaded).toBe(true)
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  expect(saves).toEqual([{ dir: '/b', cfg: { ...CFG, playername: 'B', debuglog: true } }])
})

test('a conf that could not be read is never saved over, and a retry reads it and saving works again', async () => {
  const b = fakeBackend({
    overrides: {
      load_config: fails('GAME_IS_RUNNING'),
    },
  })
  const h = await settings()
  expect(h.result.current.unread).not.toBeNull()
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  await act(() => h.result.current.flushAll())
  expect(b.saves).toEqual([])
  b.on('load_config', () => ({ ...CFG, playername: 'Mine', networkpassword: 'pw' }))
  act(() => h.result.current.reload())
  await settle()
  expect(h.result.current.unread).toBeNull()
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  expect(b.saves).toEqual([{ dir: '/game', cfg: { ...CFG, playername: 'Mine', networkpassword: 'pw', debuglog: true } }])
})

test('a re-read that fails stops saving the values read before, a waiting edit included', async () => {
  const b = fakeBackend()
  let reloadKey = 1
  const fail = Promise.withResolvers<null>()
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, onSaved() {} }))
  await settle()
  b.on('load_config', () => fail.promise)
  reloadKey = 2
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'during' }))
  fail.reject('ACCESS_DENIED')
  await settle()
  act(() => h.result.current.edit({ playername: 'after' }))
  await advance(2000)
  expect(b.saves).toEqual([])
  expect(h.result.current.unread).not.toBeNull()
})

const reRead = async (onDisk: PatchConfig = CFG) => {
  const b = fakeBackend({ cfg: CFG })
  const h = await settings()
  const answers: ReturnType<typeof Promise.withResolvers<PatchConfig>>[] = []
  b.on('load_config', () => {
    const answer = Promise.withResolvers<PatchConfig>()
    answers.push(answer)
    return answer.promise
  })
  act(() => h.result.current.lookAgain())
  await settle()
  return { ...b, h, answers, land: () => answers[0]!.resolve(onDisk) }
}
const BY_HAND = { ...CFG, playername: 'By hand', networkpassword: 'new' }

test('a switch flipped while the conf is re-read is saved once it has been, with what the file holds', async () => {
  const { h, saves, answers, land } = await reRead(BY_HAND)
  act(() => h.result.current.edit({ privacymode: true }))
  await settle()
  expect(h.result.current.cfg.privacymode).toBe(true)
  expect(saves).toEqual([])
  land()
  await settle()
  const want = { ...BY_HAND, privacymode: true }
  expect(h.result.current.cfg).toEqual(want)
  expect(saves).toEqual([{ dir: '/game', cfg: want }])
  expect(answers).toHaveLength(1)
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  expect(saves.at(-1)?.cfg).toEqual({ ...want, debuglog: true })
})

test('typing during a re-read is saved on top of what the file holds, once', async () => {
  const { h, saves, land } = await reRead(BY_HAND)
  act(() => h.result.current.edit({ playername: 'Ty' }))
  act(() => h.result.current.edit({ playername: 'Typed ' }))
  await advance(750)
  land()
  await settle()
  expect(h.result.current.cfg.playername).toBe('Typed ')
  await advance(2000)
  expect(saves).toEqual([{ dir: '/game', cfg: { ...BY_HAND, playername: 'Typed' } }])
})

test('a change made during a re-read is not lost when the window closes, and not saved after an uninstall', async () => {
  const closing = await reRead(BY_HAND)
  act(() => closing.h.result.current.edit({ privacymode: true }))
  let closed = false
  closing.h.result.current.flushAll().then(() => {
    closed = true
  })
  await settle()
  expect(closed).toBe(false)
  closing.land()
  await settle()
  expect([closed, closing.saves.map((s) => s.cfg)]).toEqual([true, [{ ...BY_HAND, privacymode: true }]])
  closing.h.unmount()
  const removed = await reRead(BY_HAND)
  act(() => removed.h.result.current.edit({ privacymode: true }))
  await act(() => removed.h.result.current.cancelPending())
  removed.land()
  await settle()
  expect(removed.saves).toEqual([])
})

test('a change made during a re-read goes to its own folder when another is chosen meanwhile', async () => {
  const b = fakeBackend({ cfg: CFG })
  let old = Promise.withResolvers<PatchConfig>()
  let dir = '/a'
  let tries = 0
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  b.on('load_config', ({ dir }) => (dir === '/a' ? old.promise : { ...CFG, playername: `B${++tries}` }))
  act(() => h.result.current.lookAgain())
  await settle()
  act(() => h.result.current.edit({ privacymode: true }))
  dir = '/b'
  await h.rerender()
  await settle()
  old.resolve(BY_HAND)
  await settle()
  expect(b.saves).toEqual([{ dir: '/a', cfg: { ...BY_HAND, privacymode: true } }])
  expect([h.result.current.loaded, h.result.current.cfg.playername]).toEqual([true, 'B1'])

  b.on('load_config', () => CFG)
  dir = '/a'
  await h.rerender()
  await settle()
  old = Promise.withResolvers()
  b.on('load_config', ({ dir }) => (dir === '/a' ? old.promise : CFG))
  act(() => h.result.current.lookAgain())
  act(() => h.result.current.edit({ privacymode: true }))
  dir = '/b'
  await h.rerender()
  old.reject('ACCESS_DENIED')
  await settle()
  expect(b.saves).toHaveLength(1)
  expect(lines.map((l) => [l.topic, l.error])).toEqual([[saveTopic('/a'), 'ACCESS_DENIED']])
  expect(h.result.current.loaded).toBe(true)
})

const leftDuringReRead = async () => {
  const slow = Promise.withResolvers<void>()
  let onDisk = { ...CFG }
  const b = fakeBackend({ overrides: { load_config: () => onDisk, save_config: ({ cfg }) => ((onDisk = cfg), null) } })
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  const pick = async (folder: string) => {
    dir = folder
    await h.rerender()
    await settle()
  }
  await settle()
  b.on('load_config', () => slow.promise.then(() => onDisk))
  act(() => h.result.current.lookAgain())
  await settle()
  act(() => h.result.current.edit({ privacymode: true }))
  b.on('load_config', () => onDisk)
  await pick('/b')
  return { ...b, h, pick, land: () => slow.resolve(), file: () => onDisk }
}

test('a change made during a re-read is still there after another folder and back', async () => {
  const { h, pick, land, file } = await leftDuringReRead()
  await pick('/a')
  land()
  await settle()
  expect([h.result.current.loaded, h.result.current.cfg.privacymode, file().privacymode]).toEqual([true, true, true])
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  expect(file()).toEqual({ ...CFG, privacymode: true, debuglog: true })
})

test('a change made during a re-read is not saved after another folder, back and an uninstall', async () => {
  const { h, saves, pick, land } = await leftDuringReRead()
  await pick('/a')
  await act(() => h.result.current.cancelPending())
  land()
  await settle()
  expect(saves).toEqual([])
})

test('closing waits for a change made during a re-read two reads ago', async () => {
  const { h, saves, land } = await leftDuringReRead()
  act(() => h.result.current.lookAgain())
  await settle()
  let closed = false
  h.result.current.flushAll().then(() => {
    closed = true
  })
  await settle()
  expect(closed).toBe(false)
  land()
  await settle()
  expect([closed, saves]).toEqual([true, [{ dir: '/a', cfg: { ...CFG, privacymode: true } }]])
})

test('a change made during a second re-read of the same folder is kept through both', async () => {
  const { h, saves, answers } = await reRead()
  act(() => h.result.current.edit({ privacymode: true }))
  act(() => h.result.current.lookAgain())
  await settle()
  expect(answers).toHaveLength(2)
  answers[0]!.resolve(CFG)
  await settle()
  expect(saves).toEqual([])
  answers[1]!.resolve(BY_HAND)
  await settle()
  expect(saves).toEqual([{ dir: '/game', cfg: { ...BY_HAND, privacymode: true } }])
})

test('a re-read that never answers locks the form once a change waits for it, and saves the change if it does answer', async () => {
  const { h, saves, land } = await reRead(BY_HAND)
  await advance(SAVE_WAIT_MS)
  expect([h.result.current.loaded, h.result.current.unread]).toEqual([true, null])
  act(() => h.result.current.edit({ privacymode: true }))
  await settle()
  expect([h.result.current.loaded, h.result.current.unread?.error]).toEqual([false, 'SAVE_UNFINISHED'])
  land()
  await settle()
  expect([h.result.current.loaded, h.result.current.unread]).toEqual([true, null])
  expect(saves.map((s) => s.cfg)).toEqual([{ ...BY_HAND, privacymode: true }])
})

test('a change made while a save on its way fails keeps both', async () => {
  const first = Promise.withResolvers<null>()
  const b = fakeBackend({ cfg: CFG, overrides: { save_config: () => first.promise } })
  const h = await settings()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  act(() => h.result.current.lookAgain())
  await settle()
  act(() => h.result.current.edit({ privacymode: true }))
  b.on('save_config', () => null)
  first.reject('DISK_FULL')
  await settle()
  expect(b.saves.at(-1)?.cfg).toEqual({ ...CFG, debuglog: true, privacymode: true })
  expect([h.result.current.unsaved, b.callsOf('load_config').length]).toEqual([null, 1])
})

test('saving ahead of an install drops what waits, and the form shows how it went', async () => {
  const b = fakeBackend({ cfg: CFG, overrides: { save_config: fails('DISK_FULL') } })
  const h = await settings()
  act(() => h.result.current.edit({ playername: ' Al ' }))
  let error: unknown
  await act(() =>
    h.result.current.saveNow('/game').catch((e: unknown) => {
      error = e
    }),
  )
  expect([error, h.result.current.unsaved?.error]).toEqual(['DISK_FULL', 'DISK_FULL'])
  b.on('save_config', () => null)
  await act(() => h.result.current.saveNow('/game'))
  await advance(2000)
  expect(b.saves.map((s) => s.cfg.playername)).toEqual(['Al', 'Al'])
  expect([h.result.current.unsaved, lines, over]).toEqual([null, [], [saveTopic('/game')]])
  await act(() => h.result.current.saveNow('/other'))
  expect(b.saves).toHaveLength(2)
})

test('a switch is saved at once, with the typing still waiting, and only once', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const h = await settings()
  act(() => h.result.current.edit({ playername: 'Al' }))
  await advance(100)
  expect(saves).toEqual([])
  act(() => h.result.current.edit({ privacymode: true }))
  await settle()
  const want = [{ dir: '/game', cfg: { ...CFG, playername: 'Al', privacymode: true } }]
  expect(saves).toEqual(want)
  await advance(2000)
  expect(saves).toEqual(want)
})

test('a text edit marked now is saved at once', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const h = await settings()
  act(() => h.result.current.edit({ networkpassword: 'made' }, { now: true }))
  await settle()
  expect(saves.map((s) => s.cfg.networkpassword)).toEqual(['made'])
})

test('saves go out one at a time, in order, and flushAll waits for the one on its way', async () => {
  const finish: (() => void)[] = []
  const { saves } = fakeBackend({
    overrides: {
      save_config: () =>
        new Promise((r) => {
          finish.push(() => r(null))
        }),
    },
  })
  const h = await settings()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  act(() => h.result.current.edit({ debuglog: false }))
  await settle()
  expect(saves.map((s) => s.cfg.debuglog)).toEqual([true])
  let flushed = false
  h.result.current.flushAll().then(() => {
    flushed = true
  })
  finish[0]!()
  await settle()
  expect(saves.map((s) => s.cfg.debuglog)).toEqual([true, false])
  expect(flushed).toBe(false)
  finish[1]!()
  await settle()
  expect(flushed).toBe(true)
})

const oneFile = (first: PatchConfig) => {
  let onDisk = { ...first }
  return {
    load_config: () => ({ ...onDisk }),
    save: (cfg: PatchConfig) => {
      onDisk = { ...cfg }
    },
  }
}

test('the same folder picked under another spelling waits for the save on its way', async () => {
  const file = oneFile(CFG)
  let finish = () => {}
  fakeBackend({
    overrides: {
      load_config: file.load_config,
      save_config: ({ cfg }) =>
        new Promise((r) => {
          finish = () => {
            file.save(cfg)
            r(null)
          }
        }),
    },
  })
  let dir = 'C:\\Games\\BO3'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: !CFG.debuglog }))
  await settle()
  dir = 'c:\\games\\bo3'
  await h.rerender()
  await settle()
  expect(h.result.current.loaded).toBe(false)
  finish()
  await settle()
  expect(h.result.current.loaded).toBe(true)
  expect(h.result.current.cfg.debuglog).toBe(!CFG.debuglog)
})

test('the same folder picked under another spelling has the typing that was still waiting', async () => {
  const file = oneFile(CFG)
  const { saves } = fakeBackend({
    overrides: {
      load_config: file.load_config,
      save_config: ({ cfg }) => {
        file.save(cfg)
        return null
      },
    },
  })
  let dir = 'C:\\Games\\BO3'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'Typed' }))
  await advance(100)
  dir = 'c:\\games\\bo3'
  await h.rerender()
  await settle()
  expect(h.result.current.cfg.playername).toBe('Typed')
  await advance(2000)
  expect(saves).toHaveLength(1)
})

test('a save that never ends shows the next folder as unread, not loading for ever, and it loads once the save lands', async () => {
  const finish = Promise.withResolvers<null>()
  const { callsOf } = fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: () => finish.promise,
    },
  })
  let dir = '/net'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  dir = '/local'
  await h.rerender()
  await settle()
  await advance(SAVE_WAIT_MS - 1)
  expect([h.result.current.loaded, h.result.current.unread?.error]).toEqual([false, undefined])
  await advance(1)
  expect([h.result.current.loaded, h.result.current.unread?.error]).toEqual([false, 'SAVE_UNFINISHED'])
  act(() => h.result.current.reload())
  await advance(SAVE_WAIT_MS)
  expect(callsOf('load_config')).toEqual([{ dir: '/net' }])
  finish.resolve(null)
  await settle()
  expect([h.result.current.loaded, h.result.current.unread?.error]).toEqual([true, undefined])
  expect(callsOf('load_config')).toEqual([{ dir: '/net' }, { dir: '/local' }])
  await advance(SAVE_WAIT_MS * 2)
})

test('a folder left while its load waited for a save says nothing later', async () => {
  fakeBackend({ cfg: CFG, overrides: { save_config: () => new Promise(() => {}) } })
  let dir = '/net'
  const h = renderHook(() => useSettings({ dir, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  dir = '/local'
  await h.rerender()
  await settle()
  dir = '/net'
  await h.rerender()
  await advance(SAVE_WAIT_MS * 2)
  expect([h.result.current.loaded, h.result.current.unread?.error]).toEqual([true, undefined])
})
