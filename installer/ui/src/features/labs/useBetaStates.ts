// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import type { RefObject } from 'react'
import type { BetaChoice, BetaId, BetaState } from '../../lib/ipc'
import * as ipc from '../../lib/ipc'
import type { Log } from '../../app/useActivityLog'
import { msg } from '../../i18n'

interface Handlers {
  log: Log
  beforeWrite: () => Promise<unknown>
}

interface Write extends Handlers {
  writing: RefObject<boolean>
  folder: string
  id: BetaId
  choice: BetaChoice
}

async function writeChoice({ writing, log, beforeWrite, folder, id, choice }: Write) {
  writing.current = true
  try {
    await beforeWrite()
    await ipc.setBetaChoice(folder, id, choice)
  } catch (e) {
    log(msg('labs.writeFailed', { name: msg(`labs.name.${id}`) }), { tone: 'error', error: e })
  } finally {
    writing.current = false
  }
}

interface Options extends Handlers {
  dir: string | null
  locked: boolean
  reloadKey: unknown
}

export function useBetaStates({ dir, locked, reloadKey, log, beforeWrite }: Options) {
  const [rows, setRows] = useState<BetaState[] | null>(null)
  const readFor = useRef<string | null>(null)
  const writing = useRef(false)

  const read = async (folder: string) => {
    try {
      const states = await ipc.betaStates(folder)
      if (readFor.current === folder) setRows(states)
    } catch (e) {
      if (readFor.current !== folder) return
      setRows(null)
      log(msg('labs.readFailed'), { tone: 'error', error: e })
    }
  }
  const readShown = useEffectEvent(read)

  useEffect(() => {
    if (!dir || locked) {
      readFor.current = null
      setRows(null)
      return
    }
    readFor.current = dir
    readShown(dir)
  }, [dir, locked, reloadKey])

  const choose = async (id: BetaId, choice: BetaChoice) => {
    if (!dir || locked || writing.current) return
    const folder = dir
    await writeChoice({ writing, log, beforeWrite, folder, id, choice })
    if (readFor.current === folder) await read(folder)
  }

  return { rows, choose }
}
