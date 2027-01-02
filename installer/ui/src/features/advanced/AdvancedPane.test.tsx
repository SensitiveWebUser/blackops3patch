// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, expectSame, openTab, panelNamed } from '../../testing/dom'
import { fails } from '../../testing/fakeBackend'
import { STATES, INFO, LAUNCH_OPTION } from '../../testing/fixtures'

const { mountApp, settle, user } = useDom({ fakeTimers: true })

const installation = (host: HTMLElement) => panelNamed(host, en['advanced.installation'])
const removeRow = (host: HTMLElement) => within(installation(host)).getByRole('group', { name: en['install.remove'] })
const filesRow = (host: HTMLElement) => within(installation(host)).getByRole('group', { name: en['install.filesTitle'] })

test('Advanced is six panels: Installation, Game settings, This tool, Debugging, Mod library answers, About', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openTab(user, host, 'advanced')
  const pane = within(host).getByRole('tabpanel')
  const titles = [...pane.children].map((c) => within(c as HTMLElement).getByRole('heading', { level: 2 }).textContent)
  expect(titles).toEqual([en['advanced.installation'], en['game.title'], en['tool.title'], en['advanced.debugging'], en['mods.title'], en['about.title']])
  expect([...pane.children].every((c) => c.matches('section[aria-labelledby]'))).toBe(true)
})

test.each([
  ['notInstalled', STATES.notInstalled, 'files.notInstalled', 'neutral', 'action.install'],
  ['only a foreign proxy', { ...STATES.notInstalled, foreign_dsound: true }, 'files.notInstalled', 'neutral', 'action.install'],
  ['proxyOnly', STATES.proxyOnly, 'files.incomplete', 'warn', 'action.repair'],
  ['foreign', STATES.foreign, 'files.incomplete', 'warn', 'action.repair'],
  ['full, not compared', STATES.full, 'files.installed', 'neutral', 'action.repair'],
  ['full, matching', { ...STATES.full, patch_matches_payload: true, dsound_matches_payload: true }, 'files.upToDate', 'ok', 'action.repair'],
  ['full, stale', { ...STATES.full, patch_matches_payload: false, dsound_matches_payload: true }, 'files.outOfDate', 'warn', 'action.repair'],
])('patch files, %s: the state in words, with one action, and Uninstall in its own row', async (_, state, word, tone, action) => {
  const { host } = await mountApp({ state })
  await openTab(user, host, 'advanced')
  const row = filesRow(host)
  const badge = row.querySelector<HTMLElement>('.files-state')!
  expect(badge.textContent).toBe(en[word as keyof typeof en] as string)
  expect(badge.dataset.tone).toBe(tone)
  expect([...row.querySelectorAll('.row-ctl button')].map((b) => b.textContent)).toEqual([en[action as keyof typeof en] as string])
  expect(removeRow(host).textContent).toContain(en['install.removeHint'])
  const uninstall = within(removeRow(host)).getByRole<HTMLButtonElement>('button', { name: en['install.uninstall'] })
  expect(uninstall.disabled).toBe(false)
  expect(uninstall.style.getPropertyValue('--button-color')).toBe(word === 'files.notInstalled' ? 'var(--text-2)' : 'var(--danger-text)')
})

test('a folder that could not be checked says why, and nothing about its patch files', async () => {
  const { host } = await mountApp({
    overrides: {
      install_state: fails('ACCESS_DENIED'),
    },
  })
  await openTab(user, host, 'advanced')
  expect(installation(host).textContent).toContain(t('state.unread', { reason: en['error.ACCESS_DENIED'] }))
  expectAbsent(filesRow(host).querySelector('.files-state'))
})

test('Repair runs the install command', async () => {
  const { host, backend: fake } = await mountApp({ state: { ...STATES.full, patch_matches_payload: false }, overrides: { install: () => ({}) } })
  await openTab(user, host, 'advanced')
  await user.click(within(filesRow(host)).getByRole('button', { name: en['action.repair'] }))
  await settle()
  expect(fake.callsOf('install')).toHaveLength(1)
})

