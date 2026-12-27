// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../../i18n/en'
import CrashLog from './CrashLog'
import type { CrashEntry } from '../../lib/ipc'
import { within } from '../../testing/render'
import { useDom, text, nth } from '../../testing/dom'

const { mount } = useDom()

const NOW = Date.UTC(2026, 10, 25, 15, 0, 0)
const entry = (fields: Partial<CrashEntry>): CrashEntry => ({
  time_secs: null,
  version: null,
  code: null,
  exception: null,
  module: null,
  culprit: null,
  script: null,
  script_message: null,
  panic: null,
  fired: null,
  ...fields,
})

test('nothing before an answer; a sentence for an empty log', () => {
  expect(text(mount(<CrashLog report={null} />))).toBe('')
  expect(text(mount(<CrashLog report={{ entries: [], more: false }} />))).toBe(en['crash.none'])
})

test('a crash shows its code, name, module and culprit, in the order core sent', () => {
  const report = {
    more: false,
    entries: [
      entry({ time_secs: NOW / 1000 - 3600, version: '1.2.4', code: 'C0000005', exception: 'access violation', module: 'BlackOps3.exe+0x1234567', culprit: 'injected.dll+0xabc' }),
      entry({ time_secs: NOW / 1000 - 86400 * 3, code: 'C00000FD', module: 'unknown at 0x7ff0', culprit: 'none found' }),
    ],
  }
  const host = mount(<CrashLog report={report} now={NOW} />)
  const items = [...host.querySelectorAll<HTMLElement>('li.crash-entry')].map((li) => li.textContent)
  expect(items).toHaveLength(2)
  expect(within(host).getByRole('list', { name: en['diag.crashes'] }).tabIndex).toBe(0)
  expect(items[0]).toContain('Crash C0000005')
  expect(items[0]).toContain('access violation')
  expect(items[0]).toContain('1 hour ago')
  expect(items[0]).toContain('patch 1.2.4')
  expect(items[0]).toContain('BlackOps3.exe+0x1234567')
  expect(items[0]).toContain('injected.dll+0xabc')
  expect(items[1]).toContain('3 days ago')
  expect(items[1]).toContain(en['crash.culpritNone'])
  expect(items[1]).not.toContain('none found')
  const values = nth(host.querySelectorAll<HTMLElement>('li.crash-entry'), 1).querySelectorAll('dd')
  expect(nth(values, 0).style.fontFamily).toBe('var(--mantine-font-family-monospace)')
  expect(nth(values, 1).style.fontFamily).toBe('')
})

test('script errors, panics and old entries without a time or culprit', () => {
  const report = {
    more: true,
    entries: [
      entry({ time_secs: NOW / 1000, script: 'Client', script_message: 'Invalid opcode' }),
      entry({ script: 'Server' }),
      entry({ panic: 'src/x.rs:42: boom' }),
      entry({ module: 'BlackOps3.exe+0x10' }),
    ],
  }
  const host = mount(<CrashLog report={report} now={NOW} />)
  const items = [...host.querySelectorAll<HTMLElement>('li.crash-entry')].map((li) => li.textContent)
  expect(items[0]).toContain(en['crash.scriptClient'])
  expect(items[0]).toContain('Invalid opcode')
  expect(items[1]).toContain(en['crash.scriptServer'])
  expect(items[1]).toContain(en['crash.timeUnknown'])
  expect(items[2]).toContain(en['crash.panic'])
  expect(items[2]).toContain('src/x.rs:42: boom')
  expect(items[3]).toContain(en['crash.unknown'])
  expect(items[3]).not.toContain(en['crash.culprit'])
  expect(text(host)).toContain('Showing the newest 4.')
})
