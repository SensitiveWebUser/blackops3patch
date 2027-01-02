// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import LastSession from './LastSession'
import type { LastSessionReport, StartOutcome } from '../../lib/ipc'
import { checkedReport } from '../../testing/fixtures'
import { within } from '../../testing/render'
import { useDom, text } from '../../testing/dom'

const { mount, user } = useDom()

const NOW = Date.UTC(2026, 10, 23, 15, 0, 0)

const checked = (session: Parameters<typeof checkedReport>[0], extra: Partial<LastSessionReport> = {}) =>
  checkedReport(session, { log_modified_secs: NOW / 1000 - 3600, installed_secs: NOW / 1000 - 7200, ...extra })

test('all active: one sentence with the count from the log', () => {
  const host = mount(<LastSession report={checked({ counted: 22 })} />)
  expect(text(host)).toContain('All 22 protections were active last session')
})

test('some not active: names them, reason verbatim in a tip', async () => {
  const host = mount(<LastSession report={checked({ counted: 20, not_active_count: 1, not_active: [{ id: 'STEAM-020', reason: 'hook hkX not installed' }] })} />)
  expect(text(host)).toContain('1 of 20 protections was not active last session')
  expect(text(host)).toContain('STEAM-020')
  await user.hover(within(host).getByRole('button', { name: 'More about STEAM-020' }))
  expect(text(host)).toContain('hook hkX not installed')
})

test('the count comes from the verdict, even when the log lost the rows', () => {
  const host = mount(<LastSession report={checked({ counted: 9, not_active_count: 2, rows_missing: true, not_active: [] })} />)
  expect(text(host)).toContain('2 of 9 protections were not active last session')
})

test('rows missing says so', () => {
  const host = mount(<LastSession report={checked({ counted: 9, rows_missing: true, not_active: [] })} />)
  expect(text(host)).toContain('Some details are missing from the log.')
})

test('a checklist that does not confirm says why', () => {
  let host = mount(<LastSession report={checked({ counted: 3 }, { launch_option_confirmed: false, log_modified_secs: NOW / 1000 - 7200, installed_secs: NOW / 1000 - 3600 })} />)
  expect(text(host)).toContain('The last session ran before this install; play once to confirm.')
  host = mount(
    <LastSession report={checked({ counted: 3 }, { launch_option_confirmed: false, log_modified_secs: NOW / 1000 - 40 * 86_400, installed_secs: NOW / 1000 - 50 * 86_400 })} />,
  )
  expect(text(host)).toContain('That was too long ago to confirm that the patch still loads; play once.')
  expect(text(host)).not.toContain('before this install')
  host = mount(<LastSession report={checked({ counted: 3 })} />)
  expect(text(host)).not.toContain('play once')
})

test('without our dsound.dll in place nothing is said about confirming an install', () => {
  const host = mount(<LastSession report={checked({ counted: 3 }, { launch_option_confirmed: false, installed_secs: null })} />)
  expect(text(host)).toContain('All 3 protections were active last session')
  expect(text(host)).not.toContain('before this install')
  expect(text(host)).not.toContain('play once')
})

test('no log / no checklist / unknown format: one sentence each', () => {
  for (const [kind, want] of [
    ['no_log', 'Play once to confirm'],
    ['no_checklist', 'no startup checklist'],
    ['unknown_format', 'different version'],
  ] as const) {
    const host = mount(<LastSession report={{ session: { kind, version: 0 }, launch_option_confirmed: false } as unknown as LastSessionReport} />)
    expect(text(host)).toContain(want)
  }
})

test('a newer start is shown instead of the checklist of an older session', () => {
  const start = (outcome: StartOutcome) => ({ last_start: { outcome, secs: NOW / 1000 - 600 } })
  let host = mount(<LastSession report={checked({ counted: 22, not_active_count: 0 }, start('hooking_failed'))} />)
  expect(text(host)).toContain('The last game start was not protected: the patch could not start.')
  expect(text(host)).not.toContain('were active last session')
  host = mount(<LastSession report={checked({ counted: 22 }, start('degraded'))} />)
  expect(text(host)).toContain('says which ones and why')
  host = mount(<LastSession report={checked({ counted: 22, not_active_count: 0 }, { ...start('active'), log_modified_secs: NOW / 1000 - 60 })} />)
  expect(text(host)).toContain('All 22 protections were active last session')
})
