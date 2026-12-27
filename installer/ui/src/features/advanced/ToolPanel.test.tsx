// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import ToolPanel from './ToolPanel'
import type { ComponentProps } from 'react'
import type { PatchConfig } from '../../lib/ipc'
import en from '../../i18n/en'
import { t, __setCataloguesForTest, setSystemLocaleSource } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, expectSame } from '../../testing/dom'
import { CFG, INFO, PREFS, ANSWERED } from '../../testing/fixtures'

const { mount, user } = useDom()

const base = { prefs: PREFS, setPref: () => {}, cfg: CFG, edit: () => {}, onCheckUpdate: () => {} }
const panel = (props: Partial<ComponentProps<typeof ToolPanel>> = {}) => mount(<ToolPanel {...base} {...props} />)
const rowOf = (el: HTMLElement) => el.closest('.panel-row')!

test('a panel titled This tool, its rows in the mockup order', () => {
  const host = panel({ info: { ...INFO, update_repo: 'o/n' } })
  within(host).getByRole('heading', { name: en['tool.title'] })
  const labels = [...host.querySelectorAll<HTMLElement>('.panel-row > .field-label > :first-child')].map((l) => l.textContent)
  expect(labels).toEqual([en['settings.language'], en['settings.theme'], en['settings.checkOnLaunch'], en['online.allowDedicated'], en['online.incomingVoice']])
  expect(host.textContent).not.toContain(en['basic.startOnOpen'])
})

test('the prefs rows work under the lock; the dedicated and voice rows do not', () => {
  const host = panel({ lock: 'locked' })
  expect(within(host).getByLabelText<HTMLSelectElement>(en['settings.language']).disabled).toBe(false)
  expect(within(host).getByLabelText<HTMLSelectElement>(en['settings.theme']).disabled).toBe(false)
  expect(within(host).getByLabelText<HTMLInputElement>(en['settings.checkOnLaunch']).disabled).toBe(false)
  expect(within(host).getByLabelText<HTMLInputElement>(en['online.allowDedicated']).disabled).toBe(true)
  expect(within(host).getByLabelText<HTMLInputElement>(en['online.incomingVoice']).disabled).toBe(true)
  expect(host.textContent).not.toContain('locked')
})

test('the update switch is a switch, and toggling it calls setPref with a boolean', async () => {
  const seen: unknown[][] = []
  const host = panel({
    setPref: (k, v) => {
      seen.push([k, v])
    },
  })
  await user.click(within(host).getByRole('switch', { name: en['settings.checkOnLaunch'] }))
  expect(seen).toEqual([['checkupdatesonlaunch', true]])
})

test('the update switch is described by "on launch", with Check now at the row end', async () => {
  let checked = 0
  const host = panel({
    onCheckUpdate: () => {
      checked += 1
    },
    info: { ...INFO, update_repo: 'o/n' },
  })
  const sw = within(host).getByLabelText(en['settings.checkOnLaunch'])
  const note = host.ownerDocument.getElementById(sw.getAttribute('aria-describedby')!)!
  expect(note.textContent).toBe(en['settings.onLaunch'])
  const now = within(host).getByRole('button', { name: en['action.checkNow'] })
  expectSame(rowOf(now), rowOf(sw))
  await user.click(now)
  expect(checked).toBe(1)
})

test('an unset preference shows off; only true is on', () => {
  expect(within(panel({ prefs: { ...PREFS, checkupdatesonlaunch: true } })).getByLabelText<HTMLInputElement>(en['settings.checkOnLaunch']).checked).toBe(true)
  expect(within(panel({ prefs: ANSWERED })).getByLabelText<HTMLInputElement>(en['settings.checkOnLaunch']).checked).toBe(false)
  expect(within(panel()).getByLabelText<HTMLInputElement>(en['settings.checkOnLaunch']).checked).toBe(false)
})

test('the dedicated-server row edits the conf; absent means on, as the DLL reads it', async () => {
  const edits: PatchConfig[] = []
  const { allowdedicatedservers: _, ...missing } = CFG
  const host = panel({
    cfg: missing,
    edit: (p) => {
      edits.push(p)
    },
  })
  const box = within(host).getByRole<HTMLInputElement>('switch', { name: en['online.allowDedicated'] })
  expect(box.checked).toBe(true)
  await user.click(box)
  expect(edits).toEqual([{ allowdedicatedservers: false }])
})

