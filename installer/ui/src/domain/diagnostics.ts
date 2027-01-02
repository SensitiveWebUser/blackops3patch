// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { buildLabel, launchOptionConfirmed, type FolderState } from './installState'
import type { AppInfo, LastSessionReport } from '../lib/ipc'

export const CHECKLIST_VERSION = 1

const matchOf = (flag: boolean | null | undefined) => (flag === true ? 'matches' : flag === false ? 'differs' : 'not compared')

type DiagnosticsInput = {
  info?: Partial<Pick<AppInfo, 'version' | 'commit' | 'os'>> | null
  state?: Partial<FolderState> | null
  noFolder?: boolean
  lastSession?: (Pick<LastSessionReport, 'session' | 'launch_option_confirmed'> & Partial<Pick<LastSessionReport, 'last_start'>>) | null
  sessionUnread?: boolean
}

/** `state`: null until the folder has been checked. */
export function diagnosticsReport({ info, state, noFolder = false, lastSession = null, sessionUnread = false }: DiagnosticsInput): string {
  const s: Partial<FolderState> = state ?? {}
  const unseen = noFolder || !state ? 'not checked' : s.unread ? 'could not be read' : null
  const unseenSession = unseen ?? (sessionUnread ? 'could not be read' : null)
  const build = buildLabel(s.game_build)
  const buildLine = build ? `${build} (${s.game_build?.supported === false ? 'unsupported' : 'supported'})` : 'unknown'
  const file = (installed: boolean | undefined, matches: boolean | null | undefined) => unseen ?? (installed ? `installed, ${matchOf(matches)}` : 'not installed')
  return (
    [
      `blackops3patch installer ${info?.version ?? 'unknown'} (commit ${info?.commit ?? 'unknown'})`,
      `os: ${info?.os ?? 'unknown'}`,
      `game folder: ${noFolder ? 'none chosen' : (unseen ?? (s.updating ? 'game file missing for now' : s.is_game_dir ? 'a game folder' : 'not a game folder'))}`,
      `game build: ${buildLine}`,
      `patch: ${file(s.patch_installed, s.patch_matches_payload)}`,
      `dsound proxy: ${s.foreign_dsound ? 'another dsound.dll is in place' : file(s.dsound_installed, s.dsound_matches_payload)}`,
      `conf: ${unseen ?? (s.conf_exists ? 'present' : 'missing')}`,
      `last start: ${unseenSession ?? lastSession?.last_start?.outcome ?? 'no record'}`,
      `last session: ${unseenSession ?? sessionLine(lastSession)}`,
    ].join('\n') + '\n'
  )
}

function sessionLine(report: DiagnosticsInput['lastSession']): string {
  const s = report?.session
  if (!s) return 'unknown'
  const confirmed = `confirmed ${launchOptionConfirmed(report) ? 'yes' : 'no'}`
  if (s.kind === 'no_log') return `no log, ${confirmed}`
  if (s.kind === 'no_checklist') return `no checklist, ${confirmed}`
  if (s.kind === 'unknown_format') return `unknown format v${s.version}, ${confirmed}`
  const rows = s.not_active
  const ids = rows.length ? ` (${rows.map((r) => r.id).join(', ')})` : ''
  return `v${CHECKLIST_VERSION}, ${s.counted} counted, ${s.not_active_count} not active${ids}, ${confirmed}`
}
