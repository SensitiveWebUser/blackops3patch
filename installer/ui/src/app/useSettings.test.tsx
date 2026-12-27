// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, beforeEach, jest } from 'bun:test'
import { act } from 'react'
import { SAVE_WAIT_MS, useSettings } from './useSettings'
import { t } from '../i18n'
import { useDom, logRecorder } from '../testing/dom'
import { fakeBackend } from '../testing/fakeBackend'
import { CFG } from '../testing/fixtures'
import type { PatchConfig } from '../lib/ipc'

const { renderHook, settle, advance } = useDom({ fakeTimers: true })

const { lines, log } = logRecorder()
beforeEach(() => {
  lines.length = 0
})

test("loaded says when the form holds the folder's conf, and stays false when the load fails", async () => {
  const b = fakeBackend({ cfg: { ...CFG, playername: 'Zed' } })
  let dir = '/game'
  const h = renderHook(() => useSettings({ dir, log: () => {}, onSaved: () => {} }))
  expect(h.result.current.loaded).toBe(false)
  await settle()
  expect(h.result.current.loaded).toBe(true)
  expect(h.result.current.cfg).toEqual({ ...CFG, playername: 'Zed' })
  b.on('load_config', () => {
    throw 'unreadable'
  })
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
  const h = renderHook(() => useSettings({ dir: '/game', log: () => {}, onSaved }))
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
  const h = renderHook(() => useSettings({ dir: null, log: () => {}, onSaved: () => {} }))
  act(() => h.result.current.edit({ playername: 'x' }))
  await advance(750)
  expect(saves).toEqual([])
  expect(h.result.current.cfg.playername).toBe('x')
})

test("a failed save logs config.saveFailed as an error, with the code's sentence and the error attached", async () => {
  fakeBackend({
    overrides: {
      save_config: () => {
        throw 'DISK_FULL'
      },
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved: () => {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  expect(lines).toContainEqual({ text: t('config.saveFailed', { reason: t('error.DISK_FULL') }), tone: 'error', error: 'DISK_FULL' })
})

const failures = (code: string) => lines.filter((l) => l.error === code).length

test('a failing save is logged once, not once per debounce', async () => {
  const { on } = fakeBackend()
  on('save_config', () => {
    throw 'ACCESS_DENIED'
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
  for (const name of ['a', 'ab', 'abc']) {
    act(() => h.result.current.edit({ playername: name }))
    await advance(750)
  }
  expect(failures('ACCESS_DENIED')).toBe(1)
  on('save_config', () => null)
  act(() => h.result.current.edit({ playername: 'ok' }))
  await advance(750)
  on('save_config', () => {
    throw 'ACCESS_DENIED'
  })
  act(() => h.result.current.edit({ playername: 'x' }))
  await advance(750)
  expect(failures('ACCESS_DENIED')).toBe(2)
  on('save_config', () => {
    throw 'DISK_FULL'
  })
  act(() => h.result.current.edit({ playername: 'y' }))
  await advance(750)
  expect(failures('DISK_FULL')).toBe(1)
})

test('a failed save is not retried after an uninstall', async () => {
  const { on, saves } = fakeBackend({ cfg: CFG })
  on('save_config', () => {
    throw 'ACCESS_DENIED'
  })
  let locked = false
  const h = renderHook(() => useSettings({ dir: '/game', locked, log, onSaved() {} }))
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

test('a new folder re-arms the failure line', async () => {
  const { on } = fakeBackend()
  on('save_config', () => {
    throw 'ACCESS_DENIED'
  })
  let dir = '/game'
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'a' }))
  await advance(750)
  dir = '/other'
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'b' }))
  await advance(750)
  expect(failures('ACCESS_DENIED')).toBe(2)
})

test('a settings save that is denied never offers elevation', async () => {
  const { on, callsOf } = fakeBackend()
  on('save_config', () => {
    throw 'ACCESS_DENIED'
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'b' }))
  await advance(750)
  expect(callsOf('elevate')).toEqual([])
  expect(lines.at(-1)?.text).toBe(t('config.saveFailed', { reason: t('error.ACCESS_DENIED') }))
})

test('a failed load is logged as an error, with the code sentence and the error attached', async () => {
  fakeBackend({
    overrides: {
      load_config: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
  expect(lines).toEqual([{ text: t('config.loadFailed', { reason: t('error.ACCESS_DENIED') }), tone: 'error', error: 'ACCESS_DENIED' }])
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
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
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
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, log, onSaved() {} }))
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
  let release = () => {}
  fakeBackend({
    overrides: {
      load_config: () =>
        new Promise((r) => {
          release = () => r({ ...CFG, playername: 'Bob' })
        }),
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {}, defaultPlayername: 'Unknown Soldier' }))
  await settle()
  expect(h.result.current.cfg.playername).toBe('Unknown Soldier')
  release()
  await settle()
  expect(h.result.current.cfg.playername).toBe('Bob')
})

test('a default player name that arrives after the conf changes nothing, even an empty name', async () => {
  fakeBackend({ cfg: { ...CFG, playername: '' } })
  let defaultPlayername: string | undefined
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {}, defaultPlayername }))
  await settle()
  defaultPlayername = 'Unknown Soldier'
  await h.rerender()
  await settle()
  expect(h.result.current.cfg.playername).toBe('')
})

