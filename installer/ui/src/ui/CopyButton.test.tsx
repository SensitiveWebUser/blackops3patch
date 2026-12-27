// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import CopyButton from './CopyButton'
import { setClipboardWriter } from '../lib/clipboard'
import en from '../i18n/en'
import { within } from '../testing/render'
import { useDom, text } from '../testing/dom'

const { mount, advance, settle, user } = useDom({ fakeTimers: true })

const copyButton = (host: HTMLElement) => within(host).getByRole('button', { name: en['action.copy'] })
const expectShows = (host: HTMLElement, key: 'action.copied' | 'action.copyFailed') => within(host).getByRole('button', { name: en[key] })

afterEach(() => setClipboardWriter(null))

test('CopyButton shows the failure state when onCopy resolves false', async () => {
  const host = mount(<CopyButton value="x" onCopy={async () => false} />)
  await user.click(copyButton(host))
  await settle()
  expectShows(host, 'action.copyFailed')
})

test('CopyButton shows Copied when onCopy resolves true, and hands it the value', async () => {
  let seen: string | undefined
  const host = mount(
    <CopyButton
      value="abc"
      onCopy={async (v) => {
        seen = v
        return true
      }}
    />,
  )
  await user.click(copyButton(host))
  await settle()
  expect(seen).toBe('abc')
  expectShows(host, 'action.copied')
})

test('CopyButton treats an onCopy that returns nothing as a failure, not a success', async () => {
  const host = mount(<CopyButton value="x" onCopy={async () => {}} />)
  await user.click(copyButton(host))
  await settle()
  expectShows(host, 'action.copyFailed')
})

test('CopyButton shows failure when onCopy throws, instead of an unhandled rejection', async () => {
  const host = mount(
    <CopyButton
      value="x"
      onCopy={async () => {
        throw new Error('no')
      }}
    />,
  )
  await user.click(copyButton(host))
  await settle()
  expectShows(host, 'action.copyFailed')
})

test('CopyButton without onCopy copies itself and reports the result', async () => {
  const written: string[] = []
  setClipboardWriter({
    writeText: async (v: string) => {
      written.push(v)
    },
  })
  const host = mount(<CopyButton value="launch-opt" />)
  await user.click(copyButton(host))
  await settle()
  expect(written).toEqual(['launch-opt'])
  expectShows(host, 'action.copied')
})

test('CopyButton returns to Copy 1.2 s after the last click', async () => {
  const host = mount(<CopyButton value="x" onCopy={async () => true} />)
  await user.click(copyButton(host))
  await advance(1000)
  await user.click(expectShows(host, 'action.copied'))
  await advance(1000)
  expectShows(host, 'action.copied')
  await advance(200)
  copyButton(host)
})

test('CopyButton shows a specific idle label and carries an aria-label when given one', () => {
  const host = mount(<CopyButton value="x" label="Copy diagnostics" ariaLabel="Copy diagnostics report" />)
  expect(text(within(host).getByRole('button', { name: 'Copy diagnostics report' }))).toBe('Copy diagnostics')
  expect(copyButton(mount(<CopyButton value="x" />)).hasAttribute('aria-label')).toBe(false)
})
