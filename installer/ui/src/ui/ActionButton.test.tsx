// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test } from 'bun:test'
import { act, useState } from 'react'
import ActionButton from './ActionButton'
import { Panel } from './Panel'
import { useDom, expectSame } from '../testing/dom'
import { within } from '../testing/render'

const { mount, settle } = useDom()

let set: (state: 'idle' | 'busy' | 'gone') => void
function Demo() {
  const [state, setState] = useState<'idle' | 'busy' | 'gone'>('idle')
  set = setState
  return (
    <Panel title="Answers">
      <input aria-label="Elsewhere" />
      {state !== 'gone' && <ActionButton loading={state === 'busy'}>Forget</ActionButton>}
      <ActionButton>Other</ActionButton>
    </Panel>
  )
}

const active = () => document.activeElement
const go = async (state: Parameters<typeof set>[0]) => {
  await act(async () => set(state))
  await settle()
}
const dropFocus = (host: HTMLElement) =>
  act(() => {
    const elsewhere = within(host).getByRole('textbox', { name: 'Elsewhere' })
    elsewhere.focus()
    elsewhere.blur()
  })

function demo() {
  const host = mount(<Demo />)
  const forget = within(host).getByRole('button', { name: 'Forget' })
  act(() => forget.focus())
  return { host, forget }
}

test('a busy button gets its focus back when its action ends', async () => {
  const { host, forget } = demo()
  await go('busy')
  dropFocus(host)
  expectSame(active(), document.body)
  await go('idle')
  expectSame(active(), forget)
})

test('focus the user has moved meanwhile is left alone', async () => {
  const { host } = demo()
  await go('busy')
  const elsewhere = within(host).getByRole('textbox', { name: 'Elsewhere' })
  act(() => elsewhere.focus())
  await go('idle')
  expectSame(active(), elsewhere)
})

test('a button that never had focus does not take it', async () => {
  const { host } = demo()
  dropFocus(host)
  await go('busy')
  await go('idle')
  expectSame(active(), document.body)
})

test('a button that removes itself leaves focus on its panel heading, never on another button', async () => {
  for (const path of [['gone'], ['busy', 'gone']] as const) {
    const { host } = demo()
    for (const state of path) await go(state)
    expectSame(active(), within(host).getByRole('heading', { name: 'Answers' }))
  }
})
