// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { buildLabel, launchOptionConfirmed } from './installState'
import type { AppInfo, InstallState, LastSessionReport } from '../lib/ipc'

export const CHECKLIST_VERSION = 1

const matchOf = (flag: boolean | null | undefined) => (flag === true ? 'matches' : flag === false ? 'differs' : 'not compared')

export type DiagnosticsInput = {
  info?: Partial<Pick<AppInfo, 'version' | 'commit' | 'os'>> | null
  state?: Partial<InstallState> | null
  lastSession?: (Pick<LastSessionReport, 'session' | 'launch_option_confirmed'> & Partial<Pick<LastSessionReport, 'last_start'>>) | null
  dsoundTail?: string | null
}

export function diagnosticsReport({ info, state, lastSession = null, dsoundTail = '' }: DiagnosticsInput): string {
  const s: Partial<InstallState> = state ?? {}
  const build = buildLabel(s.game_build)
  const buildLine = build ? `${build} (${s.game_build?.supported === false ? 'unsupported' : 'supported'})` : 'unknown'
  const file = (installed: boolean | undefined, matches: boolean | null | undefined) => (installed ? `installed, ${matchOf(matches)}` : 'not installed')
  return (
    [
      `blackops3patch installer ${info?.version ?? 'unknown'} (commit ${info?.commit ?? 'unknown'})`,
      `os: ${info?.os ?? 'unknown'}`,
      `game folder: ${s.is_game_dir ? 'a game folder' : 'not a game folder'}`,
      `game build: ${buildLine}`,
      `patch: ${file(s.patch_installed, s.patch_matches_payload)}`,
      `dsound proxy: ${s.foreign_dsound ? 'another dsound.dll is in place' : file(s.dsound_installed, s.dsound_matches_payload)}`,
      `conf: ${s.conf_exists ? 'present' : 'missing'}`,
      `last start: ${lastSession?.last_start?.outcome ?? 'no record'}`,
      `last session: ${sessionLine(lastSession)}`,
    ].join('\n') +
    '\n' +
    dsoundSection(dsoundTail)
  )
}

function dsoundSection(tail: string | null | undefined): string {
  const text = String(tail ?? '').replace(/\r\n?/g, '\n')
  if (text.trim() === '') return ''
  return `dsound log (tail):\n${text.endsWith('\n') ? text : text + '\n'}`
}

function sessionLine(report: DiagnosticsInput['lastSession']): string {
  const s = report?.session
  if (!s) return 'unknown'
  const confirmed = `confirmed ${launchOptionConfirmed(report) ? 'yes' : 'no'}`
  if (s.kind === 'no_log') return `no log, ${confirmed}`
  if (s.kind === 'no_checklist') return `no checklist, ${confirmed}`
  if (s.kind === 'unknown_format') return `unknown format v${s.version}, ${confirmed}`
  if (s.kind !== 'checked') return 'unknown'
  const rows = s.not_active ?? []
  const missing = s.not_active_count ?? rows.length
  const ids = rows.length ? ` (${rows.map((r) => r.id).join(', ')})` : ''
  return `v${CHECKLIST_VERSION}, ${s.counted} counted, ${missing} not active${ids}, ${confirmed}`
}
