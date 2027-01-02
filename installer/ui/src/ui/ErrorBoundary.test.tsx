// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../i18n/en'
import ErrorBoundary from './ErrorBoundary'
import { within } from '../testing/render'
import { useDom, recordClipboard } from '../testing/dom'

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

test('the crash pane does not claim that nothing was changed', () => {
  expect(en['crash.body']).not.toMatch(/nothing/i)
  expect(en['crash.body']).toContain('already installed or saved is kept')
})

test('the crash pane puts its actions after the report', () => {
  const host = mount(
    <ErrorBoundary>
      <Boom />
    </ErrorBoundary>,
  )
  const report = within(host).getByRole('region').querySelector<HTMLElement>('pre')!
  const retry = within(host).getByRole('button', { name: en['action.retry'] })
  expect(report.compareDocumentPosition(retry) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('the report holds the message and the component stack, and Copy details copies it', async () => {
  const Culprit = () => {
    throw Object.assign(new Error('a distinctive message'), { stack: undefined })
  }
  const written = recordClipboard()
  const host = mount(
    <ErrorBoundary>
      <Culprit />
    </ErrorBoundary>,
  )
  const report = within(host).getByRole('region').querySelector('pre')!.textContent
  expect(report).toMatch(/^a distinctive message\n\nat Culprit\b/)
  await user.click(within(host).getByRole('button', { name: en['crash.copy'] }))
  expect(written).toEqual([report])
})

test.each([
  ['a distinctive message', 'Culprit@app.js:1:2', 'a distinctive message\nCulprit@app.js:1:2'],
  ['x', 'x@app.js:1:2', 'x\nx@app.js:1:2'],
  ['x', 'TypeError: x\n    at Culprit (app.js:1:2)', 'TypeError: x\n    at Culprit (app.js:1:2)'],
])('the report says the message %p once with the stack %p', (message, stack, said) => {
  const Culprit = () => {
    throw Object.assign(new Error(message), { stack })
  }
  const host = mount(
    <ErrorBoundary>
      <Culprit />
    </ErrorBoundary>,
  )
  expect(within(host).getByRole('region').querySelector('pre')!.textContent.split('\n\n')[0]).toBe(said)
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
