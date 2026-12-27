// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../i18n/en'
import { within } from '../testing/render'
import { useDom, expectAbsent, expectSame, openTab, panelOf, nth } from '../testing/dom'
import { ANSWERED, STATES } from '../testing/fixtures'

const { mountApp, unmount, user } = useDom({ fakeTimers: true })

test('three tabs in order, Basic selected, Labs labelled with the flask and the others bare', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const tabs = within(host).getAllByRole('tab')
  expect(tabs.map((t) => t.textContent.trim())).toEqual(['Basic', 'Advanced', 'Labs'])
  expect(nth(tabs, 0).getAttribute('aria-selected')).toBe('true')
  const labs = within(host).getByRole('tab', { name: 'Labs' })
  expect(labs.querySelector('svg[aria-hidden="true"]')).not.toBe(null)
  expectAbsent(labs.querySelector('.mantine-VisuallyHidden-root'))
  expect(labs.style.getPropertyValue('margin-inline-start')).toBe('auto')
  expect(within(host).getByRole('tablist', { name: en['tab.list'] })).toBeTruthy()
  for (const tab of tabs.slice(0, 2)) expectAbsent(tab.querySelector('svg'))
})

test('the window has no header or banner; one main landmark and a visually hidden h1 name the app', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  expectAbsent(host.querySelector('header'))
  expectAbsent(host.querySelector('[role="banner"]'))
  expect(host.querySelectorAll('main').length).toBe(1)
  const h1s = host.querySelectorAll('h1')
  expect(h1s.length).toBe(1)
  expect(nth(h1s, 0).textContent).toBe(en['app.title'])
  expect(nth(h1s, 0).classList.contains('mantine-VisuallyHidden-root')).toBe(true)
  expect(nth(h1s, 0).closest('main')).not.toBe(null)
  expect(host.querySelector('main .tabs-root')).not.toBe(null)
  expect(host.querySelector('main footer')).toBe(null)
})

test('the arrows move and wrap, Home and End jump, and focus follows the selection', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const tabs = () => within(host).getAllByRole('tab')
  const selected = () => {
    const on = tabs().filter((t) => t.getAttribute('aria-selected') === 'true')
    expect(on).toHaveLength(1)
    expectSame(host.ownerDocument.activeElement, on[0])
    return nth(on, 0).textContent
  }
  await user.click(within(host).getByRole('tab', { name: 'Basic' }))
  expect(tabs().map((t) => t.tabIndex)).toEqual([0, -1, -1])
  expect(tabs().some((t) => (t as HTMLButtonElement).disabled)).toBe(false)
  const steps: [string, string][] = [
    ['{ArrowRight}', 'Advanced'],
    ['{ArrowRight}', 'Labs'],
    ['{ArrowRight}', 'Basic'],
    ['{ArrowLeft}', 'Labs'],
    ['{Home}', 'Basic'],
    ['{End}', 'Labs'],
    ['{ArrowLeft}', 'Advanced'],
  ]
  for (const [key, name] of steps) {
    await user.keyboard(key)
    expect(selected()).toBe(name)
  }
  expect(within(panelOf(host, 'advanced')).getByRole('heading', { name: 'About' })).toBeTruthy()
})

test('every tab points at the panel it labels, and back', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  for (const tab of within(host).getAllByRole('tab')) {
    const panel = host.ownerDocument.getElementById(tab.getAttribute('aria-controls') ?? '')!
    expect(panel.getAttribute('role')).toBe('tabpanel')
    expect(panel.getAttribute('aria-labelledby')).toBe(tab.id)
  }
})

test('panels stay mounted across a switch, so a pane keeps its nodes and state', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const password = panelOf(host, 'basic').querySelector('input[type="password"]')
  await openTab(user, host, 'labs')
  expect(host.querySelectorAll('[role="tabpanel"]')).toHaveLength(3)
  expect(panelOf(host, 'basic').style.display).toBe('none')
  await openTab(user, host, 'basic')
  expectSame(panelOf(host, 'basic').querySelector('input[type="password"]'), password)
})

test('each control lives on one pane', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  const panel = (id: string) => panelOf(host, id)
  expect(panel('basic').querySelector('input[type="password"]')).not.toBe(null)
  expect(panel('basic').querySelector('.basic-status')).not.toBe(null)
  expect(panel('advanced').textContent).toContain(en['mods.title'])
  expectAbsent(panel('advanced').querySelector('input[type="password"]'))
  await openTab(user, host, 'advanced')
  expect(within(panel('advanced')).getByRole('button', { name: en['install.uninstall'] })).toBeTruthy()
  expect(within(panel('advanced')).getByLabelText(en['settings.theme'])).toBeTruthy()
})

test('no visible setting carries more than one hint line', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  for (const id of ['basic', 'advanced', 'labs'] as const) {
    await openTab(user, host, id)
    const controls = host.querySelectorAll('input:not([type=radio]), select')
    expect(controls.length).toBeGreaterThan(0)
    for (const c of controls) expect((c.getAttribute('aria-describedby') ?? '').split(' ').filter(Boolean).length).toBeLessThanOrEqual(1)
  }
})

test('the check-on-launch row uses settings.checkOnLaunch', async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  await openTab(user, host, 'advanced')
  expect(within(panelOf(host, 'advanced')).getByLabelText(en['settings.checkOnLaunch'])).toBeTruthy()
})

test("Basic offers Play only as the status panel's action", async () => {
  const { host } = await mountApp({ state: STATES.full, prefs: ANSWERED })
  expect(within(panelOf(host, 'basic')).getByRole('button', { name: en['action.play'] }).closest('.basic-status')).not.toBe(null)
  unmount(host)
  const { host: h2 } = await mountApp({ state: STATES.unsupported, prefs: ANSWERED })
  expectAbsent(within(h2).queryByRole('button', { name: en['action.play'] }))
})
