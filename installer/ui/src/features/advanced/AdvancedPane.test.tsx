// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, expectSame, nth } from '../../testing/dom'
import { STATES, INFO } from '../../testing/fixtures'

const { mountApp, settle, user } = useDom({ fakeTimers: true })

const TONE: Record<string, string> = { ok: 'var(--ok-text)', warn: 'var(--warn-text)', neutral: 'var(--text-2)' }
const openAdvanced = (host: HTMLElement) => user.click(within(host).getByRole('tab', { name: 'Advanced' }))
const panelNamed = (host: HTMLElement, title: string) => within(host).getByRole('region', { name: title })
const installation = (host: HTMLElement) => panelNamed(host, en['advanced.installation'])
const filesRow = (host: HTMLElement) => within(installation(host)).getByRole('group', { name: en['install.filesTitle'] })

test('Advanced is five panels: Installation, Debugging, Mod library answers, This tool, About', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openAdvanced(host)
  const pane = within(host).getByRole('tabpanel')
  const titles = [...pane.children].map((c) => within(c as HTMLElement).getByRole('heading', { level: 2 }).textContent)
  expect(titles).toEqual([en['advanced.installation'], en['advanced.debugging'], en['mods.title'], en['tool.title'], en['about.title']])
  expect([...pane.children].every((c) => c.matches('section[aria-labelledby]'))).toBe(true)
})

test.each([
  ['notInstalled', STATES.notInstalled, 'files.notInstalled', 'neutral', 'action.install'],
  ['proxyOnly', STATES.proxyOnly, 'files.incomplete', 'warn', 'action.repair'],
  ['foreign', STATES.foreign, 'files.incomplete', 'warn', 'action.repair'],
  ['full, not compared', STATES.full, 'files.installed', 'neutral', 'action.repair'],
  ['full, matching', { ...STATES.full, patch_matches_payload: true, dsound_matches_payload: true }, 'files.upToDate', 'ok', 'action.repair'],
  ['full, stale', { ...STATES.full, patch_matches_payload: false, dsound_matches_payload: true }, 'files.outOfDate', 'warn', 'action.repair'],
])('patch files, %s: the badge, then %s, then Uninstall in one row', async (_, state, word, tone, action) => {
  const { host } = await mountApp({ state })
  await openAdvanced(host)
  const row = filesRow(host)
  const badge = row.querySelector<HTMLElement>('.mantine-Badge-root')!
  expect(badge.textContent).toBe(en[word as keyof typeof en] as string)
  expect(badge.style.getPropertyValue('--badge-color')).toBe(TONE[tone] ?? `no colour for ${tone}`)
  expect(badge.querySelector('svg') !== null).toBe(tone === 'ok')
  const buttons = [...row.querySelectorAll<HTMLElement>('.row-ctl button')]
  expect(buttons.map((b) => b.textContent)).toEqual([en[action as keyof typeof en] as string, en['install.uninstall']])
  expect(nth(buttons, 1).dataset.variant).toBe('outline')
  expect(nth(buttons, 1).style.getPropertyValue('--button-color')).toBe('var(--danger-text)')
  expect(badge.compareDocumentPosition(nth(buttons, 0)) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('Install hands over the settings: the conf is written first, then the files', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notInstalled, overrides: { install: () => ({ exports_verified: 2 }) } })
  await openAdvanced(host)
  await user.click(within(filesRow(host)).getByRole('button', { name: en['action.install'] }))
  await settle()
  const order = fake.calls.map((c) => c.cmd).filter((c) => c === 'save_config' || c === 'install')
  expect(order).toEqual(['save_config', 'install'])
  expect(nth(fake.callsOf('install'), 0).dir).toBe('/game')
})

test('Repair runs the install command', async () => {
  const { host, backend: fake } = await mountApp({ state: { ...STATES.full, patch_matches_payload: false }, overrides: { install: () => ({ exports_verified: 2 }) } })
  await openAdvanced(host)
  await user.click(within(filesRow(host)).getByRole('button', { name: en['action.repair'] }))
  await settle()
  expect(fake.callsOf('install')).toHaveLength(1)
})

test('Uninstall asks first, naming the folder; No removes nothing, Yes uninstalls', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { uninstall: () => ({}) } })
  await openAdvanced(host)
  fake.confirmAnswers(false)
  await user.click(within(filesRow(host)).getByRole('button', { name: en['install.uninstall'] }))
  await settle()
  expect(fake.lastConfirmText()).toBe(t('uninstall.confirmBody', { folder: '/game' }))
  expect(fake.lastConfirmOptions()).toMatchObject({ okLabel: en['uninstall.confirmOk'], cancelLabel: en['action.cancel'] })
  expect(fake.callsOf('uninstall')).toEqual([])
  fake.confirmAnswers(true)
  await user.click(within(filesRow(host)).getByRole('button', { name: en['install.uninstall'] }))
  await settle()
  expect(fake.callsOf('uninstall')).toEqual([{ dir: '/game' }])
})

test('Windows has no launch option row', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openAdvanced(host)
  expect(installation(host).textContent).not.toContain(en['install.launchOption'])
})

test('on Linux the launch option row carries Copy and the tip names the proxy', async () => {
  const option = 'WINEDLLOVERRIDES="dsound=n,b" %command%'
  const { host } = await mountApp({ state: STATES.full, launchOption: option, info: { ...INFO, os: 'linux' } })
  await openAdvanced(host)
  const field = within(installation(host)).getByLabelText<HTMLInputElement>(en['install.launchOption'])
  expect(field.value).toBe(option)
  expect(field.closest('.panel-row')).not.toBe(null)
  within(field.closest<HTMLElement>('.panel-row')!).getByRole('button', { name: en['action.copy'] })
  const tip = within(installation(host)).getByRole('button', { name: `More about ${en['install.launchOption']}` })
  await user.hover(tip)
  expect(host.textContent).toContain('Wine needs this to load dsound.dll')
})

test('Open game folder sits in the folder row, sends the enum, and a failure is a sentence', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    overrides: {
      open_target: () => {
        throw 'OPEN_FAILED'
      },
    },
  })
  await openAdvanced(host)
  const open = within(installation(host)).getByRole('button', { name: en['diag.openFolder'] })
  expect(open.textContent).toBe(en['action.open'])
  expectSame(open.closest('.panel-row'), within(installation(host)).getByLabelText(en['install.gameFolder']).closest('.panel-row'))
  await user.click(open)
  await settle()
  expect(fake.callsOf('open_target')).toEqual([{ dir: '/game', target: 'GameFolder' }])
  expect(installation(host).textContent).toContain(en['error.OPEN_FAILED'])
})

test('Open game folder is disabled outside a game folder', async () => {
  const { host } = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openAdvanced(host)
  expect(within(installation(host)).getByRole<HTMLButtonElement>('button', { name: en['diag.openFolder'] }).disabled).toBe(true)
})

test('an elevated copy has no Open game folder', async () => {
  const { host } = await mountApp({ state: STATES.full, info: { ...INFO, elevated: true } })
  await openAdvanced(host)
  expectAbsent(within(installation(host)).queryByRole('button', { name: en['diag.openFolder'] }))
})

test('Run setup again is in the Installation panel and opens the setup flow', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openAdvanced(host)
  await user.click(within(installation(host)).getByRole('button', { name: en['install.runSetup'] }))
  expectAbsent(within(host).queryByRole('tab', { name: 'Advanced' }))
  expect(host.textContent).toContain(en['setup.step.folder'])
})
