// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export const TAB_IDS = ['basic', 'advanced', 'labs'] as const
export type TabId = (typeof TAB_IDS)[number]
