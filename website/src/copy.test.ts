// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { afterEach, expect, test } from 'bun:test'
import { copyWithSelection } from './copy'

class FakeElement {
  value = ''
  className = ''
  constructor(private page: FakeDocument) {}
  setAttribute() {}
  focus() {
    this.page.activeElement = this
  }
  select() {
    this.focus()
  }
  remove() {
    if (this.page.activeElement === this) this.page.activeElement = this.page.body
  }
}

class FakeDocument {
  body = Object.assign(new FakeElement(this), { append() {} })
  activeElement: FakeElement = this.body
  copied: string | null = null
  constructor(private allowed: boolean) {}
  createElement() {
    return new FakeElement(this)
  }
  execCommand() {
    if (!this.allowed) throw new Error('refused')
    this.copied = this.activeElement.value
    return true
  }
}

function pageWithFocusOnAButton(allowed: boolean) {
  const page = new FakeDocument(allowed)
  const button = page.createElement()
  button.focus()
  Object.assign(globalThis, { document: page, HTMLElement: FakeElement })
  return { page, button }
}

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'document')
  Reflect.deleteProperty(globalThis, 'HTMLElement')
})

test('the copy fallback copies the text and gives the focus back', () => {
  const { page, button } = pageWithFocusOnAButton(true)
  expect(copyWithSelection('some text')).toBe(true)
  expect(page.copied).toBe('some text')
  expect(page.activeElement).toBe(button)
})

test('a refused copy also gives the focus back', () => {
  const { page, button } = pageWithFocusOnAButton(false)
  expect(copyWithSelection('some text')).toBe(false)
  expect(page.activeElement).toBe(button)
})
