// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { ERROR_CODES } from '../lib/ipc'
import { availableLocales } from './index'
import { THEMES } from '../mantine/theme'
import { PRIMARY_LABEL, SETUP_STEPS, SESSION_KEYS, START_KEYS, PATCH_FILES } from '../domain/installState'
import { TAB_IDS } from '../app/tabs'
import en from './en'

export const DYNAMIC_KEYS: readonly string[] = [
  ...Object.values(PRIMARY_LABEL),
  ...TAB_IDS.map((id) => 'tab.' + id),
  ...SETUP_STEPS.map((id) => 'setup.step.' + id),
  ...THEMES.map((v) => 'theme.' + v),
  ...availableLocales().map((tag) => 'locale.name.' + tag),
  ...ERROR_CODES.map((c) => 'error.' + c),
  ...Object.keys(en).filter((k) => /^(labs\.(name|tip|group)|failed)\./.test(k)),
  ...Object.values(SESSION_KEYS),
  ...Object.values(START_KEYS),
  ...Object.values(PATCH_FILES).map((b) => b.key),
]