test('Uninstall asks first, naming the folder; No removes nothing, Yes uninstalls', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { uninstall: () => ({}) } })
  await openTab(user, host, 'advanced')
  fake.confirmAnswers(false)
  await user.click(within(removeRow(host)).getByRole('button', { name: en['install.uninstall'] }))
  await settle()
  expect(fake.lastConfirmText()).toBe(t('uninstall.confirmBody', { folder: '/game' }))
  expect(fake.lastConfirmOptions()).toMatchObject({ okLabel: en['install.uninstall'], cancelLabel: en['action.cancel'] })
  expect(fake.callsOf('uninstall')).toEqual([])
  fake.confirmAnswers(true)
  await user.click(within(removeRow(host)).getByRole('button', { name: en['install.uninstall'] }))
  await settle()
  expect(fake.callsOf('uninstall')).toEqual([{ dir: '/game' }])
})

test('Windows has no launch option row', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openTab(user, host, 'advanced')
  expect(installation(host).textContent).not.toContain(en['install.launchOption'])
})

test('on Linux the launch option row carries Copy and the tip names the proxy', async () => {
  const { host } = await mountApp({ state: STATES.full, launchOption: LAUNCH_OPTION, info: { ...INFO, os: 'linux' } })
  await openTab(user, host, 'advanced')
  const field = within(installation(host)).getByLabelText<HTMLInputElement>(en['install.launchOption'])
  expect(field.value).toBe(LAUNCH_OPTION)
  expect(field.closest('.panel-row')).not.toBe(null)
  within(field.closest<HTMLElement>('.panel-row')!).getByRole('button', { name: en['action.copy'] })
  const tip = within(installation(host)).getByRole('button', { name: `More about ${en['install.launchOption']}` })
  await user.hover(tip)
  expect(host.textContent).toContain('the game loads its own dsound.dll')
})

test('Open game folder sits in the folder row, sends the enum, and a failure is a sentence until another folder is chosen', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    candidates: ['/game', '/b'],
    overrides: {
      open_target: fails('OPEN_FAILED'),
    },
  })
  await openTab(user, host, 'advanced')
  const open = within(installation(host)).getByRole('button', { name: en['diag.openFolder'] })
  expect(open.textContent).toBe(en['action.open'])
  expectSame(open.closest('.panel-row'), within(installation(host)).getByRole('group', { name: en['install.gameFolder'] }))
  await user.click(open)
  await settle()
  expect(fake.callsOf('open_target')).toEqual([{ dir: '/game', target: 'GameFolder' }])
  expect(installation(host).textContent).toContain(en['error.OPEN_FAILED'])
  await user.click(within(installation(host)).getByRole('radio', { name: '/b' }))
  await settle()
  expect(installation(host).textContent).not.toContain(en['error.OPEN_FAILED'])
})

test.each([
  ['notGameDir', true],
  ['wrongFolder', true],
  ['full', false],
] as const)('%s: Open game folder, Install and Uninstall are disabled outside a game folder only', async (name, disabled) => {
  const { host } = await mountApp({ state: STATES[name], located: '/x' })
  await openTab(user, host, 'advanced')
  const open = within(installation(host)).getByRole<HTMLButtonElement>('button', { name: en['diag.openFolder'] })
  const install = filesRow(host).querySelector<HTMLButtonElement>('.row-ctl button')!
  const uninstall = within(removeRow(host)).getByRole<HTMLButtonElement>('button', { name: en['install.uninstall'] })
  expect([open.disabled, install.disabled, uninstall.disabled]).toEqual([disabled, disabled, disabled])
})

test('Run setup again is in the Installation panel and opens the setup flow', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openTab(user, host, 'advanced')
  await user.click(within(installation(host)).getByRole('button', { name: en['install.runSetup'] }))
  expectAbsent(within(host).queryByRole('tab', { name: 'Advanced' }))
  expect(host.textContent).toContain(en['setup.step.folder'])
})

test('a folder that is not the game says so under its path, and a failed uninstall stays in its panel', async () => {
  const { host } = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openTab(user, host, 'advanced')
  const folder = within(installation(host)).getByRole('group', { name: en['install.gameFolder'] })
  expect(folder.querySelector('.folder-path')?.textContent).toBe('/x')
  expect(folder.querySelector('[data-tone="warn"]')?.textContent).toBe(en['state.notGameDir'])
  const failed = await mountApp({
    state: STATES.full,
    confirms: [true],
    overrides: {
      uninstall: fails('GAME_IS_RUNNING'),
    },
  })
  await openTab(user, failed.host, 'advanced')
  await user.click(within(removeRow(failed.host)).getByRole('button', { name: en['install.uninstall'] }))
  await settle()
  expect(within(installation(failed.host)).getByRole('alert').textContent).toBe(`${en['failed.uninstall']} ${en['error.GAME_IS_RUNNING']}`)
})
