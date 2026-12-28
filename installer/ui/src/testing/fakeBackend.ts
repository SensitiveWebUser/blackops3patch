// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import * as ipc from '../lib/ipc'
import { CFG, INFO, PREFS, READY } from './fixtures'
import en from '../i18n/en'

const LABS_NAME = 'labs.name.'
const BETA_IDS = Object.keys(en)
  .filter((k) => k.startsWith(LABS_NAME))
  .map((k) => k.slice(LABS_NAME.length))
const BETA_COUNTS: Partial<Record<string, ipc.BetaCounts>> = { 'CFG-017': 'none', 'STEAM-035': 'records', 'STEAM-037': 'records', 'STEAM-040': 'records' }
const ENFORCED_BETAS = ['NET-057']

export type Args = Record<string, any>
export type Handler = (args: any) => unknown
export type DeepPartial<T> = T extends object ? { [K in keyof T]?: DeepPartial<T[K]> } : T
type Transport = (cmd: string, args?: unknown) => Promise<unknown>

export type FakeOptions = {
  state?: ipc.InstallState
  cfg?: ipc.PatchConfig
  info?: ipc.AppInfo
  located?: string | null
  launchOption?: string | null
  modAnswers?: ipc.ModAnswer[]
  modAnswersModified?: number | null
  candidates?: string[]
  picked?: string | null
  prefs?: ipc.Prefs
  overrides?: Record<string, Handler>
  confirms?: boolean[]
  lastSession?: DeepPartial<ipc.LastSessionReport>
  crashLog?: ipc.CrashLogReport
  plugins?: boolean
}

const installed: { transport: Transport; restore: () => void }[] = []
const dispatch = (cmd: string, args?: unknown) => installed.at(-1)!.transport(cmd, args)

export function restoreFakeBackends() {
  while (installed.length) installed.at(-1)!.restore()
}

export function fakeBackend({
  state = READY,
  cfg = CFG,
  info = INFO,
  located = '/game',
  launchOption = null,
  modAnswers = [],
  modAnswersModified = null,
  candidates = undefined,
  picked = null,
  prefs = PREFS,
  overrides = {},
  confirms = [],
  lastSession = { session: { kind: 'no_log' }, beta_activity: [], activity_counted: true, launch_option_confirmed: false, last_start: { outcome: 'active', secs: 1 } },
  crashLog = { entries: [], more: false },
  plugins = false,
}: FakeOptions = {}) {
  const calls: { cmd: string; args: Args }[] = []
  const saves: { dir: string; cfg: ipc.PatchConfig }[] = []
  const prefSaves: ipc.Prefs[] = []
  const handlers: Record<string, Handler> = { ...overrides }
  const answers = [...confirms]
  let lastConfirm: string | null = null
  let lastConfirmOptions: unknown = null

  const defaults: Record<string, Handler> = {
    locate_games: () => candidates ?? (located ? [located] : []),
    steam_starts: () => false,
    app_info: () => info,
    load_config: () => ({ ...cfg }),
    install_state: () => state,
    linux_launch_option: () => launchOption,
    list_mod_answers: () => ({ entries: modAnswers, modified_secs: modAnswersModified }),
    last_session: () => lastSession,
    crash_log: () => crashLog,
    save_config: () => null,
    load_prefs: () => ({ ...prefs }),
    save_prefs: () => null,
    open_release_page: () => null,
    open_target: () => null,
    read_log_tail: () => 'log line\n',
    beta_states: () =>
      BETA_IDS.map((id) => ({ id, mode: ENFORCED_BETAS.includes(id) ? 'enforce' : 'observe', from: 'default', locked: false, counts: BETA_COUNTS[id] ?? 'blocks' })),
    set_beta_choice: () => true,
    startup_args: () => ({ dir: null, resume: null, wait_pid: null, refused: null }),
  }

  const transport = async (cmd: string, payload?: unknown) => {
    const args = payload as Args
    calls.push({ cmd, args })
    if (cmd === 'save_config') saves.push({ dir: args.dir, cfg: args.cfg })
    if (cmd === 'save_prefs') prefSaves.push(args.prefs)
    const handler = handlers[cmd] ?? defaults[cmd] ?? (plugins && cmd.startsWith('plugin:') ? () => null : null)
    if (!handler) throw new Error(`unexpected command ${cmd}`)
    return handler(args)
  }

  const titles: string[] = []
  const closeHandlers = new Set<() => Promise<void>>()
  const focusHandlers = new Set<(focused: boolean) => unknown>()
  const windowApi = {
    setTitle: async (title: string) => {
      titles.push(title)
    },
    onClose: async (before: () => Promise<void>) => {
      closeHandlers.add(before)
      return () => {
        closeHandlers.delete(before)
      }
    },
    onFocus: async (changed: (focused: boolean) => unknown) => {
      focusHandlers.add(changed)
      return () => {
        focusHandlers.delete(changed)
      }
    },
  }

  const dialog = {
    confirm: async (text: string, options?: unknown) => {
      lastConfirm = text
      lastConfirmOptions = options
      if (!answers.length) throw new Error(`unexpected confirm: ${text}`)
      return answers.shift()!
    },
    open: async () => picked,
  }

  const previousDialog = ipc.setDialogApi(dialog as ipc.DialogApi)
  const previousWindow = ipc.setWindowApi(windowApi)

  const backend = {
    transport,
    calls,
    saves,
    prefSaves,
    titles,
    closeListeners: () => closeHandlers.size,
    closeWindow: async () => {
      await Promise.all([...closeHandlers].map((before) => before()))
    },
    focusListeners: () => focusHandlers.size,
    focusWindow: (...changes: boolean[]) => {
      for (const f of changes) for (const changed of focusHandlers) changed(f)
    },
    callsOf: (cmd: string) => calls.filter((c) => c.cmd === cmd).map((c) => c.args),
    on: (cmd: string, fn: Handler) => {
      handlers[cmd] = fn
    },
    confirmAnswers: (...bools: boolean[]) => {
      answers.push(...bools)
    },
    lastConfirmText: () => lastConfirm,
    lastConfirmOptions: () => lastConfirmOptions,
    restore: () => {
      const at = installed.indexOf(backend)
      if (at < 0) return
      while (installed.length > at + 1) installed.at(-1)!.restore()
      installed.splice(at, 1)
      if (installed.length) mockIPC(dispatch)
      else clearMocks()
      ipc.setDialogApi(previousDialog)
      ipc.setWindowApi(previousWindow)
    },
  }
  installed.push(backend)
  mockIPC(dispatch)
  return backend
}
