// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { DEFAULT_CONFIG, NO_STATE } from '../domain/confDefaults'
import type { LoadedPrefs } from '../app/usePrefs'
import type { SettingsForm } from '../features/shared/form'
import type { AppInfo, CrashEntry, InstallState, LastSession, LastSessionReport, PatchConfig } from '../lib/ipc'

export const INFO: AppInfo = {
  version: '0.0.1',
  commit: '0123456789ab',
  update_repo: null,
  license: 'AGPL-3.0-or-later',
  source_url: 'https://example.invalid/src',
  playername_max: 15,
  password_max: 1023,
  default_playername: 'Unknown Soldier',
  patch_dll: 'blackops3patch.dll',
  proxy_dll: 'dsound.dll',
  data_dir: 'blackops3patch',
  trace_log: 'blackops3patch.log',
  proxy_backup: 'dsound.dll.before-blackops3patch',
  crash_log: 'crash.log',
  installer_log: 'blackops3patch-installer-error.log',
  os: 'windows',
  elevated: false,
}

export const PREFS: LoadedPrefs = { locale: null, theme: null, checkupdatesonlaunch: null, autolaunchgame: null }

export const ANSWERED: LoadedPrefs = { ...PREFS, checkupdatesonlaunch: false }

export const AUTO_LAUNCH: LoadedPrefs = { ...ANSWERED, autolaunchgame: true }

export const LAUNCH_OPTION = 'WINEDLLOVERRIDES="dsound=n,b" %command%'

export const CFG: PatchConfig = { ...DEFAULT_CONFIG, playername: 'Bob' }

/** A confirmed last session: 20 protections counted, all active. */
export const checkedReport = (session: Partial<Extract<LastSession, { kind: 'checked' }>> = {}, extra: Partial<LastSessionReport> = {}): LastSessionReport => ({
  session: { kind: 'checked', counted: 20, not_active_count: 0, not_active: [], rows_missing: false, ...session },
  log_modified_secs: null,
  installed_secs: null,
  launch_option_confirmed: true,
  last_start: null,
  ...extra,
})

export const crashEntry = (fields: Partial<CrashEntry>): CrashEntry => ({
  time_secs: null,
  version: null,
  code: null,
  exception: null,
  module: null,
  culprit: null,
  script: null,
  script_message: null,
  panic: null,
  ...fields,
})

export const formOf = (over: Partial<SettingsForm> = {}): SettingsForm => ({
  cfg: CFG,
  edit: () => {},
  trimField: () => {},
  limits: null,
  off: false,
  unsaved: false,
  note: null,
  ...over,
})

const SUPPORTED_BUILD = { time_date_stamp: 0x6a7b6355, size_of_image: 0x1d75bc00, entry_point: 0, supported: true }

export const READY: InstallState = { ...NO_STATE, is_game_dir: true, dsound_installed: true, patch_installed: true, conf_exists: true, game_build: SUPPORTED_BUILD }

const UNSUPPORTED_BUILD = { time_date_stamp: 0x11111111, size_of_image: 0x22222000, entry_point: 0x00333333, supported: false }

export const STATES = {
  noFolder: { ...NO_STATE },
  notGameDir: { ...NO_STATE },
  notInstalled: { ...NO_STATE, is_game_dir: true },
  wrongFolder: { ...NO_STATE, dsound_installed: true, patch_installed: true, conf_exists: true },
  foreign: { ...NO_STATE, is_game_dir: true, foreign_dsound: true, patch_installed: true, conf_exists: true },
  proxyOnly: { ...NO_STATE, is_game_dir: true, dsound_installed: true, conf_exists: true },
  patchOnly: { ...NO_STATE, is_game_dir: true, patch_installed: true, conf_exists: true },
  unsupported: { ...READY, game_build: UNSUPPORTED_BUILD },
  unreadable: { ...READY, game_build: null },
  full: { ...READY },
  fullNoConf: { ...READY, conf_exists: false },
} satisfies Record<string, InstallState>
