// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import { useConfigState } from '../lib/configState'
import { trimPatch, trimmedForSave } from '../lib/trim'
import { DEFAULT_CONFIG } from '../domain/confDefaults'
import { msg } from '../i18n'
import type { Notify } from './useNotices'

type Config = ipc.PatchConfig
type Options = {
  dir: string | null
  reloadKey?: unknown
  locked?: boolean
  notify: Notify
  settled: (topic: string) => void
  onSaved: (folder: string) => unknown
  defaultPlayername?: string | undefined
}
export type EditOptions = { now?: boolean }
export type WriteConf = (folder: string, work: () => Promise<unknown>) => Promise<unknown>
type Failed = { folder: string; error: unknown }
type Read = { folder: string; held: Partial<Config> | null; values: Config | null; overdue: boolean; after: Read | null; done: Promise<void> }

export const SAVE_WAIT_MS = 5000
export const saveTopic = (folder: string) => `settings.save:${folder}`

const hasSwitch = (patch: Partial<Config>) => Object.values(patch).some((v) => typeof v === 'boolean')

const sameConfig = (a: Config, b: Config) => (Object.keys({ ...a, ...b }) as (keyof Config)[]).every((k) => a[k] === b[k])

const dropHeld = (newest: Read | null, folder: string | null) => {
  for (let read = newest; read; read = read.after) if (read.folder === folder) read.held = null
}

const ended = (p: Promise<unknown>) =>
  p.then(
    () => {},
    () => {},
  )

