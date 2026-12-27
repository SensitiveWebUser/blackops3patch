// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef } from 'react'

export function useLatestAsk(scope: unknown) {
  const count = useRef(0)
  useEffect(() => {
    count.current += 1
  }, [scope])
  return {
    next: () => ++count.current,
    isCurrent: (ticket: number) => ticket === count.current,
  }
}
