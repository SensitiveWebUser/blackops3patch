// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import { act, createRef, useState } from 'react'
import type { Dispatch, SetStateAction } from 'react'
import StatusLog from './StatusLog'
import type { Entry as ActivityEntry, Tone } from '../app/useActivityLog'
import en from '../i18n/en'
import { __setCataloguesForTest, formatTime, setLocale, t } from '../i18n'
import { within } from '../testing/render'
import { useDom, expectAbsent, expectSame, text } from '../testing/dom'

const { mount, user } = useDom()

afterEach(() => {
  __setCataloguesForTest(null)
  setLocale('en')
})

type Entry = ActivityEntry

const e = (id: number, tone: Tone, text: string, at = 0): Entry => ({ id, at, tone, text })

const toggle = (host: HTMLElement) => within(host).getByRole('button', { name: new RegExp(en['status.title']) })
const panel = (host: HTMLElement) => host.ownerDocument.getElementById(toggle(host).getAttribute('aria-controls')!)!
const polite = (host: HTMLElement) => host.querySelector<HTMLElement>('[aria-live="polite"]')!
const getByText = (root: HTMLElement, wanted: string) => within(root).getByText(wanted)
const hidden = (el: HTMLElement) => getComputedStyle(el).display === 'none'

test('StatusLog shows each entry with its local time and the count on the toggle', () => {
  const at = new Date(2026, 0, 1, 9, 5, 7).getTime()
  const host = mount(<StatusLog entries={[{ id: 1, at, tone: 'info', text: 'Installed.' }]} open />)
  expectSame(getByText(panel(host), formatTime(at)).parentElement, getByText(panel(host), 'Installed.').parentElement)
  expect(text(toggle(host))).toContain(t('status.count', { count: 1 }))
})

test('info is announced politely; a success or error is not, its notification is an alert', () => {
  const host = mount(<StatusLog entries={[e(1, 'info', 'Checking.')]} />)
  expect(host.querySelectorAll<HTMLElement>('[aria-live]').length).toBe(1)
  expect(polite(host).textContent).toBe('Checking.')
  for (const tone of ['success', 'error'] as const) {
    const quiet = mount(<StatusLog entries={[e(1, 'info', 'a'), e(2, tone, 'Install failed.')]} />)
    expect(polite(quiet).textContent).toBe('')
  }
})

test('StatusLog reports open and close through onOpenChange, and the toggle controls its panel', async () => {
  const seen: boolean[] = []
  const host = mount(<StatusLog entries={[]} onOpenChange={(o) => seen.push(o)} />)
  const button = toggle(host)
  expect(hidden(panel(host))).toBe(true)
  await user.click(button)
  expect(button.getAttribute('aria-expanded')).toBe('true')
  expect(hidden(panel(host))).toBe(false)
  await user.click(button)
  expect(button.getAttribute('aria-expanded')).toBe('false')
  expect(seen).toEqual([true, false])
})

test('StatusLog announces while collapsed: the live region sits outside the hidden panel', () => {
  const host = mount(<StatusLog entries={[e(1, 'error', 'Install failed.'), e(2, 'info', 'Checking.')]} />)
  expect(toggle(host).getAttribute('aria-expanded')).toBe('false')
  expect(hidden(panel(host))).toBe(true)
  for (const live of host.querySelectorAll<HTMLElement>('[aria-live]')) expect(panel(host).contains(live)).toBe(false)
  expect(polite(host).textContent).toBe('Checking.')
})

test('StatusLog follows the open prop when the caller controls it', () => {
  const closed = mount(<StatusLog entries={[e(1, 'info', 'a')]} open={false} onClear={() => {}} />)
  expectAbsent(within(closed).queryByRole('button', { name: en['status.clear'] }))
  const open = mount(<StatusLog entries={[e(1, 'info', 'a')]} open onClear={() => {}} />)
  expect(toggle(open).getAttribute('aria-expanded')).toBe('true')
  within(open).getByRole('button', { name: en['status.clear'] })
})

test('no entries shows the empty text and no Clear', () => {
  const host = mount(<StatusLog entries={[]} open onClear={() => {}} />)
  expect(text(panel(host))).toBe(en['status.empty'])
  expectAbsent(within(host).queryByRole('button', { name: en['status.clear'] }))
})

test('a new entries array adds its rows and announces the newest; an unread change keeps them', () => {
  let setUnread: Dispatch<SetStateAction<number>> = () => {}
  let setEntries: Dispatch<SetStateAction<Entry[]>> = () => {}
  function Harness() {
    const [unread, u] = useState(0)
    const [entries, s] = useState([e(1, 'info', 'one')])
    setUnread = u
    setEntries = s
    return <StatusLog entries={entries} unread={unread} open />
  }
  const host = mount(<Harness />)
  const first = getByText(panel(host), 'one')
  act(() => setUnread(1))
  expect(text(toggle(host))).toContain(t('status.unreadErrors', { count: 1 }))
  expectSame(getByText(panel(host), 'one'), first)
  act(() => setEntries((all) => [...all, e(2, 'info', 'two')]))
  getByText(panel(host), 'two')
  expect(polite(host).textContent).toBe('two')
})

