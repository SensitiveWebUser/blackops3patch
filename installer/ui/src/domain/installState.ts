// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { Args, Message, MessageKey } from '../i18n/index'
import { hex8 } from '../lib/format'
import type { AppInfo, GameBuild, InstallState, LastSession, LastSessionReport, Prefs, StartOutcome } from '../lib/ipc'

export type Level = 'none' | 'partial' | 'full' | 'warn'
export type Action = 'browse' | 'install' | 'launch' | 'none'
export type Gap = 'launch' | 'otherCopy' | 'notActive' | 'start' | 'unreadable'
export type Protection = {
  level: Level
  action: Action
  text?: Message | null
  hint?: Message | null
  filesComplete?: boolean
  gap?: Gap
  steam?: string
  count?: number
  start?: StartOutcome
  unproven?: boolean
}
type FileNames = { patch: string; proxy: string }
export type Tone = 'ok' | 'neutral' | 'warn' | 'danger'
type Verdict = Pick<LastSessionReport, 'session' | 'launch_option_confirmed'> & Partial<Pick<LastSessionReport, 'last_start' | 'log_modified_secs'>>

export type FolderState = InstallState & { updating?: boolean; unread?: Message }

export const hasGame = (s: FolderState) => s.is_game_dir || s.updating === true

const msg = (key: MessageKey, args?: Args): Message => ({ key, args })

export const fileNames = (info: Pick<AppInfo, 'patch_dll' | 'proxy_dll'> | null | undefined): FileNames => ({
  patch: info?.patch_dll ?? '',
  proxy: info?.proxy_dll ?? 'dsound.dll',
})

export const isStale = (s: InstallState) => s.patch_matches_payload === false || s.dsound_matches_payload === false

export const patchDone = (s: InstallState) => Boolean(s.dsound_installed && s.patch_installed && !s.foreign_dsound)

/** Whether the game is protected and, if not, what fixes it. An unmatched state must never be `full`. */
export function protectionOf(dir: string | null | undefined, s: FolderState, names: FileNames): Protection {
  if (s.unread) return { level: 'none', text: s.unread, hint: null, action: 'browse' }
  if (!s.dsound_installed && !s.patch_installed && !s.is_game_dir) {
    return { level: 'none', text: dir ? msg('state.notGameDir') : msg('state.noFolder'), hint: msg('protection.actionBrowse'), action: 'browse' }
  }
  if (!s.dsound_installed && !s.patch_installed && s.is_game_dir) {
    return { level: 'none', text: msg('state.notInstalled'), hint: msg('protection.actionInstall'), action: 'install' }
  }
  if (!hasGame(s)) {
    return { level: 'partial', text: msg('protection.wrongFolder'), hint: msg('protection.actionBrowse'), action: 'browse' }
  }
  if (s.foreign_dsound) {
    return { level: 'partial', text: msg('protection.foreignBlocked'), hint: msg('protection.actionMoveAside'), action: 'install' }
  }
  if (!s.dsound_installed || !s.patch_installed) {
    return {
      level: 'partial',
      text: msg('protection.halfInstalled', { file: s.dsound_installed ? names.patch : names.proxy }),
      hint: msg('protection.actionRepair'),
      action: 'install',
    }
  }
  if (isStale(s)) {
    return { level: 'partial', text: msg('protection.stale'), hint: null, action: 'install' }
  }
  if (s.game_build?.supported === false) {
    return { level: 'partial', text: msg('build.unsupportedTitle'), hint: null, action: 'none' }
  }
  if (!s.game_build) {
    return { level: 'warn', text: null, hint: msg('build.unreadableTip'), action: 'launch', filesComplete: true, gap: 'unreadable' }
  }
  if (s.is_game_dir && s.dsound_installed && s.patch_installed) {
    return { level: 'full', text: null, hint: null, action: 'launch' }
  }
  return { level: 'none', text: msg('state.notInstalled'), hint: msg('protection.actionInstall'), action: 'install' }
}

export type PatchFiles = 'upToDate' | 'installed' | 'outOfDate' | 'incomplete' | 'notInstalled'

export function patchFilesOf(s: InstallState): PatchFiles {
  if (!s.dsound_installed && !s.patch_installed) return 'notInstalled'
  if (!patchDone(s)) return 'incomplete'
  if (isStale(s)) return 'outOfDate'
  if (s.patch_matches_payload === true && s.dsound_matches_payload === true) return 'upToDate'
  return 'installed'
}

export const PATCH_FILES: Readonly<Record<PatchFiles, Readonly<{ key: MessageKey; tone: Tone }>>> = Object.freeze({
  upToDate: Object.freeze({ key: 'files.upToDate', tone: 'ok' }),
  installed: Object.freeze({ key: 'files.installed', tone: 'neutral' }),
  outOfDate: Object.freeze({ key: 'files.outOfDate', tone: 'warn' }),
  incomplete: Object.freeze({ key: 'files.incomplete', tone: 'warn' }),
  notInstalled: Object.freeze({ key: 'files.notInstalled', tone: 'neutral' }),
})

