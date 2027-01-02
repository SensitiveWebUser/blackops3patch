// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import * as ipc from '../lib/ipc'
import { msg } from '../i18n'
import type { RefObject } from 'react'
import type { Notify } from './useNotices'

export type ModAnswers = { entries: ipc.ModAnswer[]; error?: unknown }
export type Resume = { dir: string; action: ipc.ResumeAction; unsaved: boolean }
type Asks = { issued: number; applied: number }
export type Session = { report: ipc.LastSessionReport | null; unread?: unknown }
type Probe = { s: ipc.InstallState; session: Session; error: null } | { s: null; session: Session; error: unknown }
type Discovery = {
  stop: () => boolean
  isGone: () => boolean
  adopt: (folder: string) => Promise<void>
  notify: Notify
  relaunched: RefObject<boolean>
  setResumeFor: (r: Resume) => void
  onRefused: (action: ipc.ResumeAction, error: unknown) => void
  setCandidates: (games: string[]) => void
}

const DENIED = ['ACCESS_DENIED', ipc.NEEDS_ELEVATION] satisfies ipc.ErrorCode[]

export const NO_MOD_ANSWERS: ModAnswers = { entries: [] }
export const NO_SESSION: Session = { report: null }

export async function always<T>(work: () => Promise<T>, last: () => unknown): Promise<T> {
  try {
    return await work()
  } finally {
    await last()
  }
}

/** Asks are numbered; an answer for a folder since left, or older than one applied, is dropped. */
export function isCurrent(asks: Asks, ticket: number, folder: string, adopted: string | null) {
  if (folder !== adopted || ticket < asks.applied) return false
  asks.applied = ticket
  return true
}

const readSession = (folder: string): Promise<Session> =>
  ipc.lastSession(folder).then(
    (report) => ({ report }),
    (unread: unknown) => (ipc.isSentinel(unread, ipc.NOT_A_GAME_DIR) ? NO_SESSION : { report: null, unread }),
  )

export async function probeFolder(folder: string): Promise<Probe> {
  try {
    const s = await ipc.installState(folder)
    return { s, session: s.is_game_dir ? await readSession(folder) : NO_SESSION, error: null }
  } catch (e) {
    return { s: null, session: NO_SESSION, error: e }
  }
}

export async function discoverAtStartup({ stop, isGone, adopt, notify, relaunched, setResumeFor, onRefused, setCandidates }: Discovery) {
  try {
    const started = await ipc.startupArgs().catch(() => null)
    if (isGone()) return
    if (started?.dir) {
      if (stop()) return
      await adopt(started.dir)
      if (stop()) return
      ipc.locateGames().then(
        (games) => {
          if (!isGone() && games.length) setCandidates(games)
        },
        () => {},
      )
      if (started.resume === 'install' || started.resume === 'uninstall') {
        relaunched.current = true
        setResumeFor({ dir: started.dir, action: started.resume, unsaved: started.settings_unsaved })
      }
      return
    }
    if (started?.resume && started.refused) {
      relaunched.current = true
      onRefused(started.resume, started.refused)
    }
    const games = await ipc.locateGames()
    if (isGone()) return
    if (games.length) setCandidates(games)
    if (stop()) return
    if (games[0]) await adopt(games[0])
  } catch (e) {
    notify('error', msg('folder.locateFailed'), { topic: 'folder', error: e })
  }
}

export async function saveAheadOfInstall(save: () => Promise<unknown>) {
  try {
    await save()
    return { denied: null, error: null }
  } catch (e) {
    if (DENIED.some((code) => ipc.isSentinel(e, code))) return { denied: e, error: null }
    return { denied: null, error: e }
  }
}