test('the voice row edits the conf; absent or false means off, as the DLL reads it', async () => {
  const edits: PatchConfig[] = []
  const { allowincomingvoice: _, ...missing } = CFG
  const host = panel({
    cfg: missing,
    edit: (p) => {
      edits.push(p)
    },
  })
  const box = within(host).getByRole<HTMLInputElement>('switch', { name: en['online.incomingVoice'] })
  expect(box.checked).toBe(false)
  await user.click(box)
  expect(edits).toEqual([{ allowincomingvoice: true }])
  expect(
    within(panel({ cfg: { ...CFG, allowincomingvoice: true } }))
      .getAllByRole<HTMLInputElement>('switch', { name: en['online.incomingVoice'] })
      .some((b) => b.checked),
  ).toBe(true)
})

test('the theme select sets the theme preference', async () => {
  const seen: unknown[][] = []
  const host = panel({
    setPref: (k, v) => {
      seen.push([k, v])
    },
  })
  const select = within(host).getByLabelText<HTMLSelectElement>(en['settings.theme'])
  expect(select.value).toBe('system')
  await user.selectOptions(select, 'dark')
  expect(seen).toEqual([['theme', 'dark']])
})

afterEach(() => {
  __setCataloguesForTest(null)
  setSystemLocaleSource(null)
})

test('the language picker lists System and every catalogue, and System stores null', async () => {
  setSystemLocaleSource(() => 'en-GB')
  const seen: unknown[][] = []
  const host = panel({
    prefs: { ...PREFS, locale: 'en' },
    setPref: (k, v) => {
      seen.push([k, v])
    },
  })
  const select = within(host).getByLabelText<HTMLSelectElement>(en['settings.language'])
  expect([...select.options].map((o) => [o.value, o.textContent])).toEqual([
    ['', 'System (English)'],
    ['en', 'English'],
  ])
  await user.selectOptions(select, '')
  expect(seen).toEqual([['locale', null]])
})

test('a stored locale with no catalogue shows as System and is not rewritten', () => {
  const seen: unknown[][] = []
  setSystemLocaleSource(() => 'C')
  const host = panel({
    prefs: { ...PREFS, locale: 'zh-Hant-TW' },
    setPref: (k, v) => {
      seen.push([k, v])
    },
  })
  expect(within(host).getByLabelText<HTMLSelectElement>(en['settings.language']).value).toBe('')
  expect(seen).toEqual([])
})

test('no Check now or result line when the build has no repository; the switch stays', () => {
  const host = panel({ update: { status: 'available', tag: 'v1' }, info: { ...INFO, update_repo: null } })
  expectAbsent(within(host).queryByRole('button', { name: en['action.checkNow'] }))
  expectAbsent(within(host).queryByRole('button', { name: en['update.openRelease'] }))
  within(host).getByLabelText(en['settings.checkOnLaunch'])
})

test('a newer version shows its tag and Open release page, which calls back', async () => {
  let opened = 0
  const host = panel({
    update: { status: 'available', tag: 'v0.1.0' },
    onOpenRelease: () => {
      opened += 1
    },
    info: { ...INFO, update_repo: 'o/n' },
  })
  expect(host.textContent).toContain('Version v0.1.0 is available.')
  await user.click(within(host).getByRole('button', { name: en['update.openRelease'] }))
  expect(opened).toBe(1)
})

test('the result line says up to date, or the failure sentence the log has', () => {
  const info = { ...INFO, update_repo: 'o/n' }
  let host = panel({ update: { status: 'current' }, info })
  expect(host.textContent).toContain(t('update.upToDate', { version: INFO.version }))
  host = panel({ update: { status: 'error', error: 'UPDATE_RATE_LIMITED' }, info })
  expect(host.textContent).toContain(t('update.failed', { reason: en['error.UPDATE_RATE_LIMITED'] }))
  expectAbsent(within(host).queryByRole('button', { name: en['update.openRelease'] }))
})

test('Check now shows busy while the check runs', () => {
  const host = panel({ update: { status: 'checking' }, info: { ...INFO, update_repo: 'o/n' } })
  const check = within(host).getByRole<HTMLButtonElement>('button', { name: en['action.checkNow'] })
  expect(check.disabled).toBe(true)
  expect(check.hasAttribute('data-loading')).toBe(true)
})

test('the update, dedicated and voice rows each carry an (i)', () => {
  const host = panel()
  for (const key of ['settings.checkOnLaunch', 'online.allowDedicated', 'online.incomingVoice'])
    within(host).getByRole('button', { name: `More about ${en[key as keyof typeof en] as string}` })
})
