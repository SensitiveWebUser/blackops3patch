// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import * as ipc from '../lib/ipc'
import { msg } from '../i18n'
import { folderSummary, fileNames, type FolderState } from '../domain/installState'
import { trimmedForSave } from '../lib/trim'
import type { RefObject } from 'react'
import type { Descriptor, Log } from './useActivityLog'
import type { Config } from './useSettings'

export type ModAnswers = { entries: ipc.ModAnswer[]; modifiedMs: number | null }
export type Resume = { dir: string; action: ipc.ResumeAction }
export type Asks = { issued: number; applied: number }
type Probe = { s: ipc.InstallState; report: ipc.LastSessionReport | null; error: null } | { s: null; report: null; error: unknown }
type Discovery = {
  stop: () => boolean
  isGone: () => boolean
  adopt: (folder: string) => Promise<FolderState>
  log: Log
  infoRef: RefObject<ipc.AppInfo | null>
  firstProbe: (s: FolderState | null) => void
  relaunched: RefObject<boolean>
  setResumeFor: (r: Resume) => void
  setCandidates: (games: string[]) => void
}

const DENIED = ['ACCESS_DENIED', ipc.NEEDS_ELEVATION]

export const NO_MOD_ANSWERS: ModAnswers = { entries: [], modifiedMs: null }

export const toModAnswers = (r: ipc.ModAnswerList): ModAnswers => ({ entries: r.entries, modifiedMs: r.modified_secs == null ? null : r.modified_secs * 1000 })

export async function always<T>(work: () => Promise<T>, last: () => unknown): Promise<T> {
  try {
    return await work()
  } finally {
    await last()
  }
}

export function announceFolder(log: Log, info: ipc.AppInfo | null, how: Descriptor, s: FolderState) {
  log(how)
  log(folderSummary(s, fileNames(info)))
}

/** Asks are numbered; an answer for a folder since left, or older than one applied, is dropped. */
export function isCurrent(asks: Asks, ticket: number, folder: string, adopted: string | null) {
  if (folder !== adopted || ticket < asks.applied) return false
  asks.applied = ticket
  return true
}

export async function probeFolder(folder: string): Promise<Probe> {
  try {
    const s = await ipc.installState(folder)
    const report = s.is_game_dir ? await ipc.lastSession(folder).catch(() => null) : null
    return { s, report, error: null }
  } catch (e) {
    return { s: null, report: null, error: e }
  }
}

export async function discoverAtStartup({ stop, isGone, adopt, log, infoRef, firstProbe, relaunched, setResumeFor, setCandidates }: Discovery) {
  try {
    const started = await ipc.startupArgs().catch(() => null)
    if (isGone()) return
    if (started?.dir) {
      if (stop()) return
      const s = await adopt(started.dir)
      if (stop()) return
      announceFolder(log, infoRef.current, msg('log.gameFolderSet', { folder: started.dir }), s)
      firstProbe(s)
      ipc.locateGames().then(
        (games) => {
          if (!isGone() && games.length) setCandidates(games)
        },
        () => {},
      )
      if (started.resume === 'install' || started.resume === 'uninstall') {
        relaunched.current = true
        setResumeFor({ dir: started.dir, action: started.resume })
      }
      return
    }
    if (started?.resume && started.refused) {
      relaunched.current = true
      log(msg(started.resume === 'install' ? 'install.failed' : 'uninstall.failed'), { tone: 'error', error: started.refused })
    }
    const listed = await ipc.locateGames()
    if (isGone()) return
    const games = Array.isArray(listed) ? listed : []
    if (games.length) setCandidates(games)
    if (stop()) return
    const found = games[0]
    if (!found) {
      log(msg('log.gameFolderNotFound'))
      firstProbe(null)
      return
    }
    const s = await adopt(found)
    if (stop()) return
    announceFolder(log, infoRef.current, msg('log.foundGameFolder', { folder: found }), s)
    firstProbe(s)
  } catch (e) {
    log(msg('log.locateFailed'), { tone: 'error', error: e })
  }
}

export async function saveAheadOfInstall(dir: string, cfg: Config) {
  try {
    await ipc.saveConfig(dir, trimmedForSave(cfg))
    return { denied: null, error: null }
  } catch (e) {
    if (DENIED.some((code) => ipc.isSentinel(e, code))) return { denied: e, error: null }
    return { denied: null, error: e }
  }
}
