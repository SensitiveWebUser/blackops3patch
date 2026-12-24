// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
export type Platform = 'windows' | 'deck' | 'linux'

/** Phones and unknown systems get Windows, which most players use. */
export const platformOf = (userAgent: string): Platform =>
  /Linux|X11/.test(userAgent) && !/Android|CrOS/.test(userAgent) ? 'linux' : 'windows'
