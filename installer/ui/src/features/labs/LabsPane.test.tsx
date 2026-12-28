// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act, useState } from 'react'
import LabsPane from './LabsPane'
import type { BetaId } from '../../lib/ipc'
import { fakeBackend } from '../../testing/fakeBackend'
import en from '../../i18n/en'
import { within } from '../../testing/render'
import { useDom, text, expectAbsent, openTab, nth } from '../../testing/dom'
import { STATES } from '../../testing/fixtures'

const { mount, mountApp, settle, advance, user } = useDom({ fakeTimers: true })

const openLabs = async (host: HTMLElement) => {
  await openTab(user, host, 'labs')
  await settle()
}
const rowOf = (host: HTMLElement) => (id: string) => (host.querySelector(`[data-beta="${id}"]`)?.closest('tr') ?? null) as HTMLTableRowElement
const lastOf = (host: HTMLElement, id: string) => text(rowOf(host)(id).querySelector<HTMLElement>('td:last-child')!)
const BETAS = (modes: Record<string, string>) => Object.entries(modes).map(([id, mode]) => ({ id, mode, from: 'id', locked: mode === 'off', counts: 'blocks' }))
const CHECKED = (betaActivity: { id: BetaId; blocked: number; would: number; recorded: number }[]) => ({
  session: { kind: 'checked' as const, at: null, counted: 20, off: 0, not_active_count: 0, not_active: [], online_refused: false, rows_missing: false },
  beta_activity: betaActivity,
  activity_counted: true,
  log_modified_secs: 1,
  installed_secs: 1,
  launch_option_confirmed: true,
})
const errorLinesOf = (host: HTMLElement, sentence: string) => [...host.querySelectorAll<HTMLElement>('.log-line .log-text')].filter((el) => el.textContent!.includes(sentence))

test('choosing Enforce writes that id only, then re-reads the file', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('NET-042')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(fake.callsOf('set_beta_choice')).toEqual([{ dir: '/game', id: 'NET-042', choice: 'enforce' }])
  expect(fake.callsOf('beta_states').length).toBeGreaterThan(1)
})

test('a table under the panel title: protection, mode and last session columns', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const panel = within(host).getByRole('heading', { name: en['labs.title'] }).closest('section')!
  expect(text(panel.querySelector('.panel-head'))).toContain(en['labs.intro'])
  expect([...panel.querySelectorAll('th')].map(text)).toEqual([en['labs.colProtection'], en['labs.colMode'], en['labs.colLast']])
  const cell = rowOf(host)('STEAM-034').querySelector<HTMLElement>('td')!
  expect(text(cell.querySelector('.labs-id'))).toBe('STEAM-034')
  expect(cell.querySelector<HTMLElement>('.labs-name')!.compareDocumentPosition(cell.querySelector('.labs-id')!) & 4).toBe(4)
  expect(cell.querySelector<HTMLElement>('.labs-id')!.style.fontFamily).toBe('var(--mantine-font-family-monospace)')
})

test('the mode is a two-segment radiogroup named by the protection', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const group = within(rowOf(host)('NET-042')).getByRole('radiogroup')
  expect(
    group
      .getAttribute('aria-labelledby')!
      .split(' ')
      .map((i) => text(host.ownerDocument.getElementById(i)!)),
  ).toEqual([en['labs.name.NET-042']])
  expect(
    within(group)
      .getAllByRole('radio')
      .map((r) => nth((r as HTMLInputElement).labels ?? [], 0).textContent),
  ).toEqual([en['labs.observe'], en['labs.enforce']])
})

test("the last session shows the nonzero counts, else the mode's verb with 0, else a dash for an off row", async () => {
  const { host } = await mountApp({
    state: STATES.full,
    located: '/game',
    lastSession: CHECKED([
      { id: 'NET-042', blocked: 0, would: 2, recorded: 0 },
      { id: 'STEAM-034', blocked: 3, would: 1, recorded: 0 },
    ]),
    overrides: { beta_states: () => BETAS({ 'NET-042': 'observe', 'STEAM-034': 'enforce', 'STEAM-027': 'off' }) },
  })
  await openLabs(host)
  expect(lastOf(host, 'NET-042')).toBe('would block 2')
  expect(lastOf(host, 'STEAM-034')).toBe('blocked 3, would block 1')
  expect(lastOf(host, 'STEAM-027')).toBe('— ' + en['labs.lastNone'])
})

