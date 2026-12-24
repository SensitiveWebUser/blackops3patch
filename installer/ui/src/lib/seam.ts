// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export function seam<T>(fallback: T) {
  let current = fallback
  return {
    get: (): T => current,
    set: (value: T | null | undefined): T => {
      const previous = current
      current = value || fallback
      return previous
    },
  }
}
