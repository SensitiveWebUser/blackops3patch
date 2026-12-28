// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
export const SITE = 'https://sensitivewebuser.github.io/blackops3patch/'
export const REPO = 'https://github.com/SensitiveWebUser/blackops3patch'
export const RELEASES = `${REPO}/releases`
export const LATEST_API = 'https://api.github.com/repos/SensitiveWebUser/blackops3patch/releases/latest'
export const doc = (path: string) => `${REPO}/blob/main/${path}`

export const GAME_VERSION = 'September 2026 version'
export const GAME_BUILD = 'Steam build 24784313'

const latest = (file: string) => `${RELEASES}/latest/download/${file}`
export const WINDOWS_FILE = latest('BlackOps3Patch.exe')
export const LINUX_FILE = latest('BlackOps3Patch')
export const SUMS_FILE = latest('SHA256SUMS')