test('a beta that wrote no line reads 0 under its current mode', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    located: '/game',
    lastSession: CHECKED([]),
    overrides: { beta_states: () => BETAS({ 'NET-042': 'observe', 'STEAM-034': 'enforce', 'STEAM-027': 'observe' }) },
  })
  await openLabs(host)
  expect(lastOf(host, 'NET-042')).toBe('would block 0')
  expect(lastOf(host, 'STEAM-034')).toBe('blocked 0')
})

test('a recorder shows what it recorded, and an uncounted beta a dash', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game', lastSession: CHECKED([{ id: 'STEAM-037', blocked: 0, would: 0, recorded: 7 }]) })
  await openLabs(host)
  expect(lastOf(host, 'STEAM-037')).toBe('recorded 7')
  expect(lastOf(host, 'STEAM-040')).toBe('recorded 0')
  expect(lastOf(host, 'CFG-017')).toBe('— ' + en['labs.lastNone'])
})

test('the script file recorder is listed and its tip says it blocks nothing', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  expect(rowOf(host)('STEAM-035').textContent).toContain(en['labs.name.STEAM-035'])
  expect(en['labs.tip.STEAM-035']).toContain('Enforce blocks nothing')
})

test('the map data recorder is listed and its tip says it blocks nothing', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  expect(rowOf(host)('STEAM-037').textContent).toContain(en['labs.name.STEAM-037'])
  expect(en['labs.tip.STEAM-037']).toContain('Enforce blocks nothing')
})

test('with no checked session every last session is a dash', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  for (const id of ['NET-042', 'STEAM-034', 'STEAM-027']) {
    expect(lastOf(host, id)).toBe('— ' + en['labs.lastNone'])
    expect(rowOf(host)(id).querySelector<HTMLElement>('td:last-child [aria-hidden="true"]')!.textContent).toBe('—')
  }
})

test('an off line shows read-only, with no choice offered', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      beta_states: () => [
        { id: 'NET-042', mode: 'observe', from: 'default', locked: false, counts: 'blocks' },
        { id: 'STEAM-034', mode: 'observe', from: 'default', locked: false, counts: 'blocks' },
        { id: 'STEAM-027', mode: 'off', from: 'id', locked: true, counts: 'blocks' },
      ],
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  expectAbsent(within(row('STEAM-027')).queryByRole('radio'))
  expect(text(row('STEAM-027').querySelector<HTMLElement>('.mantine-Badge-root')!)).toBe(en['labs.offInConf'])
  expect((within(row('NET-042')).getByRole('radio', { name: en['labs.observe'] }) as HTMLInputElement).checked).toBe(true)
})

test('each row is named in words and has an InfoTip', async () => {
  const { host } = await mountApp({ state: STATES.full, located: '/game' })
  await openLabs(host)
  const row = rowOf(host)
  expect(row('NET-042').textContent).toContain(en['labs.name.NET-042'])
  within(row('NET-042')).getByRole('button', { name: /more about/i })
  for (const id of ['STEAM-034', 'STEAM-027']) expect(row(id).textContent).toContain(en[('labs.name.' + id) as keyof typeof en] as string)
})

