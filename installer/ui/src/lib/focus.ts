// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

type FocusMove = {
  currentTarget?: { ownerDocument?: { hasFocus?: () => boolean } | null; contains?: (node: Node) => boolean } | null
  relatedTarget?: EventTarget | null
}

/** False when only the window lost focus, or the focus stayed inside the control. */
export function focusLeft(event: FocusMove | null | undefined): boolean {
  const control = event?.currentTarget
  const doc = control?.ownerDocument
  if (typeof doc?.hasFocus === 'function' && !doc.hasFocus()) return false
  const next = event?.relatedTarget
  return !(next && typeof control?.contains === 'function' && control.contains(next as Node))
}

const HOME = '[role="tab"][aria-selected="true"], [aria-current="step"] h2[tabindex]'

/** Moves focus to the heading of the panel or step `from` is in, else to the open tab or step. Never to a control. */
export function refocus(from?: Element | null) {
  const heading = from?.closest('.setup-step, section')?.querySelector<HTMLElement>('h2[tabindex]')
  ;(heading ?? document.querySelector<HTMLElement>(HOME))?.focus()
}

export const focusIsLost = () => document.activeElement === null || document.activeElement === document.body