export function useSettings({ dir, reloadKey, locked = false, notify, settled, onSaved, defaultPlayername }: Options) {
  const [cfg, setCfg, mergeCfg] = useConfigState(DEFAULT_CONFIG as Config)
  const pending = useRef(new Map<string, { timer: ReturnType<typeof setTimeout>; values: Config }>())
  const cfgLoaded = useRef(false)
  const unsavedIn = useRef<string | null>(null)
  const [unsaved, showUnsaved] = useState<Failed | null>(null)
  const setUnsaved = (failure: Failed | null) => {
    unsavedIn.current = failure && failure.folder
    showUnsaved(failure)
  }
  const shownDir = useRef<string | null>(null)
  useEffect(() => {
    shownDir.current = dir
    setUnsaved(null)
  }, [dir, reloadKey])
  const loadedFor = useRef<string | null>(null)
  const [shownFor, setShownFor] = useState<string | null>(null)
  const holds = (folder: string | null) => {
    loadedFor.current = folder
    setShownFor(folder)
  }
  const reading = useRef<Read | null>(null)
  const [unread, setUnread] = useState<Failed | null>(null)
  const [retries, setRetries] = useState(0)
  const noGame = useRef(false)

  const lastWrite = useRef<Promise<void> | null>(null)
  const inOrder = <T>(work: () => Promise<T>) => {
    const write = (lastWrite.current ?? Promise.resolve()).then(work)
    const done = ended(write).then(() => {
      if (lastWrite.current === done) lastWrite.current = null
    })
    lastWrite.current = done
    return write
  }
  const notSaved = (folder: string, error: unknown) => notify('error', msg('config.saveFailed', { folder }), { topic: saveTopic(folder), error })
  const write = (folder: string, values: Config) =>
    inOrder(() => ipc.saveConfig(folder, trimmedForSave(values))).then(
      () => {
        settled(saveTopic(folder))
        setUnsaved(null)
      },
      (error: unknown) => {
        if (folder === shownDir.current) setUnsaved({ folder, error })
        throw error
      },
    )
  const save = (folder: string, values: Config) =>
    write(folder, values).then(
      async () => {
        await onSaved(folder)
      },
      (error: unknown) => {
        if (folder !== shownDir.current) notSaved(folder, error)
      },
    )

  useEffect(
    () => () => {
      for (const waiting of pending.current.values()) clearTimeout(waiting.timer)
      pending.current.clear()
      if (reading.current) reading.current.held = null
    },
    [],
  )

  const drop = (folder: string) => {
    const waiting = pending.current.get(folder)
    if (!waiting) return null
    clearTimeout(waiting.timer)
    pending.current.delete(folder)
    return waiting
  }

  const flush = (folder: string) => {
    const waiting = drop(folder)
    if (waiting) save(folder, waiting.values)
  }

  const flushWaiting = async () => {
    for (const folder of [...pending.current.keys()]) flush(folder)
    await lastWrite.current
  }

  const flushAll = async () => {
    await reading.current?.done
    await flushWaiting()
  }

  const show = useEffectEvent(setCfg)
  const saveHeld = useEffectEvent((folder: string, held: Partial<Config>) => save(folder, mergeCfg(held)))

  /** Locks the form: what was changed in it is not saved yet. */
  const giveUp = (folder: string) => {
    holds(null)
    setUnread({ folder, error: 'SAVE_UNFINISHED' })
  }

  useEffect(() => {
    noGame.current = false
    if (!dir) return
    let stale = false
    let flushed = false
    const before = reading.current
    const read: Read = { folder: dir, held: null, values: null, overdue: false, after: before?.after ?? null, done: Promise.resolve() }
    if (before?.folder === dir) {
      Object.assign(read, { held: before.held, values: before.values })
      before.held = null
    } else if (before?.held) read.after = before
    reading.current = read
    const again = loadedFor.current === dir

    const landed = (fromFile: Config) => {
      const { held } = read
      if (stale) {
        if (held) save(dir, { ...fromFile, ...held })
        return
      }
      show((shown) => (again && sameConfig(fromFile, trimmedForSave(shown)) ? shown : fromFile))
      setUnsaved(null)
      cfgLoaded.current = true
      holds(dir)
      setUnread(null)
      if (held) saveHeld(dir, held)
    }
    const failed = (error: unknown) => {
      if (stale) {
        if (read.held) notSaved(dir, error)
        return
      }
      holds(null)
      setUnread({ folder: dir, error })
      noGame.current = ipc.isSentinel(error, ipc.NOT_A_GAME_DIR)
    }
    const run = async () => {
      const overdue = setTimeout(() => {
        read.overdue = true
        if (!stale && (read.held || (!flushed && loadedFor.current !== dir))) giveUp(dir)
      }, SAVE_WAIT_MS)
      await read.after?.done
      await flushWaiting()
      flushed = true
      if (again && unsavedIn.current === dir) {
        if (!stale) {
          holds(dir)
          setUnread(null)
        }
        if (read.held && read.values) save(dir, read.values)
      } else if (!stale || read.held) await ipc.loadConfig(dir).then(landed, failed)
      clearTimeout(overdue)
      if (reading.current === read) reading.current = null
    }
    read.done = run()
    return () => {
      stale = true
    }
  }, [dir, reloadKey, retries])

  useEffect(() => {
    if (!defaultPlayername || cfgLoaded.current) return
    show((c) => (c.playername === '' ? { ...c, playername: defaultPlayername } : c))
  }, [defaultPlayername])

  const retrySave = () => {
    if (dir && loadedFor.current === dir && unsavedIn.current === dir) save(dir, cfg)
  }
  const retryFailedSave = useEffectEvent(retrySave)
  useEffect(() => {
    if (locked) return
    retryFailedSave()
    if (noGame.current) setRetries((n) => n + 1)
  }, [locked])

  const edit = (patch: Partial<Config>, options?: EditOptions) => {
    if (dir && loadedFor.current !== dir) return
    const values = mergeCfg(patch)
    if (!dir || locked) return
    const folder = dir
    const read = reading.current
    if (read?.folder === folder) {
      read.held = { ...read.held, ...patch }
      read.values = values
      if (read.overdue) giveUp(folder)
      return
    }
    drop(folder)
    if (options?.now || hasSwitch(patch)) {
      save(folder, values)
      return
    }
    const timer = setTimeout(() => {
      pending.current.delete(folder)
      save(folder, values)
    }, 750)
    pending.current.set(folder, { timer, values })
  }

  const trimField = (key: keyof Config) => {
    const patch = trimPatch(cfg, key)
    if (patch) edit(patch)
  }

  /** Runs `work`, a write of the same file, after any earlier write and before an uninstall or a close. */
  const writeAlso: WriteConf = (folder, work) => {
    flush(folder)
    return inOrder(work)
  }

  /** Before an install. Rejects when the save fails, which the form then shows too. */
  const saveNow = async (folder: string) => {
    if (loadedFor.current !== folder) return
    await reading.current?.done
    if (loadedFor.current !== folder) return
    drop(folder)
    await write(
      folder,
      setCfg((c) => c),
    )
  }

  /** Before the window goes: saves what waits, and says whether the form still holds values the file does not. */
  const leavesUnsaved = async (folder: string) => {
    await flushAll()
    return unsavedIn.current === folder
  }

  // Drops a waiting edit and waits for the last save.
  const cancelPending = async () => {
    if (dir) drop(dir)
    dropHeld(reading.current, dir)
    await lastWrite.current
    setUnsaved(null)
  }

  /** Reads the file whatever the form holds, and locks the form until it has. */
  const reload = () => {
    holds(null)
    setRetries((n) => n + 1)
  }

  /** Picks up an edit made in the file. Values not saved yet stay. */
  const lookAgain = () => {
    if (dir && unsavedIn.current !== dir && !pending.current.has(dir)) setRetries((n) => n + 1)
  }

  return {
    cfg,
    edit,
    trimField,
    writeAlso,
    flushAll,
    saveNow,
    leavesUnsaved,
    cancelPending,
    reload,
    lookAgain,
    retrySave,
    unsaved: unsaved?.folder === dir ? unsaved : null,
    loaded: dir !== null && shownFor === dir,
    unread: unread?.folder === dir ? unread : null,
  }
}