test('a failed write is one sentence and the radios show the file, not the click', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      set_beta_choice: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  await user.click(within(row('STEAM-034')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(fake.callsOf('set_beta_choice')).toHaveLength(1)
  expect(errorLinesOf(host, en['error.ACCESS_DENIED'])).toHaveLength(1)
  expect(errorLinesOf(host, en['labs.name.STEAM-034'])).toHaveLength(1)
  expect((within(row('STEAM-034')).getByRole('radio', { name: en['labs.observe'] }) as HTMLInputElement).checked).toBe(true)
  expect((within(row('STEAM-034')).getByRole('radio', { name: en['labs.enforce'] }) as HTMLInputElement).checked).toBe(false)
})

const modeShown = (row: HTMLElement) => ({
  checked: within(row)
    .getAllByRole('radio')
    .filter((r) => (r as HTMLInputElement).checked)
    .map((r) => (r as HTMLInputElement).value),
  drawn: [...row.querySelectorAll<HTMLElement>('.labs-seg-label[data-active]')].map(text),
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

test('after a failed write the checked radio and the drawn segment agree', async () => {
  const { host } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      set_beta_choice: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  const before = modeShown(row('STEAM-034'))
  await user.click(within(row('STEAM-034')).getByRole('radio', { name: en['labs.enforce'] }))
  await settle()
  expect(modeShown(row('STEAM-034'))).toEqual(before)
  expect(before.checked).toEqual(['observe'])
})

test('a choice made while one is being written is ignored, and the next one after it is written', async () => {
  let release: (ok: boolean) => void = () => {}
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      set_beta_choice: () =>
        new Promise((r) => {
          release = r
        }),
    },
  })
  await openLabs(host)
  const row = rowOf(host)
  const enforce = (id: string) => user.click(within(row(id)).getByRole('radio', { name: en['labs.enforce'] }))
  await enforce('NET-042')
  await enforce('STEAM-034')
  expect(fake.callsOf('set_beta_choice').map((c) => c.id)).toEqual(['NET-042'])
  await act(async () => release(true))
  await settle()
  await enforce('STEAM-034')
  expect(fake.callsOf('set_beta_choice').map((c) => c.id)).toEqual(['NET-042', 'STEAM-034'])
})

test('a failed write does not block the next one', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      set_beta_choice: () => {
        throw 'ACCESS_DENIED'
      },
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

test('Labs is locked without a game folder', async () => {
  const { host, backend: fake } = await mountApp({ state: STATES.notGameDir, located: '/x' })
  await openLabs(host)
  const panel = within(host).getByRole('tabpanel')
  expectAbsent(within(panel).queryByRole('radio'))
  expectAbsent(panel.querySelector('table'))
  expect(panel.textContent.split(en['settings.notGameFolder']).length - 1).toBe(1)
  expect(fake.callsOf('beta_states')).toHaveLength(0)
  expect(fake.callsOf('set_beta_choice')).toHaveLength(0)
})

test('an unreadable conf is one sentence and offers no choice', async () => {
  const { host, backend: fake } = await mountApp({
    state: STATES.full,
    located: '/game',
    overrides: {
      beta_states: () => {
        throw 'ACCESS_DENIED'
      },
    },
  })
  await openLabs(host)
  expectAbsent(within(within(host).getByRole('tabpanel')).queryByRole('radio'))
  expect(errorLinesOf(host, en['error.ACCESS_DENIED'])).toHaveLength(1)
  expect(fake.callsOf('set_beta_choice')).toHaveLength(0)
})

test("a write that finishes after the folder changed does not show the old folder's modes", async () => {
  let release: (ok: boolean) => void = () => {}
  const fake = fakeBackend()
  fake.on('beta_states', ({ dir }: { dir: string }) => BETAS({ 'NET-042': dir === '/a' ? 'enforce' : 'observe' }))
  fake.on(
    'set_beta_choice',
    () =>
      new Promise((r) => {
        release = r
      }),
  )
  let setDir: (dir: string) => void = () => {}
  function Host() {
    const [dir, set] = useState('/a')
    setDir = set
    return <LabsPane dir={dir} reloadKey={0} log={() => {}} />
  }
  const host = mount(<Host />)
  await settle()
  await user.click(within(rowOf(host)('NET-042')).getByRole('radio', { name: en['labs.observe'] }))
  await act(async () => setDir('/b'))
  await settle()
  await act(async () => release(true))
  await settle()
  expect((within(rowOf(host)('NET-042')).getByRole('radio', { name: en['labs.observe'] }) as HTMLInputElement).checked).toBe(true)
  expect(fake.callsOf('beta_states').map((c) => c.dir)).toEqual(['/a', '/b'])
})