const keyed = (id: number, extra: Partial<Entry> = {}): Entry => ({ id, at: 0, tone: 'info', key: 'log.launching', args: {}, ...extra })

test('an entry renders in the language current at render time', async () => {
  __setCataloguesForTest({ en, xx: { ...en, 'log.launching': 'XX launching' } })
  const host = mount(<StatusLog entries={[keyed(1, { tone: 'success' })]} />)
  expect(host.textContent).toContain(en['log.launching'])
  await act(async () => setLocale('xx'))
  getByText(panel(host), 'XX launching')
})

test('the time is formatted with Intl, not a fixed bracket', () => {
  const at = new Date(2026, 0, 2, 13, 4, 5).getTime()
  const host = mount(<StatusLog entries={[keyed(1, { at })]} />)
  expect(host.textContent).toContain(formatTime(at))
  expect(host.textContent).not.toContain('[13:04:05]')
})

test('switching language rewrites the rows but does not re-announce the newest line', async () => {
  __setCataloguesForTest({ en, xx: { ...en, 'log.launching': 'XX launching' } })
  const host = mount(<StatusLog entries={[keyed(7)]} />)
  const live = polite(host)
  const first = live.textContent
  expect(first).toContain(en['log.launching'])
  await act(async () => setLocale('xx'))
  expect(live.textContent).toBe(first)
  getByText(panel(host), 'XX launching')
})

test('a clear announces nothing new, and a later entry is announced', () => {
  let set: Dispatch<SetStateAction<Entry[]>> = () => {}
  function Harness() {
    const [entries, s] = useState([keyed(1)])
    set = s
    return <StatusLog entries={entries} />
  }
  const host = mount(<Harness />)
  const live = polite(host)
  act(() => set([]))
  expect(live.textContent).toBe(en['log.launching'])
  act(() => set([e(2, 'info', 'Checking.')]))
  expect(live.textContent).toBe('Checking.')
  const said = live.firstChild
  act(() => set((all) => [...all, e(3, 'info', 'Checking.')]))
  expect(live.textContent).toBe('Checking.')
  expect(live.firstChild === said).toBe(false)
})

test('an error entry is worded from its raw error', () => {
  const host = mount(<StatusLog entries={[keyed(1, { key: 'config.saveFailed', error: 'DISK_FULL', tone: 'error' })]} />)
  getByText(panel(host), t('config.saveFailed', { reason: en['error.DISK_FULL'] }))
})

test('the count uses the plural form', () => {
  const one = mount(<StatusLog entries={[e(1, 'info', 'a')]} />)
  expect(one.textContent).toContain(t('status.count', { count: 1 }))
  const two = mount(<StatusLog entries={[e(1, 'info', 'a'), e(2, 'info', 'a')]} />)
  expect(two.textContent).toContain(t('status.count', { count: 2 }))
  expect(t('status.count', { count: 1 })).not.toBe(t('status.count', { count: 2 }))
})

test('the summary shows the unread-error count in the plural form, and nothing at zero', async () => {
  const two = mount(<StatusLog entries={[]} unread={2} />)
  expect(toggle(two).textContent).toContain('2 new errors')
  const one = mount(<StatusLog entries={[]} unread={1} />)
  expect(toggle(one).textContent).toContain('1 new error')
  expect(toggle(one).textContent).not.toContain('1 new errors')
  const none = mount(<StatusLog entries={[]} unread={0} />)
  expect(toggle(none).textContent).not.toContain('new error')
})

test('Clear sits in the panel, not the toggle, and calls onClear', async () => {
  const cleared: number[] = []
  const host = mount(<StatusLog entries={[e(1, 'info', 'a')]} onClear={() => cleared.push(1)} />)
  expectAbsent(within(toggle(host)).queryByRole('button'))
  await user.click(toggle(host))
  await user.click(within(panel(host)).getByRole('button', { name: en['status.clear'] }))
  expect(cleared).toEqual([1])
})

test('the ref reaches the toggle, so the caller can focus it', () => {
  const ref = createRef<HTMLButtonElement>()
  const host = mount(<StatusLog ref={ref} entries={[]} />)
  expectSame(ref.current, toggle(host))
})

test('after an error, the next info entry is announced again', async () => {
  let set: Dispatch<SetStateAction<Entry[]>> = () => {}
  function Harness() {
    const [entries, s] = useState([e(1, 'info', 'Checking.')])
    set = s
    return <StatusLog entries={entries} unread={1} />
  }
  const host = mount(<Harness />)
  const live = polite(host)
  act(() => set((all) => [...all, e(2, 'error', 'Install failed.')]))
  expect(live.textContent).toBe('')
  act(() => set((all) => [...all, e(3, 'info', 'Checking.')]))
  expect(live.textContent).toBe('Checking.')
})
