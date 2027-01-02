// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import { msg, setLocale } from '../i18n'
import type { Notify } from './useNotices'

export type LoadedPrefs = Required<ipc.Prefs>
export type SetPref = <K extends keyof LoadedPrefs>(key: K, value: LoadedPrefs[K]) => void

const UNSET: LoadedPrefs = Object.freeze({ locale: null, theme: null, checkupdatesonlaunch: null, autolaunchgame: null })
const KEYS = Object.keys(UNSET) as (keyof LoadedPrefs)[]

const normalize = (p: ipc.Prefs | null | undefined) => Object.fromEntries(KEYS.map((k) => [k, p?.[k] ?? null])) as LoadedPrefs

/**
 * Nothing may be set before `ready`. After a failed read, the first save reads the file again and puts
 * only what was changed here on top of it.
 */
export function usePrefs({ notify, settled }: { notify: Notify; settled: (topic: string) => void }) {
  const [prefs, setPrefs] = useState<LoadedPrefs>(UNSET)
  const [ready, setReady] = useState(false)
  const current = useRef(UNSET)
  const [unread, setUnread] = useState(false)
  const unreadChanges = useRef<Partial<LoadedPrefs> | null>(null)
  const lastWrite = useRef(Promise.resolve())

  const apply = (next: LoadedPrefs) => {
    current.current = next
    setLocale(next.locale)
    setPrefs(next)
  }

  const loadFailed = useEffectEvent((e: unknown) => {
    unreadChanges.current = {}
    setUnread(true)
    notify('error', msg('prefs.loadFailed'), { topic: 'prefs.load', error: e })
  })
  const loadedFrom = useEffectEvent((fromFile: LoadedPrefs) => {
    apply(fromFile)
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

  const save = async () => {
    if (unreadChanges.current) {
      const fromFile = normalize(await ipc.loadPrefs())
      apply({ ...fromFile, ...unreadChanges.current })
      unreadChanges.current = null
      settled('prefs.load')
    }
    await ipc.savePrefs(current.current)
  }

  const setPref: SetPref = (key, value) => {
    apply({ ...current.current, [key]: value })
    if (unreadChanges.current) unreadChanges.current = { ...unreadChanges.current, [key]: value }
    lastWrite.current = lastWrite.current.then(save).then(
      () => settled('prefs.save'),
      (e) => notify('error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: e }),
    )
  }

  const flushPrefs = () => lastWrite.current

  return { prefs, ready, unread, setPref, flushPrefs }
}
