// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { within } from '../../testing/render'
import { useDom, expectAbsent, openTab } from '../../testing/dom'
import { STATES } from '../../testing/fixtures'
import { t } from '../../i18n'

const { mountApp, settle, user } = useDom({ fakeTimers: true })

test('two installs found: a picker, and choosing one adopts it', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, candidates: ['/a/BO3', '/b/BO3'] })
  await openTab(user, host, 'advanced')
  expect(
    within(host)
      .getAllByRole<HTMLInputElement>('radio')
      .map((r) => r.value),
  ).toEqual(['/a/BO3', '/b/BO3'])
  expect(within(host).getByRole<HTMLInputElement>('radio', { name: '/a/BO3' }).checked).toBe(true)
  await user.click(within(host).getByRole('radio', { name: '/b/BO3' }))
  await settle()
  expect(fake.callsOf('install_state').at(-1)).toEqual({ dir: '/b/BO3' })
  expect(within(host).getByRole<HTMLInputElement>('radio', { name: '/b/BO3' }).checked).toBe(true)
  expect(host.textContent).toContain('Found 2 installs')
  expect(within(host).getByRole('radiogroup', { name: t('folder.choose') })).toBeTruthy()
  expect(fake.saves).toHaveLength(0)
})

test('one install: no picker', async () => {
  const { host } = await mountApp({ state: STATES.full, candidates: ['/a/BO3'] })
  await openTab(user, host, 'advanced')
  expectAbsent(within(host).queryByRole('radio'))
  expect(host.textContent).not.toContain('Found 1 install')
})

test('no install found: no picker and no folder', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, candidates: [] })
  await openTab(user, host, 'advanced')
  expectAbsent(within(host).queryByRole('radiogroup'))
  expect(fake.callsOf('install_state')).toEqual([])
})
