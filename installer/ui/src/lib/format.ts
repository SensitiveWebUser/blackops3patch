// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { GameBuild } from './ipc'

function hex32(n: number) {
  return `0x${(Number(n) >>> 0).toString(16).toUpperCase().padStart(8, '0')}`
}

export function formatBuildReport(build: GameBuild | null | undefined): string | null {
  if (!build) return null
  return [
    `TimeDateStamp: ${hex32(build.time_date_stamp)}`,
    `SizeOfImage:   ${hex32(build.size_of_image)}`,
    `EntryPoint:    ${hex32(build.entry_point)}`,
  ].join('\n')
}
