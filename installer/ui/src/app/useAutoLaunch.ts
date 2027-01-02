// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef, useState } from 'react'
import { useInterval, useWindowEvent } from '@mantine/hooks'

export const AUTO_LAUNCH_SECONDS = 5

type Options = { enabled: boolean; allowed: boolean; late?: boolean; launch: () => void }

/** Must not start a countdown once `late` (the tool has been used, or its preferences were read late); one already running goes on. */
export function useAutoLaunch({ enabled, allowed, late = false, launch }: Options) {
  const [remaining, setRemaining] = useState<number | null>(null)
  const left = useRef<number | null>(null)
  const over = useRef(false)
  const [cancelled, setCancelled] = useState(false)

  const end = () => {
    over.current = true
    left.current = null
    setRemaining(null)
  }

  const timer = useInterval(() => {
    if (over.current) return
    const next = (left.current ?? 0) - 1
    left.current = next
    if (next > 0) return setRemaining(next)
    end()
    launch()
  }, 1000)

  const go = enabled && allowed
  useEffect(() => {
    if (over.current) return
    if (!go || (late && left.current === null)) {
      if (late || left.current !== null) end()
      return
    }
    left.current = left.current ?? AUTO_LAUNCH_SECONDS
    setRemaining(left.current)
    timer.start()
    return timer.stop
  }, [go, late])
  useEffect(() => {
    if (remaining === null) timer.stop()
  }, [remaining])

  const cancel = () => {
    if (over.current || left.current === null) return
    end()
    setCancelled(true)
  }

  useWindowEvent('keydown', (e) => {
    if (e.key === 'Escape') cancel()
  })

  return { remaining, cancelled, cancel }
}
