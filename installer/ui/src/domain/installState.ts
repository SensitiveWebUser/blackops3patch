// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { Args, Message, MessageKey } from '../i18n/index'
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
export type FileNames = { patch: string; proxy: string }
export type Tone = 'ok' | 'neutral' | 'warn' | 'danger'
type Verdict = Pick<LastSessionReport, 'session' | 'launch_option_confirmed'> & Partial<Pick<LastSessionReport, 'last_start' | 'log_modified_secs'>>

/** `updating`: the exe was here a moment ago, so Steam is replacing it. */
export type FolderState = InstallState & { updating?: boolean }

const msg = (key: MessageKey, args?: Args): Message => ({ key, args })

export const fileNames = (info: Pick<AppInfo, 'patch_dll' | 'proxy_dll'> | null | undefined): FileNames => ({
  patch: info?.patch_dll ?? '',
  proxy: info?.proxy_dll ?? 'dsound.dll',
})

const isStale = (s: InstallState) => s.patch_matches_payload === false || s.dsound_matches_payload === false

export const patchDone = (s: InstallState) => Boolean(s.dsound_installed && s.patch_installed && !s.foreign_dsound)

/**
 * Is the game protected, and if not, what fixes it. Rows are exclusive, tested top to bottom; the
 * last `return` is unreachable and is not green on purpose. `conf_exists` is deliberately unused:
 * the DLL writes a missing conf itself.
 */
export function protectionOf(dir: string | null | undefined, s: FolderState, names: FileNames): Protection {
  if (!s.dsound_installed && !s.patch_installed && !s.is_game_dir) {
    return { level: 'none', text: dir ? msg('state.notGameDir') : msg('state.noFolder'), hint: msg('protection.actionBrowse'), action: 'browse' }
  }
  if (!s.dsound_installed && !s.patch_installed && s.is_game_dir) {
    return { level: 'none', text: msg('state.notInstalled'), hint: msg('protection.actionInstall'), action: 'install' }
  }
  if (!s.is_game_dir && !s.updating) {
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
    return { level: 'partial', text: msg('protection.stale'), hint: msg('protection.staleTip'), action: 'install' }
  }
  if (s.game_build?.supported === false) {
    return { level: 'partial', text: msg('build.unsupportedBadge'), hint: null, action: 'none' }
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
  if (!s.dsound_installed && !s.patch_installed) return s.foreign_dsound ? 'incomplete' : 'notInstalled'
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

export function folderSummary(s: InstallState, names: FileNames): Message {
  if (!s.is_game_dir) return msg('state.notGameDir')
  if (s.dsound_installed && s.patch_installed) return msg('state.installed')
  if (s.dsound_installed || s.patch_installed) {
    return msg('state.partial', {
      present: s.dsound_installed ? names.proxy : names.patch,
      missing: s.dsound_installed ? names.patch : names.proxy,
    })
  }
  return msg('state.notInstalled')
}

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

/** An unattended launch must never need a confirm, so only a fully protected folder qualifies. */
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

/** Locked during uninstall too: a save then would write the conf back after it was deleted. */
export function formLockOf(dir: string | null | undefined, state: Pick<FolderState, 'is_game_dir' | 'updating'> | null | undefined, busy: string | null = null): Message | null {
  if (state?.updating) return msg('settings.updating')
  if (!state?.is_game_dir) return dir ? msg('settings.notGameFolder') : msg('settings.needFolder')
  return busy === 'uninstall' ? msg('settings.uninstalling') : null
}

const hex8 = (n: number) => (n >>> 0).toString(16).toUpperCase().padStart(8, '0')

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

export type Status = { tone: Tone | 'checking'; word: Message; detail: Message | null; fix?: 'chooseFolder' }

export function statusOf(prot: Protection, { probed = true }: { probed?: boolean } = {}): Status {
  if (!probed) return { tone: 'checking', word: msg('footer.checking'), detail: null }
  if (prot.gap === 'otherCopy') return { tone: 'warn', word: msg('footer.needsAttention'), detail: msg('state.detailOtherCopy', { steam: prot.steam }) }
  if (prot.gap === 'unreadable') return { tone: 'warn', word: msg('footer.needsAttention'), detail: msg('build.unreadable'), fix: 'chooseFolder' }
  if (prot.gap === 'notActive') return { tone: 'warn', word: msg('footer.needsAttention'), detail: msg('state.detailNotActive', { count: prot.count }) }
  if (prot.gap === 'start' && prot.start) {
    const [tone, word] = prot.filesComplete ? (['warn', 'footer.needsAttention'] as const) : (['danger', 'footer.notProtected'] as const)
    return { tone, word: msg(word), detail: msg(START_KEYS[prot.start]) }
  }
  if (prot.gap === 'launch') return { tone: 'neutral', word: msg('footer.installed'), detail: null }
  if (prot.level === 'none' && prot.text?.key === 'state.notGameDir') {
    return { tone: 'warn', word: msg('footer.notGameDir'), detail: prot.text, fix: 'chooseFolder' }
  }
  if (prot.unproven) return { tone: 'neutral', word: msg('footer.installed'), detail: msg('state.detailUnproven') }
  if (prot.level === 'full') return { tone: 'ok', word: msg('footer.protected'), detail: null }
  if (prot.level === 'none') return { tone: 'neutral', word: msg('footer.notInstalled'), detail: prot.text ?? null }
  if (prot.action === 'browse' || prot.action === 'none') return { tone: 'danger', word: msg('footer.notProtected'), detail: prot.text ?? null }
  if (prot.text?.key === 'protection.stale') return { tone: 'warn', word: msg('footer.needsAttention'), detail: msg('state.detailStale') }
  return { tone: 'warn', word: msg('footer.needsAttention'), detail: prot.text ?? null }
}

export const SESSION_KEYS: Readonly<Record<Exclude<LastSession['kind'], 'checked'>, MessageKey>> = Object.freeze({
  no_log: 'session.noLog',
  no_checklist: 'session.noChecklist',
  unknown_format: 'session.unknownFormat',
})
