// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export type ClipboardWriter = { writeText(t: string): Promise<void> }

/** Must run inside the user-gesture handler itself, not after an `await`. */
export async function copyText(
  text: unknown,
  deps: { clipboard?: ClipboardWriter | null, doc?: Document | null } = {},
): Promise<boolean> {
  const {
    clipboard = pluginWriter ?? globalThis.navigator?.clipboard,
    doc = globalThis.document,
  } = deps

  const value = typeof text === 'string' ? text : String(text ?? '')

  if (clipboard && typeof clipboard.writeText === 'function') {
    try {
      await clipboard.writeText(value)
      return true
    } catch {
    }
  }

  return legacyCopy(value, doc)
}

function legacyCopy(value: string, doc: Document | null | undefined): boolean {
  if (!doc || typeof doc.execCommand !== 'function' || !doc.body) return false

  const field = doc.createElement('textarea')
  field.value = value
  field.setAttribute('readonly', '')
  field.style.position = 'fixed'
  field.style.top = '0'
  field.style.left = '0'
  field.style.width = '1px'
  field.style.height = '1px'
  field.style.padding = '0'
  field.style.border = 'none'
  field.style.opacity = '0'
  field.style.pointerEvents = 'none'

  doc.body.appendChild(field)
  try {
    field.select()
    field.setSelectionRange(0, value.length)
    return doc.execCommand('copy') === true
  } catch {
    return false
  } finally {
    field.remove()
  }
}

let pluginWriter: ClipboardWriter | null = null

export function setClipboardWriter(writer: ClipboardWriter | null) {
  pluginWriter = writer
}