test('a locked form keeps edits on screen but schedules no save', async () => {
  const { saves } = fakeBackend()
  const h = renderHook(() => useSettings({ dir: '/x', locked: true, log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'x' }))
  await advance(2000)
  expect(saves).toEqual([])
  expect(lines).toEqual([])
  expect(h.result.current.cfg.playername).toBe('x')
})

test('a new reload key re-arms the failure line, like a new folder', async () => {
  const { on } = fakeBackend()
  on('save_config', () => {
    throw 'ACCESS_DENIED'
  })
  let reloadKey = 1
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'a' }))
  await advance(750)
  reloadKey = 2
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'b' }))
  await advance(750)
  expect(failures('ACCESS_DENIED')).toBe(2)
})

test("an edit in a new folder inside the debounce does not cancel the old folder's save", async () => {
  const { saves } = fakeBackend()
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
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
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, log, onSaved() {} }))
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

test('flush saves the waiting edit now, once, and the debounce does not save it again', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const onSaved = jest.fn()
  const h = renderHook(() => useSettings({ dir: '/game', log: () => {}, onSaved }))
  await settle()
  act(() => h.result.current.edit({ playername: ' Al ' }))
  await act(() => h.result.current.flush())
  expect(saves).toEqual([{ dir: '/game', cfg: { ...CFG, playername: 'Al' } }])
  expect(onSaved).toHaveBeenCalledWith('/game')
  await advance(2000)
  expect(saves).toHaveLength(1)
})

test('flush with nothing waiting saves nothing', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const h = renderHook(() => useSettings({ dir: '/game', log: () => {}, onSaved: () => {} }))
  await settle()
  await act(() => h.result.current.flush())
  await advance(2000)
  expect(saves).toEqual([])
})

test('flushAll saves what waits in every folder and ends once the writes have, without the reprobe', async () => {
  let finish = () => {}
  const { saves } = fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: ({ dir }) =>
        dir === '/b'
          ? new Promise<null>((r) => {
              finish = () => r(null)
            })
          : null,
    },
  })
  let dir = '/a'
  const h = renderHook(() => useSettings({ dir, log, onSaved: () => new Promise(() => {}) }))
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
  finish()
  await settle()
  expect(ended).toBe(true)
})

test('flushAll ends when a save fails', async () => {
  fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: () => {
        throw 'GAME_IS_RUNNING'
      },
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved: () => {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'x' }))
  await act(() => h.result.current.flushAll())
})

test('unmounting drops a waiting edit: no save and no log line after the hook is gone', async () => {
  const { saves } = fakeBackend({
    overrides: {
      save_config: () => {
        throw 'DISK_FULL'
      },
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved: () => {} }))
  await settle()
  act(() => h.result.current.edit({ playername: 'x' }))
  h.unmount()
  await advance(750)
  expect(saves).toEqual([])
  expect(lines).toEqual([])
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
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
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
      load_config: () => {
        throw 'GAME_IS_RUNNING'
      },
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
  expect(h.result.current.loadFailed).toBe(true)
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  await act(() => h.result.current.flush())
  expect(b.saves).toEqual([])
  b.on('load_config', () => ({ ...CFG, playername: 'Mine', networkpassword: 'pw' }))
  act(() => h.result.current.retryLoad())
  await settle()
  expect(h.result.current.loadFailed).toBe(false)
  act(() => h.result.current.edit({ debuglog: true }))
  await advance(750)
  expect(b.saves).toEqual([{ dir: '/game', cfg: { ...CFG, playername: 'Mine', networkpassword: 'pw', debuglog: true } }])
})

test('a re-read that fails stops saving the values read before, a waiting edit included', async () => {
  const b = fakeBackend()
  let reloadKey = 1
  let fail = (_: unknown) => {}
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, log, onSaved() {} }))
  await settle()
  b.on(
    'load_config',
    () =>
      new Promise((_, reject) => {
        fail = reject
      }),
  )
  reloadKey = 2
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'during' }))
  fail('ACCESS_DENIED')
  await settle()
  act(() => h.result.current.edit({ playername: 'after' }))
  await advance(2000)
  expect(b.saves).toEqual([])
  expect(h.result.current.loadFailed).toBe(true)
})

