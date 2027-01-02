// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import { checkForUpdate } from '../lib/updates'
import type { LoadedPrefs } from './usePrefs'

type UpdateStatus = 'idle' | 'checking' | 'current' | 'available' | 'error'
export type UpdateResult = { status: UpdateStatus; tag?: string | null; error?: unknown }
type Options = { info: ipc.AppInfo | null; prefs?: LoadedPrefs | null; paused?: boolean; fetchImpl?: typeof fetch | undefined }

export function useUpdateCheck({ info, prefs, fetchImpl, paused = false }: Options) {
  const [result, setResult] = useState<UpdateResult>({ status: 'idle' })
  const launched = useRef(false)

  const check = async () => {
    setResult({ status: 'checking' })
    await checkForUpdate({ currentVersion: info?.version ?? '', repo: info?.update_repo ?? '', fetchImpl }).then(
      (r) => setResult(r ? { status: 'available', tag: r.tag } : { status: 'current' }),
      (error: unknown) => setResult({ status: 'error', error }),
    )
  }
  const checkAtStart = useEffectEvent(check)

  const wanted = !paused && prefs?.checkupdatesonlaunch === true && Boolean(info?.update_repo)
  useEffect(() => {
    if (!wanted || launched.current) return
    launched.current = true
    checkAtStart()
  }, [wanted])

  const { tag } = result
  const openRelease = async () => {
    if (!tag) return
    const error = await ipc.openReleasePage(tag).then(
      () => undefined,
      (e: unknown) => e,
    )
    setResult((r) => (r.tag === tag ? { ...r, error } : r))
  }

  return { ...result, check, openRelease }
}
