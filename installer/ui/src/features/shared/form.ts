// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { ReactNode } from 'react'
import type { EditOptions } from '../../app/useSettings'
import type { PatchConfig } from '../../lib/ipc'
import type { Limits } from './useByteCap'

export interface SettingsForm {
  cfg: PatchConfig
  edit: (patch: PatchConfig, options?: EditOptions) => void
  trimField: (key: keyof PatchConfig) => void
  limits: Limits | null
  off: boolean
  unsaved: boolean
  note: ReactNode
}
