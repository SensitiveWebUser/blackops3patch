// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent } from 'react'

type Subscribe<A extends unknown[], R> = (heard: (...args: A) => R) => Promise<() => void>

/** Listens while mounted, and always calls the newest `handler`. */
export function useWindowListener<A extends unknown[], R>(subscribe: Subscribe<A, R>, handler: (...args: A) => R, what: string) {
  const heard = useEffectEvent(handler)
  useEffect(() => {
    const listening = subscribe((...args) => heard(...args))
    listening.catch((e: unknown) => console.warn(`could not listen for ${what}`, e))
    return () => {
      listening.then(
        (stop) => stop(),
        () => {},
      )
    }
  }, [])
}
