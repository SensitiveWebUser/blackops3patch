// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useInterval } from '@mantine/hooks'
import { msg } from '../i18n'
import type { Log } from './useActivityLog'

/** `late` once the tool has been used: opening it may start the game, coming back to it may not. */
type Options = { enabled: boolean; allowed: boolean; late?: boolean; seconds?: number; launch: () => void; log: Log }

export function useAutoLaunch({ enabled, allowed, late = false, seconds = 5, launch, log }: Options) {
  const [remaining, setRemaining] = useState<number | null>(null)
  const left = useRef<number | null>(null)
  const over = useRef(false)
  const announce = useEffectEvent((count: number) => log(msg('autolaunch.countdown', { count })))
  const fire = useEffectEvent(() => launch())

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
    fire()
  }, 1000)

  const go = enabled === true && allowed === true
  useEffect(() => {
    if (over.current) return
    if (!go || (late && left.current === null)) {
      if (late || left.current !== null) end()
      return
    }
    if (left.current === null) {
      left.current = seconds
      announce(seconds)
    }
    setRemaining(left.current)
    timer.start()
    return timer.stop
  }, [go, late, seconds])
  useEffect(() => {
    if (remaining === null) timer.stop()
  }, [remaining])

  const cancel = () => {
    if (over.current || left.current === null) return
    end()
    log(msg('autolaunch.cancelled'))
  }

  return { remaining, cancel }
}
