// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act } from 'react'
import LabsPane from './LabsPane'
import { fakeBackend, fails } from '../../testing/fakeBackend'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { setDialogApi, type BetaId } from '../../lib/ipc'
import { render, within } from '../../testing/render'
import { useDom, text, expectAbsent, expectSame, openTab, panelOf, nth, comeBack } from '../../testing/dom'
import { STATES } from '../../testing/fixtures'
import type { IdsOf, Same } from '../../testing/types'

const named: Same<IdsOf<'labs.name'>, BetaId> = true
const tipped: Same<IdsOf<'labs.tip'>, BetaId> = true

test('every beta has its strings and no string outlives its beta (checked by tsc)', () => {
  expect(named && tipped).toBe(true)
})

const { mountApp, settle, advance, user } = useDom({ fakeTimers: true })

const openLabs = async (host: HTMLElement) => {
  await openTab(user, host, 'labs')
  await settle()
}
const rowOf = (host: HTMLElement) => (id: string) => within(host).getByRole('group', { name: en[`labs.name.${id}` as keyof typeof en] as string })
const BETAS = (modes: Record<string, string>) => Object.entries(modes).map(([id, mode]) => ({ id, mode, locked: mode === 'off', records_only: false }))

test('choosing Enforce writes that id only, then re-reads the file', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('NET-042')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(fake.callsOf('set_beta_choice')).toEqual([{ dir: '/game', id: 'NET-042', choice: 'enforce' }])
  expect(fake.callsOf('beta_states').length).toBeGreaterThan(1)
})

test('the mode is a two-segment radiogroup named by the protection', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const group = within(rowOf(host)('NET-042')).getByRole('radiogroup')
  expect(group.getAttribute('aria-label')).toBe(en['labs.name.NET-042'])
  expect(
    within(group)
      .getAllByRole('radio')
      .map((r) => nth((r as HTMLInputElement).labels ?? [], 0).textContent),
  ).toEqual([en['labs.observe'], en['labs.enforce']])
})

test('the three checks that only record offer no Enforce, and say that they never block', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  for (const id of ['STEAM-035', 'STEAM-037', 'STEAM-040'] as const) {
    const row = rowOf(host)(id)
    expect(row.textContent).toContain(en['labs.recordsOnly'])
    expectAbsent(within(row).queryByRole('radio'))
    expect(en[`labs.tip.${id}`]).toContain('never blocks')
  }
})

test('a change that works says nothing and shows no counts', async () => {
  let mode = 'observe'
  const { host } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: { beta_states: () => BETAS({ 'NET-042': mode }), set_beta_choice: () => ((mode = 'enforce'), true) },
  })
  await openLabs(host)
  await user.click(within(rowOf(host)('NET-042')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(modeShown(rowOf(host)('NET-042')).checked).toEqual(['enforce'])
  expect(within(host).queryAllByRole('alert')).toEqual([])
  expect(within(host).getByRole('tabpanel').textContent).not.toMatch(/would block|last session/i)
})

test('an off line shows read-only, with no choice offered', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      beta_states: () => [
        { id: 'NET-042', mode: 'observe', locked: false, records_only: false },
        { id: 'STEAM-034', mode: 'observe', locked: false, records_only: false },
        { id: 'STEAM-027', mode: 'off', locked: true, records_only: false },
      ],
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  expectAbsent(within(row('STEAM-027')).queryByRole('radio'))
  expect(row('STEAM-027').textContent).toContain(en['labs.offInConf'])
  expect((within(row('NET-042')).getByRole('radio', { name: en['labs.observe'] }) as HTMLInputElement).checked).toBe(true)
})

test('each row shows its id under its name and has an InfoTip', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  for (const id of ['NET-042', 'STEAM-034', 'STEAM-027']) {
    const row = rowOf(host)(id)
    expect(row.querySelector('.field-hint')?.textContent).toBe(id)
    within(row).getByRole('button', { name: /more about/i })
  }
})

test('each protection is under the heading of its group, and every group string is a heading', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const headings = [...host.querySelectorAll('h3.panel-group')].map((h) => h.textContent)
  const groups: string[] = Object.entries(en).flatMap(([key, words]) => (key.startsWith('labs.group.') ? [words as string] : []))
  expect(headings.toSorted()).toEqual(groups.toSorted())
  const headingOf = (id: string) => rowOf(host)(id).closest('section')?.querySelector('h3')?.textContent
  expect(headingOf('NET-042')).toBe(en['labs.group.lobby'])
  expect(headingOf('STEAM-027')).toBe(en['labs.group.files'])
})

