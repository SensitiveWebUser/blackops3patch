// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import LastSession from './LastSession'
import type { LastSession as Session, LastSessionReport, StartOutcome } from '../../lib/ipc'
import { within } from '../../testing/render'
import { useDom, text } from '../../testing/dom'

const { mount, user } = useDom()

const NOW = Date.UTC(2026, 10, 23, 15, 0, 0)

const checked = (s: Partial<Extract<Session, { kind: 'checked' }>>, extra: Partial<LastSessionReport> = {}) =>
  ({
    session: { kind: 'checked', at: '2026-11-23 14:02:11', off: 0, not_active: [], online_refused: false, rows_missing: false, ...s },
    log_modified_secs: NOW / 1000 - 3600,
    installed_secs: NOW / 1000 - 7200,
    launch_option_confirmed: true,
    ...extra,
  }) as LastSessionReport

test('all active: one sentence with the count from the log', () => {
  const host = mount(<LastSession report={checked({ counted: 22, off: 2 })} now={NOW} />)
  expect(text(host)).toContain('All 22 protections were active last session')
  expect(text(host)).toContain('Last session: 1 hour ago')
})

test('some not active: names them, reason verbatim in a tip', async () => {
  const host = mount(<LastSession report={checked({ counted: 20, not_active_count: 1, not_active: [{ id: 'STEAM-020', reason: 'hook hkX not installed' }] })} now={NOW} />)
  expect(text(host)).toContain('1 of 20 protections was not active last session')
  expect(text(host)).toContain('STEAM-020')
  await user.hover(within(host).getByRole('button', { name: 'More about STEAM-020' }))
  expect(text(host)).toContain('hook hkX not installed')
})

test('the count comes from the verdict, even when the log lost the rows', () => {
  const host = mount(<LastSession report={checked({ counted: 9, not_active_count: 2, rows_missing: true, not_active: [] })} now={NOW} />)
  expect(text(host)).toContain('2 of 9 protections were not active last session')
})

test('rows missing says so', () => {
  const host = mount(<LastSession report={checked({ counted: 9, rows_missing: true, not_active: [] })} now={NOW} />)
  expect(text(host)).toContain('Some details are missing from the log.')
})

test('a checklist that does not confirm says why', () => {
  let host = mount(
    <LastSession report={checked({ counted: 3 }, { launch_option_confirmed: false, log_modified_secs: NOW / 1000 - 7200, installed_secs: NOW / 1000 - 3600 })} now={NOW} />,
  )
  expect(text(host)).toContain('The last session ran before this install; play once to confirm.')
  host = mount(
    <LastSession
      report={checked({ counted: 3 }, { launch_option_confirmed: false, log_modified_secs: NOW / 1000 - 40 * 86_400, installed_secs: NOW / 1000 - 50 * 86_400 })}
      now={NOW}
    />,
  )
  expect(text(host)).toContain('Last session: 40 days ago')
  expect(text(host)).toContain('That was too long ago to confirm the launch option; play once.')
  expect(text(host)).not.toContain('before this install')
  host = mount(<LastSession report={checked({ counted: 3 })} now={NOW} />)
  expect(text(host)).not.toContain('play once')
})

test('no log / no checklist / unknown format: one sentence each', () => {
  for (const [kind, want] of [
    ['no_log', 'Play once to confirm'],
    ['no_checklist', 'no startup checklist'],
    ['unknown_format', 'different version'],
  ] as const) {
    const host = mount(<LastSession report={{ session: { kind, version: 0 }, launch_option_confirmed: false } as unknown as LastSessionReport} now={NOW} />)
    expect(text(host)).toContain(want)
  }
})

test('a newer start is shown instead of the checklist of an older session', () => {
  const start = (outcome: StartOutcome) => ({ last_start: { outcome, secs: NOW / 1000 - 600 } })
  let host = mount(<LastSession report={checked({ counted: 22, not_active_count: 0 }, start('hooking_failed'))} now={NOW} />)
  expect(text(host)).toContain('The last game start was not protected: the patch could not start.')
  expect(text(host)).toContain('Last start: 10 minutes ago')
  expect(text(host)).not.toContain('were active last session')
  host = mount(<LastSession report={checked({ counted: 22 }, start('degraded'))} now={NOW} />)
  expect(text(host)).toContain('says which ones and why')
  host = mount(<LastSession report={checked({ counted: 22, not_active_count: 0 }, { ...start('active'), log_modified_secs: NOW / 1000 - 60 })} now={NOW} />)
  expect(text(host)).toContain('All 22 protections were active last session')
})

test('nothing until core has answered', () => {
  const host = mount(<LastSession report={null} now={NOW} />)
  expect(text(host)).toBe('')
})
