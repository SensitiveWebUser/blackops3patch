// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test } from 'node:test'
import assert from 'node:assert/strict'

import { focusLeft } from './focus'

const node = (name: string) => name as unknown as EventTarget

function control(inside: string[], windowFocused = true) {
  return {
    ownerDocument: { hasFocus: () => windowFocused },
    contains: (n: unknown) => n === 'self' || inside.includes(n as string),
  }
}

test('focus moving somewhere else in the window is leaving', () => {
  assert.equal(focusLeft({ currentTarget: control(['show']), relatedTarget: node('other') }), true)
})

test('focus going nowhere focusable (a click on the page background) is leaving', () => {
  assert.equal(focusLeft({ currentTarget: control([]), relatedTarget: null }), true)
})

test('focus moving to an element inside the same control is not leaving', () => {
  assert.equal(focusLeft({ currentTarget: control(['show']), relatedTarget: node('show') }), false)
})

test('the window losing focus is not leaving, wherever relatedTarget points', () => {
  assert.equal(focusLeft({ currentTarget: control([], false), relatedTarget: null }), false)
  assert.equal(focusLeft({ currentTarget: control([], false), relatedTarget: node('other') }), false)
})

test('a control with no document or contains (a detached node) falls back to leaving', () => {
  assert.equal(focusLeft({ currentTarget: {}, relatedTarget: node('other') }), true)
  assert.equal(focusLeft({}), true)
})
