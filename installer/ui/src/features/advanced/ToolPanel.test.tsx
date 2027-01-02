// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import ToolPanel from './ToolPanel'
import type { ComponentProps } from 'react'
import en from '../../i18n/en'
import { t, setSystemLocaleSource } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, expectSame, describedTexts } from '../../testing/dom'
import { INFO, PREFS, ANSWERED } from '../../testing/fixtures'

const { mount, user } = useDom()

const base: ComponentProps<typeof ToolPanel> = { prefs: PREFS, setPref: () => {}, onCheckUpdate: () => {}, update: { status: 'idle' }, onOpenRelease: undefined, info: null }
const panel = (props: Partial<ComponentProps<typeof ToolPanel>> = {}) => mount(<ToolPanel {...base} {...props} />)
const rowOf = (el: HTMLElement) => el.closest('.panel-row')!

test('a panel titled This tool, its rows in the mockup order', () => {
  const host = panel({ info: { ...INFO, update_repo: 'o/n' } })
  within(host).getByRole('heading', { name: en['tool.title'] })
  const labels = [...host.querySelectorAll<HTMLElement>('.panel-row > .field-label > :first-child')].map((l) => l.textContent)
  expect(labels).toEqual([en['settings.language'], en['settings.theme'], en['settings.checkOnLaunch']])
  expect(host.textContent).not.toContain(en['basic.startOnOpen'])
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
  expect(describedTexts(sw)).toEqual([en['settings.onLaunch']])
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

test('the result line says up to date, or why the check did not finish', () => {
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

test('the update row carries an (i)', () => {
  within(panel()).getByRole('button', { name: `More about ${en['settings.checkOnLaunch']}` })
})