test('a switch flipped while the conf is re-read is kept, and read back from what was saved', async () => {
  const b = fakeBackend({ cfg: CFG })
  let reloadKey = 1
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, log, onSaved() {} }))
  await settle()
  const answers: Array<(c: PatchConfig) => void> = []
  b.on(
    'load_config',
    () =>
      new Promise<PatchConfig>((resolve) => {
        answers.push(resolve)
      }),
  )
  reloadKey = 2
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ privacymode: true }))
  await settle()
  answers[0]?.(CFG)
  await settle()
  expect(h.result.current.cfg.privacymode).toBe(true)
  expect(answers).toHaveLength(2)
  answers[1]?.({ ...CFG, privacymode: true })
  await settle()
  act(() => h.result.current.edit({ playername: 'Al' }))
  await advance(750)
  expect(b.saves.map((s) => s.cfg.privacymode)).toEqual([true, true])
})

test('typing during a re-read is saved before the conf is read again', async () => {
  const b = fakeBackend({ cfg: CFG })
  let reloadKey = 1
  const h = renderHook(() => useSettings({ dir: '/game', reloadKey, log, onSaved() {} }))
  await settle()
  const answers: Array<(c: PatchConfig) => void> = []
  b.on(
    'load_config',
    () =>
      new Promise<PatchConfig>((resolve) => {
        answers.push(resolve)
      }),
  )
  reloadKey = 2
  await h.rerender()
  await settle()
  act(() => h.result.current.edit({ playername: 'Typed' }))
  answers[0]?.(CFG)
  await settle()
  expect(h.result.current.cfg.playername).toBe('Typed')
  expect(b.saves.map((s) => s.cfg.playername)).toEqual(['Typed'])
  expect(answers).toHaveLength(2)
})

test('a switch is saved at once, with the typing still waiting, and only once', async () => {
  const { saves } = fakeBackend({ cfg: CFG })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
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
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ networkpassword: 'made' }, { now: true }))
  await settle()
  expect(saves.map((s) => s.cfg.networkpassword)).toEqual(['made'])
})

test('saves go out one at a time, in order, and a flush waits for the one on its way', async () => {
  const finish: (() => void)[] = []
  const { saves } = fakeBackend({
    overrides: {
      save_config: () =>
        new Promise((r) => {
          finish.push(() => r(null))
        }),
    },
  })
  const h = renderHook(() => useSettings({ dir: '/game', log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  act(() => h.result.current.edit({ debuglog: false }))
  await settle()
  expect(saves.map((s) => s.cfg.debuglog)).toEqual([true])
  let flushed = false
  h.result.current.flush().then(() => {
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
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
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
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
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
  let finish = () => {}
  const { callsOf } = fakeBackend({
    cfg: CFG,
    overrides: {
      save_config: () =>
        new Promise((r) => {
          finish = () => r(null)
        }),
    },
  })
  let dir = '/net'
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  dir = '/local'
  await h.rerender()
  await settle()
  await advance(SAVE_WAIT_MS - 1)
  expect([h.result.current.loaded, h.result.current.loadFailed]).toEqual([false, false])
  await advance(1)
  expect([h.result.current.loaded, h.result.current.loadFailed]).toEqual([false, true])
  expect(failures('SAVE_UNFINISHED')).toBe(1)
  act(() => h.result.current.retryLoad())
  await advance(SAVE_WAIT_MS)
  expect(failures('SAVE_UNFINISHED')).toBe(2)
  expect(callsOf('load_config')).toEqual([{ dir: '/net' }])
  finish()
  await settle()
  expect([h.result.current.loaded, h.result.current.loadFailed]).toEqual([true, false])
  expect(callsOf('load_config')).toEqual([{ dir: '/net' }, { dir: '/local' }])
  await advance(SAVE_WAIT_MS * 2)
  expect(failures('SAVE_UNFINISHED')).toBe(2)
})

test('a folder left while its load waited for a save says nothing later', async () => {
  fakeBackend({ cfg: CFG, overrides: { save_config: () => new Promise(() => {}) } })
  let dir = '/net'
  const h = renderHook(() => useSettings({ dir, log, onSaved() {} }))
  await settle()
  act(() => h.result.current.edit({ debuglog: true }))
  await settle()
  dir = '/local'
  await h.rerender()
  await settle()
  dir = '/net'
  await h.rerender()
  await advance(SAVE_WAIT_MS * 2)
  expect(lines).toEqual([])
  expect([h.result.current.loaded, h.result.current.loadFailed]).toEqual([true, false])
})
