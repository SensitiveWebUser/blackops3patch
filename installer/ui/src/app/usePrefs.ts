// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import { msg, setLocale } from '../i18n'
import { logOncePerFailure } from './logOnce'
import type { Log } from './useActivityLog'

export type LoadedPrefs = Required<ipc.Prefs>
export type SetPref = <K extends keyof LoadedPrefs>(key: K, value: LoadedPrefs[K]) => void

const KEYS = ['locale', 'theme', 'checkupdatesonlaunch', 'autolaunchgame', 'lastseentag'] as const satisfies readonly (keyof ipc.Prefs)[]

const UNSET: LoadedPrefs = Object.freeze({ locale: null, theme: null, checkupdatesonlaunch: null, autolaunchgame: null, lastseentag: null })

const normalize = (p: ipc.Prefs | null | undefined) => Object.fromEntries(KEYS.map((k) => [k, p?.[k] ?? null])) as LoadedPrefs

/** Changes before load settles are queued and applied on top of the file, not saved over it. */
export function usePrefs({ log }: { log: Log }) {
  const [prefs, setPrefs] = useState<LoadedPrefs>(UNSET)
  const [ready, setReady] = useState(false)
  const current = useRef(UNSET)
  const loaded = useRef(false)
  const early = useRef<Partial<LoadedPrefs>>({})
  const lastFailed = useRef<string | null>(null)

  const lastWrite = useRef(Promise.resolve())
  const persist = (next: LoadedPrefs) => {
    current.current = next
    setPrefs(next)
    lastWrite.current = lastWrite.current
      .then(() => ipc.savePrefs(next))
      .then(
        () => {
          lastFailed.current = null
        },
        (e) => logOncePerFailure(lastFailed, e, () => log(msg('prefs.saveFailed'), { tone: 'error', error: e })),
      )
  }

  const loadFailed = useEffectEvent((e: unknown) => log(msg('prefs.loadFailed'), { tone: 'error', error: e }))
  const loadedFrom = useEffectEvent((fromFile: LoadedPrefs) => {
    const changes = early.current
    early.current = {}
    const next = { ...fromFile, ...changes }
    loaded.current = true
    setLocale(next.locale ?? null)
    if (Object.keys(changes).length > 0) persist(next)
    else {
      current.current = next
      setPrefs(next)
    }
    setReady(true)
  })

  useEffect(() => {
    let gone = false
    ipc
      .loadPrefs()
      .then(normalize, (e) => {
        if (!gone) loadFailed(e)
        return UNSET
      })
      .then((fromFile) => {
        if (!gone) loadedFrom(fromFile)
      })
    return () => {
      gone = true
    }
  }, [])

  const setPref: SetPref = (key, value) => {
    if (!loaded.current) {
      early.current[key] = value
      current.current = { ...current.current, [key]: value }
      setPrefs(current.current)
      return
    }
    persist({ ...current.current, [key]: value })
  }

  return { prefs, ready, setPref }
}
