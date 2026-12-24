// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

type FocusMove = {
  currentTarget?: { ownerDocument?: { hasFocus?: () => boolean } | null, contains?: (node: Node) => boolean } | null
  relatedTarget?: EventTarget | null
}

/** Trimming mid-entry would turn 'correct horse ' + Show + 'battery' into 'correct horsebattery'. */
export function focusLeft(event: FocusMove | null | undefined): boolean {
  const control = event?.currentTarget
  const doc = control?.ownerDocument
  if (typeof doc?.hasFocus === 'function' && !doc.hasFocus()) return false
  const next = event?.relatedTarget
  return !(next && typeof control?.contains === 'function' && control.contains(next as Node))
}
