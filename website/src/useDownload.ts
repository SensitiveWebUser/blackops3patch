// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState } from 'react'
import { findDownload, type Found } from './releases'

export type DownloadState = { kind: 'loading' } | Found

export function useDownload(): DownloadState {
  const [state, setState] = useState<DownloadState>({ kind: 'loading' })
  useEffect(() => {
    let gone = false
    findDownload().then((found) => { if (!gone) setState(found) })
    return () => { gone = true }
  }, [])
  return state
}
