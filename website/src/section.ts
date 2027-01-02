// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

/** Scrolls to the section in the address, but not after a reload or Back. */
export function showSection() {
  const [visit] = performance.getEntriesByType('navigation') as PerformanceNavigationTiming[]
  if (visit?.type === 'reload' || visit?.type === 'back_forward') return
  if (location.hash) document.getElementById(location.hash.slice(1))?.scrollIntoView()
}
