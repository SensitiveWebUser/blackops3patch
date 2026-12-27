// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, mock } from 'bun:test'
import ModAnswersPanel from './ModAnswersPanel'
import en from '../../i18n/en'
import { setLocale } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, nth } from '../../testing/dom'

const { mount, settle, user } = useDom()

const A = 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'
const B = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855'
const TWO = [
  { sha256: A, answer: 'allow', name: 'x.dll' },
  { sha256: B, answer: 'deny', name: '' },
]
const NOW = Date.now()

function setup(extra = {}) {
  const props = {
    answers: TWO,
    modifiedMs: NOW - 3 * 86_400_000,
    confirm: mock(async () => false),
    onClear: mock(() => {}),
    onClearAll: mock(() => {}),
    onCopyHash: mock(async () => true),
    ...extra,
  }
  setLocale('en')
  return { props, host: mount(<ModAnswersPanel {...props} />) }
}

const titleBar = (host: HTMLElement) => host.querySelector<HTMLElement>('.panel-head')!

test('a panel titled Mod library answers, with an (i) on the title', async () => {
  const { host } = setup()
  within(host).getByRole('heading', { name: en['mods.title'] })
  await user.hover(within(titleBar(host)).getByRole('button', { name: `More about ${en['mods.title']}` }))
  expect(host.textContent).toContain(en['mods.info'])
})

test('one table row per answer: the file name in mono, then the answer badge', () => {
  const { host } = setup()
  expect([...host.querySelectorAll('th')].map((th) => th.textContent)).toEqual([en['mods.library'], en['mods.answer'], en['mods.actions']])
  const rows = [...host.querySelectorAll<HTMLElement>('tbody tr')]
  expect(rows.length).toBe(2)
  const cells = (r: HTMLElement) => [...r.querySelectorAll('td')]
  const file = nth(cells(nth(rows, 0)), 0).querySelector<HTMLElement>('.mod-file')!
  expect(file.textContent).toBe('x.dll')
  expect(file.style.fontFamily).toBe('var(--mantine-font-family-monospace)')
  expect(nth(cells(nth(rows, 1)), 0).textContent).toBe(en['mods.unnamed'])
  const badges = rows.map((r) => nth(cells(r), 1).querySelector<HTMLElement>('.mantine-Badge-root')!)
  expect(badges.map((b) => b.textContent)).toEqual([en['mods.allowed'], en['mods.denied']])
  expect(badges.map((b) => b.style.getPropertyValue('--badge-color'))).toEqual(['var(--ok-text)', 'var(--text-2)'])
  expect(host.textContent.includes(A)).toBe(false)
})

test('Forget and Copy hash sit on each row, named for its file', async () => {
  const { props, host } = setup()
  const row = host.querySelector<HTMLElement>('tbody tr')!
  const forget = within(row).getByRole('button', { name: 'Forget x.dll' })
  expect(forget.textContent).toBe(en['mods.forget'])
  expect(row.querySelector<HTMLElement>('.mod-actions')!.style.getPropertyValue('--group-wrap')).toBe('wrap')
  await user.click(forget)
  expect(props.onClear).toHaveBeenCalledWith(A)
  await user.click(within(host).getByRole('button', { name: `Copy hash of ${en['mods.unnamed']}` }))
  await settle()
  expect(props.onCopyHash).toHaveBeenCalledWith(B)
})

test('Clear all is in the title bar, asks first and does nothing on cancel', async () => {
  const { props, host } = setup()
  const clearAll = within(titleBar(host)).getByRole('button', { name: en['mods.clearAll'] })
  await user.click(clearAll)
  await settle()
  expect(props.confirm).toHaveBeenCalledWith('Forget all 2 answers? The game will ask again.')
  expect(props.onClearAll).not.toHaveBeenCalled()
  props.confirm.mockResolvedValue(true)
  await user.click(clearAll)
  await settle()
  expect(props.onClearAll).toHaveBeenCalledTimes(1)
})

test('one answer is asked about in the singular', async () => {
  const { props, host } = setup({ answers: [TWO[0]] })
  await user.click(within(host).getByRole('button', { name: en['mods.clearAll'] }))
  await settle()
  expect(props.confirm).toHaveBeenCalledWith('Forget the 1 answer? The game will ask again.')
})

test('says once when the file last changed, and nothing when that is unknown', () => {
  const { host } = setup()
  expect(host.textContent.split('Last changed 3 days ago').length - 1).toBe(1)
  expect(setup({ modifiedMs: null }).host.textContent).not.toContain('Last changed')
})

test('the panel never offers to allow', () => {
  const { host } = setup()
  expect(
    within(host)
      .getAllByRole('button')
      .some((b) => /allow/i.test(b.textContent)),
  ).toBe(false)
})

test('no answers: the empty line under the headings, and no Clear all', () => {
  const { host } = setup({ answers: [] })
  const cells = host.querySelectorAll<HTMLElement>('tbody td')
  expect([...cells].map((td) => td.textContent)).toEqual([en['mods.empty']])
  expect(nth(cells, 0).getAttribute('colspan')).toBe('3')
  expectAbsent(within(host).queryByRole('button', { name: en['mods.clearAll'] }))
  expect(host.textContent).not.toContain('Last changed')
})

test.each([
  ['mods', true],
  ['install', false],
])('busy with %s disables Forget and Clear all; spinner %p', (busy, spins) => {
  const { host } = setup({ busy })
  for (const name of ['Forget x.dll', en['mods.clearAll']]) {
    const b = within(host).getByRole<HTMLButtonElement>('button', { name })
    expect([b.disabled, b.hasAttribute('data-loading')]).toEqual([true, spins])
  }
})