export const SETUP_STEPS = Object.freeze(['folder', 'settings', 'install'] as const)
export type SetupStep = (typeof SETUP_STEPS)[number]
type SetupPrefs = Pick<Prefs, 'checkupdatesonlaunch'> | null | undefined

export function setupStepsOf(s: InstallState, prefs: SetupPrefs) {
  const done: Record<SetupStep, boolean> = {
    folder: Boolean(s.is_game_dir),
    settings: typeof prefs?.checkupdatesonlaunch === 'boolean',
    install: patchDone(s),
  }
  return SETUP_STEPS.map((id) => ({ id, done: done[id] }))
}

export function setupNeeded(s: InstallState, prefs: SetupPrefs, { elevated = false }: { elevated?: boolean } = {}): boolean {
  return setupStepsOf(s, prefs).some((step) => !step.done && !(elevated && step.id === 'settings'))
}

export type PrimaryAction = 'checking' | 'play' | 'repair' | 'browse' | 'install' | 'none'

export function primaryActionOf(prot: Pick<Protection, 'level' | 'action'>, probed: boolean): PrimaryAction {
  if (!probed) return 'checking'
  if (prot.action === 'launch') return 'play'
  if (prot.action === 'install' && prot.level === 'partial') return 'repair'
  return prot.action
}

export const PRIMARY_LABEL: Readonly<Record<Exclude<PrimaryAction, 'checking' | 'none'>, MessageKey>> = Object.freeze({
  browse: 'action.chooseFolder',
  install: 'action.install',
  repair: 'action.repair',
  play: 'action.play',
})

export const playGate = (prot: Partial<Protection> | null | undefined): 'go' | 'confirm' => (prot?.level === 'full' || prot?.filesComplete === true ? 'go' : 'confirm')

/** True only for a folder that starts without a question. */
export const autoLaunchAllowed = ({
  level,
  isLinux,
  launchOptionConfirmed = false,
  otherCopy = false,
}: {
  level: Level | undefined
  isLinux: boolean
  launchOptionConfirmed?: boolean
  otherCopy?: boolean
}) => level === 'full' && (!isLinux || launchOptionConfirmed === true) && !otherCopy

/** Why the form is locked, or null. It must stay locked during an uninstall. */
export function formLockOf(
  dir: string | null | undefined,
  state: Pick<FolderState, 'is_game_dir' | 'updating' | 'unread'> | null | undefined,
  { uninstalling = false, asking = false }: { uninstalling?: boolean; asking?: boolean } = {},
): Message | null {
  if (state?.updating) return msg('settings.updating')
  if (state?.unread) return state.unread
  if (!state?.is_game_dir) return dir ? msg('settings.notGameFolder') : msg('settings.needFolder')
  if (!uninstalling) return null
  return asking ? msg('settings.asking') : msg('settings.uninstalling')
}

export const buildLabel = (gameBuild: GameBuild | null | undefined): string | null => (gameBuild ? `${hex8(gameBuild.time_date_stamp)}-${hex8(gameBuild.size_of_image)}` : null)

export const launchOptionConfirmed = (report: Pick<LastSessionReport, 'launch_option_confirmed'> | null | undefined) => report?.launch_option_confirmed === true

export function withLaunchConfirmation(prot: Protection, { isLinux, confirmed }: { isLinux: boolean; confirmed: boolean }): Protection {
  if (!isLinux || confirmed || prot.level !== 'full') return prot
  return { level: 'warn', action: 'launch', filesComplete: true, gap: 'launch' }
}

export const START_KEYS: Readonly<Record<StartOutcome, MessageKey>> = Object.freeze({
  unfinished: 'start.unfinished',
  active: 'start.active',
  degraded: 'start.degraded',
  unsupported_build: 'start.unsupportedBuild',
  hooking_failed: 'start.hookingFailed',
  integrity_failed: 'start.integrityFailed',
})

export function currentChecklist(report: Verdict | null | undefined) {
  const s = report?.session
  if (s?.kind !== 'checked') return null
  const start = report?.last_start
  if (!start) return s
  if (start.outcome !== 'active' && start.outcome !== 'degraded') return null
  return (report?.log_modified_secs ?? 0) >= start.secs ? s : null
}

function startGap(start: StartOutcome): Protection | null {
  const gap = { gap: 'start', start } as const
  if (start === 'active') return null
  if (start === 'unfinished') return { ...gap, level: 'warn', hint: msg('protection.startUnfinishedTip'), action: 'launch', filesComplete: true }
  if (start === 'degraded') return { ...gap, level: 'warn', hint: msg('protection.startDegradedTip'), action: 'launch', filesComplete: true }
  if (start === 'unsupported_build') return { ...gap, level: 'warn', hint: msg('protection.startUnsupportedTip'), action: 'launch' }
  return { ...gap, level: 'partial', hint: msg('protection.startFailedTip'), action: 'install' }
}

