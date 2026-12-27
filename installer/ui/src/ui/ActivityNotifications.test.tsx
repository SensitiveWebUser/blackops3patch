// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act, StrictMode, useState } from 'react'
import { render as rtlRender } from '@testing-library/react'
import { MantineProvider } from '@mantine/core'
import ActivityNotifications, { NARROW_QUERY, NOTIFY_MS, TOP_QUERY } from './ActivityNotifications'
import ErrorBoundary from './ErrorBoundary'
import StatusLog from './StatusLog'
import en from '../i18n/en'
import { providerProps } from '../mantine/theme'
import { useActivityLog, type Log, type Toast } from '../app/useActivityLog'
import { screen, within } from '../testing/render'
import { useDom, expectAbsent } from '../testing/dom'

const { mount, advance, settle, user } = useDom({ fakeTimers: true })

const ok: Toast = { id: 2, entry: { id: 2, at: 0, tone: 'success', text: 'Installed.' }, repeat: 1 }
const failed: Toast = { id: 3, entry: { id: 3, at: 0, tone: 'error', text: 'Install failed: denied' }, repeat: 1 }
const none = () => {}

const alerts = (host: HTMLElement) => within(host).queryAllByRole('alert')
const alertWith = (host: HTMLElement, text: string) => alerts(host).find((el) => el.textContent?.includes(text))!

test('one alert per toast; its close button is Dismiss and reports the id', async () => {
  const dismissed: number[] = []
  const host = mount(<ActivityNotifications toasts={[ok, failed]} onDismiss={(id) => dismissed.push(id)} onShowLog={none} />)
  await settle()
  expect(alerts(host).length).toBe(2)
  await user.click(within(alertWith(host, 'Install failed')).getByRole('button', { name: en['toast.dismiss'] }))
  expect(dismissed).toEqual([3])
})

test('closing the focused notification hands focus to the open tab', async () => {
  const host = mount(
    <div>
      <button role="tab" aria-selected="true">
        Home
      </button>
      <ActivityNotifications toasts={[failed]} onDismiss={none} onShowLog={none} />
    </div>,
  )
  await settle()
  const dismiss = within(alertWith(host, 'Install failed')).getByRole('button', { name: en['toast.dismiss'] })
  await act(async () => {
    dismiss.focus()
  })
  await user.click(dismiss)
  expect(document.activeElement?.getAttribute('role')).toBe('tab')
})

test("in setup, with no tabs, closing it hands focus to the open step's heading", async () => {
  const host = mount(
    <div>
      <ol>
        <li>
          <h2 tabIndex={-1}>Folder</h2>
        </li>
        <li aria-current="step">
          <h2 tabIndex={-1}>Online</h2>
        </li>
      </ol>
      <ActivityNotifications toasts={[failed]} onDismiss={none} onShowLog={none} />
    </div>,
  )
  await settle()
  const dismiss = within(alertWith(host, 'Install failed')).getByRole('button', { name: en['toast.dismiss'] })
  await act(async () => {
    dismiss.focus()
  })
  await user.click(dismiss)
  expect(document.activeElement?.textContent).toBe('Online')
})

test('an error offers Details, which calls onShowLog and dismisses itself; a success does not', async () => {
  const shown: number[] = []
  const dismissed: number[] = []
  const host = mount(<ActivityNotifications toasts={[ok, failed]} onDismiss={(id) => dismissed.push(id)} onShowLog={() => shown.push(1)} />)
  await settle()
  expectAbsent(within(alertWith(host, 'Installed.')).queryByRole('button', { name: en['toast.showLog'] }))
  await user.click(within(alertWith(host, 'Install failed')).getByRole('button', { name: en['toast.showLog'] }))
  expect(shown).toEqual([1])
  expect(dismissed).toEqual([3])
})

test('Details leaves focus where onShowLog put it, not on the open tab', async () => {
  const host = mount(
    <div>
      <button role="tab" aria-selected="true">
        Home
      </button>
      <button>Log</button>
      <ActivityNotifications toasts={[failed]} onDismiss={none} onShowLog={() => screen.getByRole('button', { name: 'Log' }).focus()} />
    </div>,
  )
  await settle()
  const details = within(alertWith(host, 'Install failed')).getByRole('button', { name: en['toast.showLog'] })
  await act(async () => {
    details.focus()
  })
  await user.click(details)
  expect(document.activeElement?.textContent).toBe('Log')
})

test('a repeat updates the count in place; a dropped toast is hidden', async () => {
  let set: (t: Toast[]) => void = none
  function Harness() {
    const [toasts, s] = useState([failed])
    set = s
    return <ActivityNotifications toasts={toasts} onDismiss={none} onShowLog={none} />
  }
  const host = mount(<Harness />)
  await settle()
  expect(alertWith(host, 'Install failed').textContent).not.toContain('×')
  await act(async () => set([{ ...failed, repeat: 3 }]))
  expect(alerts(host).length).toBe(1)
  expect(alertWith(host, 'Install failed').textContent).toContain('×3')
  await act(async () => set([]))
  await advance(1000)
  expect(alerts(host).length).toBe(0)
})

