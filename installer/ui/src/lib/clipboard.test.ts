// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test } from 'node:test'
import assert from 'node:assert/strict'

import { copyText } from './clipboard'

type FakeTextarea = {
  value: string
  style: Record<string, string>
  attributes: Record<string, string>
  setAttribute(k: string, v: string): void
  select(): void
  setSelectionRange(): void
  remove(): void
}

function fakeDocument({ execResult = true, throwOnSelect = false } = {}) {
  const appended: FakeTextarea[] = []
  const button = { focus: () => void (doc.activeElement = button) }
  const doc = {
    button,
    activeElement: button as unknown,
    copied: null as string | null,
    lastElement: null as FakeTextarea | null,
    selected: null as FakeTextarea | null,
    createElement() {
      const el: FakeTextarea = {
        value: '',
        style: {},
        attributes: {},
        setAttribute(k, v) {
          this.attributes[k] = v
        },
        select() {
          if (throwOnSelect) throw new Error('no selection')
          doc.selected = el
          doc.activeElement = el
        },
        setSelectionRange() {},
        remove() {
          appended.splice(appended.indexOf(el), 1)
          if (doc.activeElement === el) doc.activeElement = doc.body
        },
      }
      doc.lastElement = el
      return el
    },
    body: {
      appendChild(el: FakeTextarea) {
        appended.push(el)
      },
    },
    execCommand(command: string) {
      if (command !== 'copy' || !doc.selected || !appended.includes(doc.selected)) return false
      doc.copied = doc.selected.value
      return execResult
    },
    get appended() {
      return appended
    },
  }
  return doc as unknown as typeof doc & Document
}

test('the async Clipboard API is used when it works', async () => {
  const written: string[] = []
  const clipboard = {
    writeText: async (t: string) => {
      written.push(t)
    },
  }
  const doc = fakeDocument()
  assert.equal(await copyText('hunter2', { clipboard, doc }), true)
  assert.deepEqual(written, ['hunter2'])
  assert.equal(doc.copied, null, 'the textarea fallback must not also run')
})

test('a rejected Clipboard API falls back to the textarea, not to failure', async () => {
  const clipboard = {
    writeText: async () => {
      throw new Error('NotAllowedError')
    },
  }
  const doc = fakeDocument()
  assert.equal(await copyText('hunter2', { clipboard, doc }), true)
  assert.equal(doc.copied, 'hunter2')
})

test('a missing Clipboard API goes straight to the textarea', async () => {
  const doc = fakeDocument()
  assert.equal(await copyText('WINEDLLOVERRIDES="dsound=n,b" %command%', { clipboard: null, doc }), true)
  assert.equal(doc.copied, 'WINEDLLOVERRIDES="dsound=n,b" %command%')
})

test('the scratch textarea is always removed, even when the copy fails', async () => {
  const doc = fakeDocument({ execResult: false })
  assert.equal(await copyText('x', { clipboard: null, doc }), false)
  assert.equal(doc.appended.length, 0)

  const throwing = fakeDocument({ throwOnSelect: true })
  assert.equal(await copyText('x', { clipboard: null, doc: throwing }), false)
  assert.equal(throwing.appended.length, 0)
})

test('the fallback gives the focus back, whether the copy works or not', async () => {
  for (const execResult of [true, false]) {
    const doc = fakeDocument({ execResult })
    await copyText('x', { clipboard: null, doc })
    assert.equal(doc.activeElement, doc.button)
  }
})

test('the scratch textarea is rendered, not hidden', async () => {
  const doc = fakeDocument()
  await copyText('x', { clipboard: null, doc })
  const el = doc.lastElement!
  assert.notEqual(el.style.display, 'none')
  assert.equal(el.style.position, 'fixed')
  assert.equal(el.style.opacity, '0')
  assert.equal(el.attributes.readonly, '')
})

test('no clipboard and no document reports failure instead of throwing', async () => {
  assert.equal(await copyText('x', { clipboard: null, doc: null }), false)
})
