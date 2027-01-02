// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act, StrictMode, useState } from 'react'
import { render } from '@testing-library/react'
import { MantineProvider } from '@mantine/core'
import ErrorBoundary from './ErrorBoundary'
import Notices, { NOTIFY_MS } from './Notices'
import en from '../i18n/en'
import { msg, t } from '../i18n'
import { providerProps } from '../mantine/theme'
import { useNotices, type Notice, type Notify, type Tone } from '../app/useNotices'
import { screen, within } from '../testing/render'
import { useDom, text } from '../testing/dom'

const { mount, advance, settle, user } = useDom({ fakeTimers: true })

const notice = (id: number, tone: Tone, key: Parameters<typeof msg>[0]): Notice => ({ id, topic: key, tone, text: [msg(key)] })
const ok = notice(1, 'success', 'install.succeeded')
const warned = notice(2, 'warn', 'uninstall.foreignDsoundLeft')
const failed: Notice = { ...notice(3, 'error', 'prefs.saveFailed'), error: 'DISK_FULL' }
const alerts = (host: HTMLElement) => within(host).queryAllByRole('alert')

test('one notice shows at a time, the newest first, and closing it reports its id and shows the one before', async () => {
  const dismissed: number[] = []
  const host = mount(<Notices notices={[warned, failed]} onDismiss={(id) => dismissed.push(id)} />)
  await settle()
  expect(alerts(host).map(text)).toEqual([t('prefs.saveFailed', { reason: en['error.DISK_FULL'] })])
  await user.click(within(host).getByRole('button', { name: en['notice.dismiss'] }))
  await advance(1000)
  expect(dismissed).toEqual([3])
  expect(alerts(host).map(text)).toEqual([en['uninstall.foreignDsoundLeft']])
})

test.each([
  ['success', ok, [1]],
  ['warn', warned, []],
  ['error', failed, []],
] as const)('only a success closes itself: %s', async (_, shown, closed) => {
  const dismissed: number[] = []
  const host = mount(<Notices notices={[shown]} onDismiss={(id) => dismissed.push(id)} />)
  await settle()
  expect(alerts(host)).toHaveLength(1)
  await advance(NOTIFY_MS - 1)
  expect(dismissed).toEqual([])
  await advance(60_000)
  expect(dismissed).toEqual([...closed])
})

test('closing the focused notice hands focus to the open tab', async () => {
  const host = mount(
    <div>
      <button role="tab" aria-selected="true">
        Basic
      </button>
      <Notices notices={[failed]} onDismiss={() => {}} />
    </div>,
  )
  await settle()
  await user.click(within(host).getByRole('button', { name: en['notice.dismiss'] }))
  expect(document.activeElement?.textContent).toBe('Basic')
})

test("in setup, with no tabs, closing it hands focus to the open step's heading", async () => {
  const host = mount(
    <div>
      <ol>
        <li>
          <h2 tabIndex={-1}>Folder</h2>
        </li>
        <li aria-current="step">
          <h2 tabIndex={-1}>Settings</h2>
        </li>
      </ol>
      <Notices notices={[failed]} onDismiss={() => {}} />
    </div>,
  )
  await settle()
  await user.click(within(host).getByRole('button', { name: en['notice.dismiss'] }))
  expect(document.activeElement?.textContent).toBe('Settings')
})

test('a newer notice takes the place of a focused one, which comes back after it', async () => {
  let notify: Notify = () => {}
  function Harness() {
    const all = useNotices()
    notify = all.notify
    return (
      <>
        <button role="tab" aria-selected="true">
          Basic
        </button>
        <Notices notices={all.notices} onDismiss={all.dismiss} />
      </>
    )
  }
  const host = mount(<Harness />)
  const said = t('prefs.saveFailed', { reason: en['error.DISK_FULL'] })
  await act(async () => notify('error', msg('prefs.saveFailed'), { topic: 'prefs.save', error: 'DISK_FULL' }))
  await settle()
  await act(async () => within(host).getByRole('button', { name: en['notice.dismiss'] }).focus())
  await act(async () => notify('success', msg('install.succeeded'), { topic: 'install' }))
  await advance(1000)
  expect(alerts(host).map(text)).toEqual([en['install.succeeded']])
  expect(document.activeElement?.textContent).toBe('Basic')
  await advance(NOTIFY_MS)
  await advance(1000)
  expect(alerts(host).map(text)).toEqual([said])
})

test('after a crash and a retry the old notices are gone, and a new one with a reused id shows', async () => {
  let notify: Notify = () => {}
  let crash = () => {}
  function Harness() {
    const all = useNotices()
    const [crashed, setCrashed] = useState(false)
    notify = all.notify
    crash = () => setCrashed(true)
    if (crashed) throw new Error('boom')
    return <Notices notices={all.notices} onDismiss={all.dismiss} />
  }
  const host = mount(
    <ErrorBoundary>
      <Harness />
    </ErrorBoundary>,
  )
  await act(async () => notify('warn', msg('uninstall.foreignDsoundLeft'), { topic: 'install' }))
  await settle()
  expect(alerts(host)).toHaveLength(1)
  await act(async () => crash())
  await settle()
  await user.click(within(host).getByRole('button', { name: en['action.retry'] }))
  await settle()
  expect(alerts(host)).toHaveLength(0)
  await act(async () => notify('warn', msg('install.olderBackup'), { topic: 'install' }))
  await advance(5000)
  expect(alerts(host).map(text)).toEqual([en['install.olderBackup']])
})

test('in StrictMode, and outside the test theme, a notice present at mount shows once and in place', async () => {
  const { container } = render(
    <StrictMode>
      <MantineProvider {...providerProps}>
        <Notices notices={[failed]} onDismiss={() => {}} />
      </MantineProvider>
    </StrictMode>,
  )
  await settle()
  expect(screen.queryAllByRole('alert')).toHaveLength(1)
  expect(container.contains(screen.getByRole('alert'))).toBe(true)
})