test('after a crash and a retry the old notifications are gone, and a new error with a reused id shows', async () => {
  let log: Log = none
  let crash = none
  function Harness() {
    const activity = useActivityLog()
    const [crashed, setCrashed] = useState(false)
    log = activity.log
    crash = () => setCrashed(true)
    if (crashed) throw new Error('boom')
    return <ActivityNotifications toasts={activity.toasts} onDismiss={activity.dismiss} onShowLog={none} />
  }
  const host = mount(
    <ErrorBoundary>
      <Harness />
    </ErrorBoundary>,
  )
  await act(async () => log('old failure', { tone: 'error' }))
  await settle()
  expect(alertWith(host, 'old failure')).toBeTruthy()
  await act(async () => crash())
  await settle()
  await user.click(within(host).getByRole('button', { name: en['crash.retry'] }))
  await settle()
  expect(alerts(host)).toHaveLength(0)
  await act(async () => log('NEW failure', { tone: 'error' }))
  await advance(5000)
  expect(alerts(host).map((el) => el.querySelector('.notify-text')?.textContent)).toEqual(['NEW failure'])
})

test('a toast present at mount is shown in StrictMode', async () => {
  rtlRender(
    <StrictMode>
      <MantineProvider {...providerProps}>
        <ActivityNotifications toasts={[failed]} onDismiss={none} onShowLog={none} />
      </MantineProvider>
    </StrictMode>,
  )
  await settle()
  expect(screen.queryAllByRole('alert')).toHaveLength(1)
})

test('a success closes itself after NOTIFY_MS and reports it; an error stays', async () => {
  const dismissed: number[] = []
  const host = mount(<ActivityNotifications toasts={[ok, failed]} onDismiss={(id) => dismissed.push(id)} onShowLog={none} />)
  await settle()
  await advance(NOTIFY_MS - 1)
  expect(dismissed).toEqual([])
  await advance(1)
  expect(dismissed).toEqual([2])
  await advance(60_000)
  expect(dismissed).toEqual([2])
  expect(alertWith(host, 'Install failed')).toBeTruthy()
})

test('outside the test env, notifications render in a portal at the end of body', async () => {
  const { container } = rtlRender(
    <MantineProvider {...providerProps}>
      <ActivityNotifications toasts={[failed]} onDismiss={none} onShowLog={none} />
    </MantineProvider>,
  )
  await settle()
  const alert = screen.getByRole('alert')
  expect(container.contains(alert)).toBe(false)
  expect(container.compareDocumentPosition(alert) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('a small window shows one notification at a time, including ones already up', async () => {
  const win = window as unknown as { happyDOM: { setViewport: (v: { width: number; height: number }) => void } }
  const [width, height] = [window.innerWidth, window.innerHeight]
  const resize = (w: number, h: number) =>
    act(async () => {
      win.happyDOM.setViewport({ width: w, height: h })
    })
  try {
    await resize(1100, 760)
    const host = mount(<ActivityNotifications toasts={[ok, failed]} onDismiss={none} onShowLog={none} />)
    await settle()
    expect(alerts(host).length).toBe(2)
    await resize(420, 400)
    expect(window.matchMedia(NARROW_QUERY).matches).toBe(true)
    await advance(1000)
    expect(alerts(host).length).toBe(1)
    await resize(1100, 760)
    await advance(1000)
    expect(alerts(host).length).toBe(2)
  } finally {
    win.happyDOM.setViewport({ width, height })
  }
})

test('the smallest window moves notifications, including ones already up, under the tab bar', async () => {
  const win = window as unknown as { happyDOM: { setViewport: (v: { width: number; height: number }) => void } }
  const [width, height] = [window.innerWidth, window.innerHeight]
  const resize = (w: number, h: number) =>
    act(async () => {
      win.happyDOM.setViewport({ width: w, height: h })
    })
  const where = (host: HTMLElement) => alerts(host)[0]?.closest('[data-position]')?.getAttribute('data-position')
  try {
    await resize(600, 600)
    const host = mount(<ActivityNotifications toasts={[failed]} onDismiss={none} onShowLog={none} />)
    await settle()
    expect(where(host)).toBe('bottom-right')
    await resize(420, 400)
    expect(window.matchMedia(TOP_QUERY).matches).toBe(true)
    await advance(1000)
    expect(where(host)).toBe('top-center')
    expect(alerts(host).length).toBe(1)
  } finally {
    await resize(width, height)
  }
})

test('a toast held back by the one-at-a-time limit is announced by the log instead', async () => {
  const win = window as unknown as { happyDOM: { setViewport: (v: { width: number; height: number }) => void } }
  const [width, height] = [window.innerWidth, window.innerHeight]
  const second: Toast = { id: 4, entry: { id: 4, at: 0, tone: 'error', text: 'Launch failed: no steam' }, repeat: 1 }
  let set: (t: Toast[]) => void = none
  function Harness() {
    const [toasts, s] = useState([failed])
    set = s
    return (
      <>
        <StatusLog entries={toasts.map((toast) => toast.entry)} />
        <ActivityNotifications toasts={toasts} onDismiss={none} onShowLog={none} />
      </>
    )
  }
  try {
    await act(async () => {
      win.happyDOM.setViewport({ width: 420, height: 400 })
    })
    const host = mount(<Harness />)
    await settle()
    const live = host.querySelector('[aria-live="polite"]')!
    expect(alerts(host).length).toBe(1)
    expect(live.textContent).toBe('')
    await act(async () => set([failed, second]))
    await settle()
    expect(alerts(host).map((el) => el.textContent)).toEqual([expect.stringContaining('Install failed')])
    expect(live.textContent).toBe('Launch failed: no steam')
  } finally {
    win.happyDOM.setViewport({ width, height })
  }
})
