// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { confirm, open } from '@tauri-apps/plugin-dialog'
import { exit } from '@tauri-apps/plugin-process'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { commands, type ErrorCode } from '../gen/bindings.ts'
import { t } from '../i18n'
import { seam } from './seam'
import type { UpdateErrorCode } from './updates'

export type * from '../gen/bindings.ts'
export { writeText as clipboardWriteText, writeSecret as clipboardWriteSecret } from '@tauri-apps/plugin-clipboard-manager'

export const {
  locateGames,
  steamStarts,
  appInfo,
  licenceTexts,
  loadConfig,
  saveConfig,
  install,
  uninstall,
  launchGame,
  openTarget,
  readLogTail,
  linuxLaunchOption,
  elevate,
  startupArgs,
  installState,
  listModAnswers,
  lastSession,
  crashLog,
  clearModAnswer,
  clearModAnswers,
  betaStates,
  setBetaChoice,
  loadPrefs,
  savePrefs,
  openReleasePage,
} = commands

export const NEEDS_ELEVATION = 'NEEDS_ELEVATION' satisfies ErrorCode
export const NOT_A_GAME_DIR = 'NOT_A_GAME_DIR' satisfies ErrorCode

type CodeOf<T> = T extends `${infer C}:${string}` ? C : T
type Code = CodeOf<ErrorCode> | UpdateErrorCode | 'SAVE_UNFINISHED' | 'UNKNOWN' | 'UNEXPECTED'

const KNOWN_CODES = {
  GAME_IS_RUNNING: 1,
  NEEDS_ELEVATION: 1,
  ACCESS_DENIED: 1,
  EMBEDDED_PAYLOAD_MISSING: 1,
  EMBEDDED_PAYLOAD_INVALID: 1,
  PAYLOAD_UNREADABLE: 1,
  NOT_FOUND: 1,
  ALREADY_EXISTS: 1,
  DISK_FULL: 1,
  READ_ONLY_FILESYSTEM: 1,
  INVALID_HASH: 1,
  LAUNCH_FAILED: 1,
  GAME_VERSION_UNSUPPORTED: 1,
  GAME_VERSION_UNREADABLE: 1,
  PREFS_DIR_UNAVAILABLE: 1,
  NOT_A_GAME_DIR: 1,
  LINKED_GAME_DIR: 1,
  LINKED_FILE: 1,
  RELEASE_NOT_CONFIGURED: 1,
  BAD_TAG: 1,
  OPEN_FAILED: 1,
  NOT_A_LOG: 1,
  LOG_MISSING: 1,
  RUNS_ELEVATED: 1,
  IO_OTHER: 1,
  UPDATE_TIMEOUT: 1,
  UPDATE_NETWORK: 1,
  UPDATE_HTTP: 1,
  UPDATE_RATE_LIMITED: 1,
  UPDATE_MALFORMED: 1,
  SAVE_UNFINISHED: 1,
  UNKNOWN: 1,
  UNEXPECTED: 1,
} satisfies Record<Code, 1>
export const ERROR_CODES = Object.keys(KNOWN_CODES) as Code[]
const isCode = (s: unknown): s is Code => typeof s === 'string' && Object.hasOwn(KNOWN_CODES, s)

export const isSentinel = (err: unknown, sentinel: ErrorCode) => err === sentinel

export function errorCode(err: unknown): { code: Code; detail: string | null } {
  if (typeof err === 'string') {
    const at = err.indexOf(':')
    const code = at < 0 ? err : err.slice(0, at)
    if (isCode(code)) return { code, detail: at < 0 ? null : err.slice(at + 1) }
    return { code: 'UNKNOWN', detail: err }
  }
  if (err && typeof err === 'object') {
    const e = err as { code?: unknown; status?: unknown; message?: unknown }
    if (isCode(e.code)) return { code: e.code, detail: e.status == null ? null : String(e.status) }
    if (typeof e.message === 'string') return { code: 'UNEXPECTED', detail: e.message }
  }
  return { code: 'UNKNOWN', detail: String(err) }
}

export function errorText(err: unknown): string {
  const { code, detail } = errorCode(err)
  const missing = detail === null || detail === ''
  const text = t(`error.${code}`, { detail: missing ? null : detail })
  return missing && text.includes('{detail}') ? t('error.UNKNOWN', { detail: code }) : text
}

export const CULPRIT_NONE = 'none found'
export const CULPRIT_UNCHECKED = 'unknown, not every module could be checked'
export const SCRIPT_CLIENT = 'Client'

const dialog = seam({ confirm, open })
export const setDialogApi = dialog.set
export type DialogApi = NonNullable<Parameters<typeof setDialogApi>[0]>

export async function pickFolder(title: string) {
  const picked = await dialog.get().open({ directory: true, title })
  return typeof picked === 'string' ? picked : null
}

type ConfirmLabels = { title?: string; okLabel?: string }

export const confirmUser = (text: string, { title, okLabel }: ConfirmLabels = {}) =>
  dialog.get().confirm(text, {
    ...(title !== undefined && { title }),
    kind: 'warning',
    okLabel: okLabel ?? t('action.ok'),
    cancelLabel: t('action.cancel'),
  })

const windowApi = seam({
  setTitle: async (title: string) => getCurrentWindow().setTitle(title),
  onClose: async (before: () => Promise<void>) => getCurrentWindow().onCloseRequested(before),
  onFocus: async (changed: (focused: boolean) => unknown) =>
    getCurrentWindow().onFocusChanged(({ payload }) => {
      changed(payload)
    }),
})
export const setWindowApi = windowApi.set

export const setWindowTitle = (title: string) => windowApi.get().setTitle(title)
export const onWindowFocus = (changed: (focused: boolean) => unknown) => windowApi.get().onFocus(changed)
export const exitApp = () => exit(0)

export const CLOSE_WAIT_MS = 3500

/** Ends when `work` does, or after `CLOSE_WAIT_MS`. Never fails. */
const letFinish = (work: () => Promise<unknown>) =>
  Promise.race([
    Promise.resolve()
      .then(work)
      .then(
        () => {},
        () => {},
      ),
    new Promise<void>((resolve) => {
      setTimeout(resolve, CLOSE_WAIT_MS)
    }),
  ])

export const beforeWindowClose = (work: () => Promise<unknown>) => windowApi.get().onClose(() => letFinish(work))
export const exitAppAfter = (work: () => Promise<unknown>) => letFinish(work).then(exitApp)
