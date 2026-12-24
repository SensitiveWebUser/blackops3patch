// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useRef, useState } from 'react'

// Edits can run twice in one tick (trimField, then edit), so merging into a render's `cfg` would drop
// the earlier change. Both setters return the new config.
export function useConfigState<T extends object>(
  initial: T,
): [T, (next: T | ((prev: T) => T)) => T, (patch: Partial<T>) => T] {
  const [cfg, setState] = useState(initial)
  const latest = useRef(cfg)
  const setCfg = (next: T | ((prev: T) => T)) => {
    const value = typeof next === 'function' ? next(latest.current) : next
    latest.current = value
    setState(value)
    return value
  }
  const mergeCfg = (patch: Partial<T>) => setCfg({ ...latest.current, ...patch })
  return [cfg, setCfg, mergeCfg]
}
