// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import type { BetaChoice, BetaId, BetaState } from '../../lib/ipc'
import * as ipc from '../../lib/ipc'
import type { WriteConf } from '../../app/useSettings'

interface Options {
  dir: string | null
  locked: boolean
  reloadKey: unknown
  writeConf: WriteConf
}

type Unchanged = Partial<Record<BetaId, { error: unknown }>>

export function useBetaStates({ dir, locked, reloadKey, writeConf }: Options) {
  const scope = locked ? null : dir
  const [rows, setRows] = useState<BetaState[] | null>(null)
  const [unread, setUnread] = useState<{ error: unknown } | null>(null)
  const [unchanged, setUnchanged] = useState<Unchanged>({})
  const [shownFor, setShownFor] = useState(scope)
  if (shownFor !== scope) {
    setShownFor(scope)
    setRows(null)
    setUnread(null)
    setUnchanged({})
  }
  const readFor = useRef<string | null>(null)
  const reads = useRef(0)

  const read = async (folder: string) => {
    const ticket = ++reads.current
    const [states, failed] = await ipc.betaStates(folder).then(
      (r) => [r, null] as const,
      (error: unknown) => [null, { error }] as const,
    )
    if (readFor.current !== folder || ticket !== reads.current) return
    setRows(states)
    setUnread(failed)
  }
  const readShown = useEffectEvent(read)

  useEffect(() => {
    readFor.current = scope
    if (scope) readShown(scope)
  }, [scope, reloadKey])

  const retry = () => {
    if (scope) read(scope)
  }

  const choose = async (id: BetaId, choice: BetaChoice) => {
    if (!scope) return
    const folder = scope
    const failed = await writeConf(folder, () => ipc.setBetaChoice(folder, id, choice)).then(
      () => undefined,
      (error: unknown) => ({ error }),
    )
    if (readFor.current !== folder) return
    setUnchanged((all) => ({ ...all, [id]: failed }))
    await read(folder)
  }

  return { rows, unread, unchanged, choose, retry }
}
