// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { GameBuild } from './ipc'

export const hex8 = (n: number) => (n >>> 0).toString(16).toUpperCase().padStart(8, '0')

export const formatBuildReport = (build: GameBuild) =>
  [`TimeDateStamp: 0x${hex8(build.time_date_stamp)}`, `SizeOfImage:   0x${hex8(build.size_of_image)}`, `EntryPoint:    0x${hex8(build.entry_point)}`].join('\n')