export function withKnownGaps(
  prot: Protection,
  { otherCopy = false, steam = '', report = null }: { otherCopy?: boolean; steam?: string; report?: Verdict | null } = {},
): Protection {
  if (otherCopy && (prot.level === 'full' || prot.gap === 'launch')) {
    return { level: 'warn', hint: msg('protection.otherCopyTip'), action: 'launch', filesComplete: true, gap: 'otherCopy', steam }
  }
  const start = report?.last_start ? startGap(report.last_start.outcome) : null
  if (prot.gap === 'unreadable') return start && !start.filesComplete ? { ...prot, filesComplete: false } : prot
  if (prot.gap === 'launch' && start && !start.filesComplete) return start
  if (prot.level !== 'full') return prot
  const count = currentChecklist(report)?.not_active_count ?? 0
  if (launchOptionConfirmed(report) && count > 0) {
    return { level: 'warn', hint: msg('protection.notActiveTip'), action: 'launch', filesComplete: true, gap: 'notActive', count }
  }
  if (report?.last_start) return start ?? prot
  return launchOptionConfirmed(report) ? prot : { ...prot, unproven: true }
}

export type Status = { tone: Tone | 'checking'; word: Message; detail: Message | null }

/** `sessionUnread`: the log of the last start is there, but could not be read. */
export function statusOf(prot: Protection, { probed = true, sessionUnread = false }: { probed?: boolean; sessionUnread?: boolean } = {}): Status {
  if (!probed) return { tone: 'checking', word: msg('status.checking'), detail: null }
  if (prot.gap === 'otherCopy') return { tone: 'warn', word: msg('status.needsAttention'), detail: msg('state.detailOtherCopy', { steam: prot.steam }) }
  if (prot.gap === 'unreadable') return { tone: 'warn', word: msg('status.needsAttention'), detail: msg('build.unreadable') }
  if (prot.gap === 'notActive') return { tone: 'warn', word: msg('status.needsAttention'), detail: msg('state.detailNotActive', { count: prot.count }) }
  if (prot.gap === 'start' && prot.start) {
    const [tone, word] = prot.filesComplete ? (['warn', 'status.needsAttention'] as const) : (['danger', 'status.notProtected'] as const)
    return { tone, word: msg(word), detail: msg(START_KEYS[prot.start]) }
  }
  if (sessionUnread && (prot.gap === 'launch' || prot.unproven)) return { tone: 'neutral', word: msg('status.installed'), detail: msg('state.detailSessionUnread') }
  if (prot.gap === 'launch') return { tone: 'neutral', word: msg('status.installed'), detail: msg('state.detailLaunchOption') }
  if (prot.level === 'none' && prot.text?.key === 'state.notGameDir') return { tone: 'warn', word: msg('status.notGameDir'), detail: prot.text }
  if (prot.level === 'none' && prot.text?.key === 'state.unread') return { tone: 'warn', word: msg('status.needsAttention'), detail: prot.text }
  if (prot.unproven) return { tone: 'neutral', word: msg('status.installed'), detail: msg('state.detailUnproven') }
  if (prot.level === 'full') return { tone: 'ok', word: msg('status.protected'), detail: msg('state.detailActive') }
  if (prot.level === 'none') return { tone: 'neutral', word: msg('status.notInstalled'), detail: prot.text ?? null }
  if (prot.action === 'browse' || prot.action === 'none') return { tone: 'danger', word: msg('status.notProtected'), detail: prot.text ?? null }
  return { tone: 'warn', word: msg('status.needsAttention'), detail: prot.text ?? null }
}

type StatusFacts = { isLinux: boolean | null; otherCopy: boolean; steam: string; report: Verdict | null; sessionUnread?: boolean; probed: boolean }

/** `isLinux` is null until the platform is known; the launch option is then not named. */
export function protectionStatus(dir: string | null, s: FolderState, names: FileNames, { isLinux, otherCopy, steam, report, sessionUnread = false, probed }: StatusFacts) {
  const files = protectionOf(dir, s, names)
  const prot = withKnownGaps(withLaunchConfirmation(files, { isLinux: isLinux !== false, confirmed: launchOptionConfirmed(report) }), { otherCopy, steam, report })
  const status = statusOf(prot, { probed, sessionUnread })
  if (isLinux === null && prot.gap === 'launch') status.detail = null
  return { prot, primary: primaryActionOf(prot, probed), status }
}

export const SESSION_KEYS: Readonly<Record<Exclude<LastSession['kind'], 'checked'>, MessageKey>> = Object.freeze({
  no_log: 'session.noLog',
  no_checklist: 'session.noChecklist',
  unknown_format: 'session.unknownFormat',
})
