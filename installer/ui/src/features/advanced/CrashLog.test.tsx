// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../../i18n/en'
import { formatDate } from '../../i18n'
import CrashLog from './CrashLog'
import { crashEntry } from '../../testing/fixtures'
import { within } from '../../testing/render'
import { useDom, text, nth } from '../../testing/dom'

const { mount, user } = useDom()
const openOlder = (host: HTMLElement) => user.click(within(host).getByRole('button', { name: /older crash/ }))

const NOW = Date.UTC(2026, 10, 25, 15, 0, 0)

test('a sentence for an empty log', () => {
  expect(text(mount(<CrashLog report={{ entries: [], more: false }} />))).toBe(en['crash.none'])
})

test('a crash shows its code, name, module and culprit, in the order core sent', async () => {
  const report = {
    more: false,
    entries: [
      crashEntry({
        time_secs: NOW / 1000 - 3600,
        version: '1.2.4',
        code: 'C0000005',
        exception: 'access violation',
        module: 'BlackOps3.exe+0x1234567',
        culprit: 'injected.dll+0xabc',
      }),
      crashEntry({ time_secs: NOW / 1000 - 86400 * 3, code: 'C00000FD', module: 'unknown at 0x7ff0', culprit: 'none found' }),
      crashEntry({ code: 'C0000005', culprit: 'unknown, not every module could be checked' }),
    ],
  }
  const host = mount(<CrashLog report={report} />)
  await openOlder(host)
  const items = [...host.querySelectorAll<HTMLElement>('li.crash-entry')].map((li) => li.textContent)
  expect(items).toHaveLength(3)
  expect(items[0]).toContain('Crash C0000005')
  expect(items[0]).toContain('access violation')
  expect(items[0]).toContain(formatDate(NOW - 3600_000))
  expect(items[0]).toContain('patch 1.2.4')
  expect(items[0]).toContain('BlackOps3.exe+0x1234567')
  expect(items[0]).toContain('injected.dll+0xabc')
  expect(items[1]).toContain(formatDate(NOW - 3 * 86400_000))
  expect(items[1]).toContain(en['crash.culpritNone'])
  expect(items[1]).not.toContain('none found')
  expect(items[2]).toContain(en['crash.culpritUnchecked'])
  const values = nth(host.querySelectorAll<HTMLElement>('li.crash-entry'), 1).querySelectorAll('dd')
  expect(nth(values, 0).style.fontFamily).toBe('var(--mantine-font-family-monospace)')
  expect(nth(values, 1).style.fontFamily).toBe('')
})

test('the newest crash and five older ones are listed, and the rest are said to be left out', async () => {
  const host = mount(<CrashLog report={{ more: false, entries: Array.from({ length: 8 }, () => crashEntry({ code: 'C0000005' })) }} />)
  expect(within(host).getByRole('button', { name: /older crash/ }).textContent).toBe('5 older crashes')
  await openOlder(host)
  expect(host.querySelectorAll('li.crash-entry')).toHaveLength(6)
  expect(text(host)).toContain('Showing the newest 6.')
})

test('script errors, panics and old entries without a time or culprit', async () => {
  const report = {
    more: true,
    entries: [
      crashEntry({ time_secs: NOW / 1000, script: 'Client', script_message: 'Invalid opcode' }),
      crashEntry({ script: 'Server' }),
      crashEntry({ panic: 'src/x.rs:42: boom' }),
      crashEntry({ module: 'BlackOps3.exe+0x10' }),
    ],
  }
  const host = mount(<CrashLog report={report} />)
  await openOlder(host)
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
