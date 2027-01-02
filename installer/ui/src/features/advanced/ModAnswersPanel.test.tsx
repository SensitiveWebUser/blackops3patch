// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, mock } from 'bun:test'
import ModAnswersPanel from './ModAnswersPanel'
import en from '../../i18n/en'
import { setLocale } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, recordClipboard } from '../../testing/dom'

const { mount, settle, user } = useDom()

const A = 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'
const B = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855'
const TWO = [
  { sha256: A, answer: 'allow', name: 'x.dll' },
  { sha256: B, answer: 'deny', name: '' },
]

function setup(extra = {}) {
  const props = {
    answers: TWO,
    error: undefined,
    onRetry: () => {},
    failure: null,
    busy: null,
    onClear: mock(() => {}),
    onClearAll: mock(() => {}),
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

test('one row per answer: the file name in mono, then the answer in words', () => {
  const { host } = setup()
  const rows = within(host).getAllByRole('group')
  expect(rows.map((r) => r.querySelector('.field-label')!.textContent)).toEqual(['x.dll', en['mods.unnamed']])
  expect(rows.map((r) => r.querySelector('.field-hint')!.textContent)).toEqual([en['mods.allowed'], en['mods.denied']])
  expect(rows.map((r) => r.querySelector('.mono') !== null)).toEqual([true, false])
  expect(host.textContent.includes(A)).toBe(false)
})

test('no answers: the empty line and no Clear all; a list that cannot be read says why instead', () => {
  const { host } = setup({ answers: [] })
  expect(host.textContent).toContain(en['mods.empty'])
  expectAbsent(within(host).queryByRole('button', { name: en['mods.clearAll'] }))
  const unread = setup({ answers: [], error: 'ACCESS_DENIED' }).host
  expect(within(unread).getByRole('alert').textContent).toContain(en['error.ACCESS_DENIED'])
  expect(unread.textContent).not.toContain(en['mods.empty'])
})

test('a failed clear stays in the panel', () => {
  const { host } = setup({ failure: { dir: '/game', action: 'mods', error: 'GAME_IS_RUNNING' } })
  expect(within(host).getByRole('alert').textContent).toBe(`${en['failed.mods']} ${en['error.GAME_IS_RUNNING']}`)
})

test('Forget and Copy hash sit on each row, named for its file', async () => {
  const { props, host } = setup()
  const row = within(host).getByRole('group', { name: 'x.dll' })
  const forget = within(row).getByRole('button', { name: 'Forget x.dll' })
  expect(forget.textContent).toBe(en['mods.forget'])
  await user.click(forget)
  expect(props.onClear).toHaveBeenCalledWith(A)
  const written = recordClipboard()
  await user.click(within(host).getByRole('button', { name: `Copy hash of ${en['mods.unnamed']}` }))
  await settle()
  expect(written).toEqual([B])
})

test('Clear all is in the title bar', async () => {
  const { props, host } = setup()
  await user.click(within(titleBar(host)).getByRole('button', { name: en['mods.clearAll'] }))
  expect(props.onClearAll).toHaveBeenCalledTimes(1)
})

test('the panel never offers to allow', () => {
  const { host } = setup()
  expect(
    within(host)
      .getAllByRole('button')
      .some((b) => /allow/i.test(b.textContent)),
  ).toBe(false)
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