const modeShown = (row: HTMLElement) => ({
  checked: within(row)
    .getAllByRole('radio')
    .filter((r) => (r as HTMLInputElement).checked)
    .map((r) => (r as HTMLInputElement).value),
  drawn: [...row.querySelectorAll<HTMLElement>('.labs-seg-label[data-active]')].map(text),
})

test('a failed write is one sentence and the radios show the file, not the click', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      set_beta_choice: fails('ACCESS_DENIED'),
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('STEAM-034')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(fake.callsOf('set_beta_choice')).toHaveLength(1)
  const said = within(host).getAllByRole('alert')
  expect(said.map(text)).toEqual([`${en['labs.unchanged']} ${en['error.ACCESS_DENIED']}`])
  expectSame(said[0]?.previousElementSibling, row('STEAM-034'))
  expect(modeShown(row('STEAM-034'))).toEqual({ checked: ['observe'], drawn: [en['labs.observe']] })
})

test("a write the file does not take leaves the checked radio and the drawn segment on the file's mode", async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: { beta_states: () => BETAS({ 'NET-042': 'observe' }), set_beta_choice: () => true },
  })
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('NET-042')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(fake.callsOf('set_beta_choice')).toHaveLength(1)
  expect(modeShown(row('NET-042'))).toEqual({ checked: ['observe'], drawn: [en['labs.observe']] })
})

const slowWrites = () => {
  const releases: (() => void)[] = []
  const set_beta_choice = () => new Promise((r) => void releases.push(() => r(true)))
  return { set_beta_choice, release: () => act(async () => releases.shift()!()) }
}

test('a choice made while another is being written waits for it and is then written', async () => {
  const { set_beta_choice, release } = slowWrites()
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game', overrides: { set_beta_choice } })
  await openLabs(host)
  const row = rowOf(host)
  const enforce = (id: string) => user.click(within(row(id)).getByRole('radio', { name: en['labs.enforce'] }))
  await enforce('NET-042')
  await enforce('STEAM-034')
  expect(fake.callsOf('set_beta_choice').map((c) => c.id)).toEqual(['NET-042'])
  await release()
  await settle()
  expect(fake.callsOf('set_beta_choice').map((c) => c.id)).toEqual(['NET-042', 'STEAM-034'])
  await release()
  await settle()
  expect(fake.calls.at(-1)?.cmd).toBe('beta_states')
})

test('an uninstall starts only after the choices already made are written, so none brings the conf back', async () => {
  const { set_beta_choice, release } = slowWrites()
  const { host, backend: fake } = await mountApp({ state: STATES.full, confirms: [true], overrides: { set_beta_choice, uninstall: () => ({}) } })
  await openLabs(host)
  for (const id of ['NET-042', 'STEAM-034']) await user.click(within(rowOf(host)(id)).getByRole('radio', { name: en['labs.enforce'] }))
  await openTab(user, host, 'advanced')
  await user.click(within(host).getByRole('button', { name: en['install.uninstall'] }))
  await release()
  await settle()
  expect(fake.callsOf('uninstall')).toEqual([])
  await release()
  await settle()
  expect(fake.order('set_beta_choice', 'uninstall')).toEqual(['set_beta_choice', 'set_beta_choice', 'uninstall'])
})

test('a failed write does not block the next one', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      set_beta_choice: fails('ACCESS_DENIED'),
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  for (const id of ['STEAM-034', 'NET-042']) {
    await user.click(within(row(id)).getByRole('radio', { name: en['labs.enforce'] }))
    await settle()
  }
  expect(fake.callsOf('set_beta_choice').map((c) => c.id)).toEqual(['STEAM-034', 'NET-042'])
})

const confWrites = (fake: ReturnType<typeof fakeBackend>) => fake.calls.map((c: { cmd: string }) => c.cmd).filter((c: string) => c === 'save_config' || c === 'set_beta_choice')

test('a pending settings edit is saved before a Labs write, and not saved twice', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openTab(user, host, 'basic')
  const name = within(within(host).getByRole('tabpanel')).getByLabelText<HTMLInputElement>(en['online.playerName'])
  await user.clear(name)
  await user.type(name, 'Z')
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('NET-042')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(confWrites(fake)).toEqual(['save_config', 'set_beta_choice'])
  expect(fake.saves.at(-1)!.cfg.playername).toBe('Z')
  await advance(2000)
  expect(fake.callsOf('save_config')).toHaveLength(1)
})

test('a Labs write with nothing pending saves nothing first', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('STEAM-034')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  await advance(2000)
  expect(confWrites(fake)).toEqual(['set_beta_choice'])
})

