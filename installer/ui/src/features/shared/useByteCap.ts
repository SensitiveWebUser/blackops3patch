// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef } from 'react'
import type { AppInfo } from '../../lib/ipc'
import { capUtf8 } from '../../lib/trim'

export type Limits = Pick<AppInfo, 'playername_max' | 'password_max'>

/**
 * While an IME composes, raw text passes through: cutting mid-composition would end it. Native
 * listeners, because React only hears composition events if it found a DOM at import.
 */
export function useByteCap(max: number | undefined, onValue: (value: string) => void) {
  const ref = useRef<HTMLInputElement>(null)
  const composing = useRef(false)
  const capped = (v: string) => (max ? capUtf8(v, max) : v)
  const composed = useEffectEvent((v: string) => onValue(capped(v)))

  useEffect(() => {
    const el = ref.current
    if (!el) return
    const start = () => {
      composing.current = true
    }
    const end = (e: CompositionEvent) => {
      composing.current = false
      composed((e.target as HTMLInputElement).value)
    }
    el.addEventListener('compositionstart', start)
    el.addEventListener('compositionend', end)
    return () => {
      el.removeEventListener('compositionstart', start)
      el.removeEventListener('compositionend', end)
    }
  }, [])

  const onValueChange = (v: string) => onValue(composing.current ? v : capped(v))
  return { ref, onValueChange }
}

export function nearCap(used: number, max: number | undefined) {
  return !!max && used * 5 >= max * 4
}
