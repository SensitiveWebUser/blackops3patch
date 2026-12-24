// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../i18n/en'
import ErrorBoundary from './ErrorBoundary'
import { within } from '../testing/render'
import { useDom } from '../testing/dom'

const { mount } = useDom()
const Boom = () => { throw new Error('x') }

test('the crash pane is a region named by its h2', () => {
  const host = mount(<ErrorBoundary><Boom /></ErrorBoundary>)
  const region = within(host).getByRole('region', { name: en['crash.title'] })
  expect(within(region).getByRole('heading', { level: 2 }).textContent).toBe(en['crash.title'])
})

test('the crash pane puts its actions after the report', () => {
  const host = mount(<ErrorBoundary><Boom /></ErrorBoundary>)
  const report = within(host).getByRole('region').querySelector<HTMLElement>('pre')!
  const retry = within(host).getByRole('button', { name: en['crash.retry'] })
  expect(report.compareDocumentPosition(retry) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})