test('Labs is locked without a game folder, and offers to choose one', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openLabs(host)
  const panel = within(host).getByRole('tabpanel')
  expectAbsent(within(panel).queryByRole('radio'))
  await user.click(within(panel).getByRole('button', { name: en['action.chooseFolder'] }))
  expect(panel.textContent.split(en['settings.notGameFolder']).length - 1).toBe(1)
  expect(fake.callsOf('beta_states')).toHaveLength(0)
  expect(fake.callsOf('set_beta_choice')).toHaveLength(0)
})

test('a folder picker that fails says so on Labs, where it was asked for', async () => {
  const { host } = await mountApp({ state: STATES.notGameDir, located: '/x' })
  setDialogApi({
    open: async () => {
      throw 'OPEN_FAILED'
    },
    confirm: async () => false,
  })
  await openLabs(host)
  const panel = within(host).getByRole('tabpanel')
  await user.click(within(panel).getByRole('button', { name: en['action.chooseFolder'] }))
  await settle()
  expect(within(panel).getByRole('alert').textContent).toBe(`${en['failed.browse']} ${en['error.OPEN_FAILED']}`)
})

test('an unreadable conf is one sentence and offers no choice', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      beta_states: fails('ACCESS_DENIED'),
    },
  })
  await openLabs(host)
  expectAbsent(within(within(host).getByRole('tabpanel')).queryByRole('radio'))
  expect(within(host).getAllByRole('alert').map(text)).toEqual([expect.stringContaining(en['error.ACCESS_DENIED'])])
  expect(fake.callsOf('set_beta_choice')).toHaveLength(0)
})

test('after a failed read Try again shows the choices, here or on the settings notice', async () => {
  const broken = fails('ACCESS_DENIED')
  const { host, backend: fake } = await mountApp({ state: STATES.full, overrides: { beta_states: broken, load_config: broken } })
  const working = () => BETAS({ 'NET-042': 'observe' })
  const labs = panelOf(host, 'labs')
  const shown = () => labs.querySelectorAll('[role="radiogroup"]').length
  const alertsWith = (words: string) =>
    within(host)
      .queryAllByRole('alert')
      .filter((el) => el.textContent.includes(words))
  await openLabs(host)
  expect(labs.textContent).toContain(t('labs.unread', { reason: en['error.ACCESS_DENIED'] }))
  expect(alertsWith('beta protections')).toHaveLength(1)
  fake.on('beta_states', working)
  await user.click(within(labs).getByRole('button', { name: en['action.retry'] }))
  await advance(1000)
  expect(shown()).toBe(1)
  expect(alertsWith('beta protections')).toHaveLength(0)

  fake.on('beta_states', broken)
  await comeBack(fake)
  expect(shown()).toBe(0)
  fake.on('beta_states', working)
  fake.on('load_config', () => ({}))
  await openTab(user, host, 'basic')
  await user.click(within(panelOf(host, 'basic')).getByRole('button', { name: en['action.retry'] }))
  await settle()
  expect(shown()).toBe(1)
})

const pane = (dir: string) => <LabsPane dir={dir} lock={null} reloadKey={0} writeConf={(_, work) => work()} busy={null} failure={null} onBrowse={undefined} />

test("a new folder never shows the last folder's modes while its own are read", async () => {
  const answer = Promise.withResolvers<unknown>()
  const fake = fakeBackend()
  fake.on('beta_states', ({ dir }: { dir: string }) => (dir === '/a' ? BETAS({ 'NET-042': 'enforce' }) : answer.promise))
  const { container: host, rerender } = render(pane('/a'))
  await settle()
  expect(within(host).getAllByRole('radio')).toHaveLength(2)
  await act(async () => rerender(pane('/b')))
  expectAbsent(within(host).queryByRole('radio'))
  await act(async () => answer.resolve(BETAS({ 'NET-042': 'observe' })))
  await settle()
  expect(modeShown(rowOf(host)('NET-042')).checked).toEqual(['observe'])
})

test("a write that finishes after the folder changed does not show the old folder's modes", async () => {
  const release = Promise.withResolvers<boolean>()
  const fake = fakeBackend()
  fake.on('beta_states', ({ dir }: { dir: string }) => BETAS({ 'NET-042': dir === '/a' ? 'enforce' : 'observe' }))
  fake.on('set_beta_choice', () => release.promise)
  const { container: host, rerender } = render(pane('/a'))
  await settle()
  await user.click(within(rowOf(host)('NET-042')).getByRole('radio', { name: en['labs.observe'] }))
  await act(async () => rerender(pane('/b')))
  await settle()
  await act(async () => release.resolve(true))
  await settle()
  expect((within(rowOf(host)('NET-042')).getByRole('radio', { name: en['labs.observe'] }) as HTMLInputElement).checked).toBe(true)
  expect(fake.callsOf('beta_states').map((c) => c.dir)).toEqual(['/a', '/b'])
})
