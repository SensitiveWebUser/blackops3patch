// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { RefObject } from 'react'
import * as ipc from '../lib/ipc'

export function logOncePerFailure(lastFailed: RefObject<string | null>, e: unknown, report: () => void) {
  const { code, detail } = ipc.errorCode(e)
  const key = `${code}:${detail}`
  if (lastFailed.current === key) return
  lastFailed.current = key
  report()
}
