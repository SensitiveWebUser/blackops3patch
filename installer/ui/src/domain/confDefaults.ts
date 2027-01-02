// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { InstallState, PatchConfig } from '../lib/ipc'

export const NO_STATE: InstallState = {
  dsound_installed: false,
  patch_installed: false,
  conf_exists: false,
  conf_hidden_from_owner: false,
  is_game_dir: false,
  foreign_dsound: false,
  game_build: null,
  patch_matches_payload: null,
  dsound_matches_payload: null,
}

export const DEFAULT_CONFIG: Required<PatchConfig> = {
  playername: '',
  networkpassword: '',
  isfriendsonly: true,
  autoinstallmods: false,
  debuglog: false,
  privacymode: false,
  allowdedicatedservers: true,
  allowincomingvoice: false,
}
