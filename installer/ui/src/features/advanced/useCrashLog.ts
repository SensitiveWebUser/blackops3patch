// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState } from 'react'
import * as ipc from '../../lib/ipc'
import type { CrashLogReport, InstallState } from '../../lib/ipc'
import { useLatestAsk } from './useLatestAsk'

export function useCrashLog(dir: string | null, state: InstallState | null, locked: boolean) {
  const [crashes, setCrashes] = useState<CrashLogReport | null>(null)
  const ask = useLatestAsk(dir)
  const [shownFor, setShownFor] = useState(dir)
  if (shownFor !== dir) {
    setShownFor(dir)
    setCrashes(null)
  }
  useEffect(() => {
    const mine = ask.next()
    if (locked || !dir) {
      setCrashes(null)
      return
    }
    ipc.crashLog(dir).then(
      (r) => {
        if (ask.isCurrent(mine)) setCrashes(r)
      },
      () => {
        if (ask.isCurrent(mine)) setCrashes(null)
      },
    )
  }, [dir, state, locked])
  return crashes
}
