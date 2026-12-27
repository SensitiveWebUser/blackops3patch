// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState, type RefObject } from 'react'
import * as ipc from '../lib/ipc'
import { useConfigState } from '../lib/configState'
import { trimPatch, trimmedForSave } from '../lib/trim'
import { DEFAULT_CONFIG } from '../domain/confDefaults'
import { msg } from '../i18n'
import { logOncePerFailure } from './logOnce'
import type { Log } from './useActivityLog'

export type Config = ipc.PatchConfig
type Handlers = { log: Log; onSaved: (folder: string) => unknown }
type Options = Handlers & { dir: string | null; reloadKey?: unknown; locked?: boolean; defaultPlayername?: string | undefined }
export type EditOptions = { now?: boolean }
type SaveArgs = Pick<Handlers, 'log' | 'onSaved'> & { folder: string; write: Promise<unknown>; lastFailed: RefObject<string | null> }

export const SAVE_WAIT_MS = 5000

// Module-level: React Compiler 1.0 cannot compile a catch whose error a closure captures.
async function saveNow({ folder, write, lastFailed, log, onSaved }: SaveArgs) {
  try {
    await write
    lastFailed.current = null
    await onSaved(folder)
  } catch (e) {
    logOncePerFailure(lastFailed, e, () => log(msg('config.saveFailed'), { tone: 'error', error: e }))
  }
}

const hasSwitch = (patch: Partial<Config>) => Object.values(patch).some((v) => typeof v === 'boolean')

const settled = (p: Promise<unknown>) =>
  p.then(
    () => {},
    () => {},
  )

export function useSettings({ dir, reloadKey, locked = false, log, onSaved, defaultPlayername }: Options) {
  const [cfg, setCfg, mergeCfg] = useConfigState(DEFAULT_CONFIG as Config)
  const pending = useRef(new Map<string, { timer: ReturnType<typeof setTimeout>; values: Config }>())
  const cfgLoaded = useRef(false)
  const lastFailed = useRef<string | null>(null)
  useEffect(() => {
    lastFailed.current = null
  }, [dir, reloadKey])
  const loadedFor = useRef<string | null>(null)
  const [shownFor, setShownFor] = useState<string | null>(null)
  const holds = (folder: string | null) => {
    loadedFor.current = folder
    setShownFor(folder)
  }
  const edits = useRef(0)
  const [failedFor, setFailedFor] = useState<string | null>(null)
  const [retries, setRetries] = useState(0)

  const lastWrite = useRef<Promise<void> | null>(null)
  const save = (folder: string, values: Config) => {
    const write = (lastWrite.current ?? Promise.resolve()).then(() => ipc.saveConfig(folder, trimmedForSave(values)))
    const done = settled(write).then(() => {
      if (lastWrite.current === done) lastWrite.current = null
    })
    lastWrite.current = done
    return saveNow({ folder, write, lastFailed, log, onSaved })
  }

  useEffect(
    () => () => {
      for (const waiting of pending.current.values()) clearTimeout(waiting.timer)
      pending.current.clear()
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
    return waiting ? save(folder, waiting.values) : lastWrite.current
  }

  const flushAll = async () => {
    for (const folder of [...pending.current.keys()]) flush(folder)
    await lastWrite.current
  }

  const failed = useEffectEvent((e: unknown) => log(msg('config.loadFailed'), { tone: 'error', error: e }))

  useEffect(() => {
    if (!dir) return
    let stale = false
    const load = (asOf: number): Promise<void> =>
      ipc.loadConfig(dir).then(
        (fromFile) => {
          if (stale) return
          if (edits.current !== asOf) return reread()
          setCfg(fromFile)
          cfgLoaded.current = true
          holds(dir)
          setFailedFor(null)
        },
        (e) => {
          if (stale) return
          holds(null)
          drop(dir)
          setFailedFor(dir)
          failed(e)
        },
      )
    const reread = async () => {
      const asOf = edits.current
      const overdue = setTimeout(() => {
        if (stale || loadedFor.current === dir) return
        setFailedFor(dir)
        failed('SAVE_UNFINISHED')
      }, SAVE_WAIT_MS)
      await flushAll()
      clearTimeout(overdue)
      if (!stale) await load(asOf)
    }
    reread()
    return () => {
      stale = true
    }
  }, [dir, reloadKey, retries, setCfg])

  useEffect(() => {
    if (!defaultPlayername || cfgLoaded.current) return
    setCfg((c) => (c.playername === '' ? { ...c, playername: defaultPlayername } : c))
  }, [defaultPlayername, setCfg])

  const retryFailedSave = useEffectEvent(() => {
    if (dir && loadedFor.current === dir && lastFailed.current !== null) save(dir, cfg)
  })
  useEffect(() => {
    if (!locked) retryFailedSave()
  }, [locked])

  const edit = (patch: Partial<Config>, options?: EditOptions) => {
    if (dir && loadedFor.current !== dir) return
    const values = mergeCfg(patch)
    if (!dir || locked) return
    const folder = dir
    edits.current += 1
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

  // For a writer about to rewrite the same file (Labs): the edit must land first.
  const flushPending = async () => {
    if (dir) await flush(dir)
  }

  // For an uninstall: saved after it, the edit would write the conf back.
  const cancelPending = async () => {
    if (dir) drop(dir)
    await lastWrite.current
    lastFailed.current = null
  }

  const retryLoad = () => setRetries((n) => n + 1)

  return {
    cfg,
    edit,
    trimField,
    flush: flushPending,
    flushAll,
    cancelPending,
    retryLoad,
    loaded: dir !== null && shownFor === dir,
    loadFailed: dir !== null && failedFor === dir,
  }
}
