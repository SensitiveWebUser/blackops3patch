// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { Busy } from '../../app/useInstaller'

export const busyProps = (busy: Busy | null | undefined, name: Busy) => ({ loading: busy === name, disabled: busy != null && busy !== name })
