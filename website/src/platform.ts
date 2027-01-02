// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
export type Platform = 'windows' | 'deck' | 'linux'

const PLATFORMS: readonly Platform[] = ['windows', 'deck', 'linux']

export const startingWith = (first: Platform): Platform[] => [first, ...PLATFORMS.filter((platform) => platform !== first)]

/** Windows for any system it does not know. */
export const platformOf = (userAgent: string): Platform => {
  if (!/Linux|X11/.test(userAgent) || /Android|CrOS/.test(userAgent)) return 'windows'
  return /SteamOS|Steam Deck/i.test(userAgent) ? 'deck' : 'linux'
}

/** False on phones, tablets, Macs and Chromebooks. */
export const canInstall = (userAgent: string) => !/Android|iPhone|iPad|Macintosh|CrOS/.test(userAgent)
