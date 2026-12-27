// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../i18n/en'
import ErrorBoundary from './ErrorBoundary'
import { setClipboardWriter } from '../lib/clipboard'
import { within } from '../testing/render'
import { useDom } from '../testing/dom'

const { mount, user } = useDom()
const Boom = () => {
  throw new Error('x')
}

test('the crash pane is a region named by its h2', () => {
  const host = mount(
    <ErrorBoundary>
      <Boom />
    </ErrorBoundary>,
  )
  const region = within(host).getByRole('region', { name: en['crash.title'] })
  expect(within(region).getByRole('heading', { level: 2 }).textContent).toBe(en['crash.title'])
})

test('the crash pane puts its actions after the report', () => {
  const host = mount(
    <ErrorBoundary>
      <Boom />
    </ErrorBoundary>,
  )
  const report = within(host).getByRole('region').querySelector<HTMLElement>('pre')!
  const retry = within(host).getByRole('button', { name: en['crash.retry'] })
  expect(report.compareDocumentPosition(retry) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('the report holds the message and the component stack, and Copy details copies it', async () => {
  const Culprit = () => {
    throw Object.assign(new Error('a distinctive message'), { stack: undefined })
  }
  const written: string[] = []
  setClipboardWriter({
    writeText: async (v) => {
      written.push(v)
    },
  })
  try {
    const host = mount(
      <ErrorBoundary>
        <Culprit />
      </ErrorBoundary>,
    )
    const report = within(host).getByRole('region').querySelector('pre')!.textContent
    expect(report).toMatch(/^a distinctive message\n\nat Culprit\b/)
    await user.click(within(host).getByRole('button', { name: en['crash.copy'] }))
    expect(written).toEqual([report])
  } finally {
    setClipboardWriter(null)
  }
})

test.each([[null], [''], [0], [false]])('a thrown %p still shows the crash pane', (value) => {
  const Falsy = () => {
    throw value
  }
  const host = mount(
    <ErrorBoundary>
      <Falsy />
    </ErrorBoundary>,
  )
  within(host).getByRole('heading', { name: en['crash.title'] })
})
