// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef, useState } from 'react'
import * as ipc from '../lib/ipc'
import { checkForUpdate, isUnseen } from '../lib/updates'
import { msg } from '../i18n'
import type { Log } from './useActivityLog'
import type { LoadedPrefs } from './usePrefs'

export type UpdateStatus = 'idle' | 'checking' | 'current' | 'available' | 'error'
export type UpdateResult = { status: UpdateStatus; tag?: string | null; error?: unknown }
type Common = { info: ipc.AppInfo | null; log: Log; onSeen: (tag: string) => void; fetchImpl?: typeof fetch | undefined }
type CheckArgs = Common & { automatic: boolean; lastSeenTag: string | null | undefined; setResult: (r: UpdateResult) => void }

// Module-level: React Compiler 1.0 cannot compile a try holding conditionals.
async function checkOnce({ automatic, info, log, lastSeenTag, onSeen, fetchImpl, setResult }: CheckArgs) {
  setResult({ status: 'checking', tag: null, error: null })
  try {
    const r = await checkForUpdate({ currentVersion: info?.version ?? '', repo: info?.update_repo ?? '', fetchImpl })
    if (!r) {
      setResult({ status: 'current', tag: null, error: null })
      return log(msg('update.upToDate', { version: info?.version }))
    }
    setResult({ status: 'available', tag: r.tag, error: null })
    const news = !automatic || isUnseen(r.tag, lastSeenTag)
    log(msg('update.available', { tag: r.tag }), { tone: news ? 'success' : 'info' })
    onSeen(r.tag)
  } catch (e) {
    setResult({ status: 'error', tag: null, error: e })
    if ((e as { code?: unknown } | null)?.code === 'UPDATE_NOT_CONFIGURED') return log(msg('error.UPDATE_NOT_CONFIGURED'))
    log(msg('update.failed'), { tone: 'error', error: e })
  }
}

export function useUpdateCheck({ info, log, prefs, onSeen, fetchImpl, paused = false }: Common & { prefs?: LoadedPrefs | null; paused?: boolean }) {
  const [result, setResult] = useState<UpdateResult>({ status: 'idle', tag: null, error: null })
  const launched = useRef(false)

  const lastSeenTag = prefs?.lastseentag
  const run = ({ automatic = false }: { automatic?: boolean } = {}) => checkOnce({ automatic, info, log, lastSeenTag, onSeen, fetchImpl, setResult })
  const check = () => run()

  const wanted = !paused && prefs?.checkupdatesonlaunch === true && Boolean(info?.update_repo)
  useEffect(() => {
    if (!wanted || launched.current) return
    launched.current = true
    run({ automatic: true })
  }, [wanted, run])

  const tag = result.tag
  const openRelease = async () => {
    if (!tag) return
    try {
      await ipc.openReleasePage(tag)
    } catch (e) {
      log(msg('update.openFailed'), { tone: 'error', error: e })
    }
  }

  return { ...result, check, openRelease }
}
