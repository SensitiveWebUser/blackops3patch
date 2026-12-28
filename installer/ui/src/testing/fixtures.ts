// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { AppInfo, InstallState, PatchConfig, Prefs } from '../lib/ipc'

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
  proxy_backup: 'dsound.dll.bak',
  crash_log: 'crash.log',
  installer_log: 'blackops3patch-installer-error.log',
  os: 'windows',
  elevated: false,
}

export const PREFS: Required<Prefs> = { locale: null, theme: null, checkupdatesonlaunch: null, autolaunchgame: null, lastseentag: null }

export const ANSWERED: Required<Prefs> = { ...PREFS, checkupdatesonlaunch: false }

export const CFG: PatchConfig = {
  playername: 'Bob',
  networkpassword: '',
  isfriendsonly: true,
  autoinstallmods: false,
  debuglog: false,
  privacymode: false,
  allowdedicatedservers: true,
  allowincomingvoice: false,
}

const NOTHING: InstallState = {
  dsound_installed: false,
  patch_installed: false,
  conf_exists: false,
  is_game_dir: false,
  foreign_dsound: false,
  game_build: null,
  patch_matches_payload: null,
  dsound_matches_payload: null,
}

const SUPPORTED_BUILD = { time_date_stamp: 0x6a7b6355, size_of_image: 0x1d75bc00, entry_point: 0, supported: true }

export const READY: InstallState = { ...NOTHING, is_game_dir: true, dsound_installed: true, patch_installed: true, conf_exists: true, game_build: SUPPORTED_BUILD }

const UNSUPPORTED_BUILD = { time_date_stamp: 0x11111111, size_of_image: 0x22222000, entry_point: 0x00333333, supported: false }

export const STATES = {
  noFolder: { ...NOTHING },
  notGameDir: { ...NOTHING },
  notInstalled: { ...NOTHING, is_game_dir: true },
  wrongFolder: { ...NOTHING, dsound_installed: true, patch_installed: true, conf_exists: true },
  foreign: { ...NOTHING, is_game_dir: true, foreign_dsound: true, patch_installed: true, conf_exists: true },
  proxyOnly: { ...NOTHING, is_game_dir: true, dsound_installed: true, conf_exists: true },
  patchOnly: { ...NOTHING, is_game_dir: true, patch_installed: true, conf_exists: true },
  unsupported: { ...READY, game_build: UNSUPPORTED_BUILD },
  unreadable: { ...READY, game_build: null },
  full: { ...READY },
  fullNoConf: { ...READY, conf_exists: false },
} satisfies Record<string, InstallState>
