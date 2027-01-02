// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { TextInput } from '@mantine/core'
import { SwitchField } from './Fields'
import { Row } from './Panel'
import { within } from '../testing/render'
import { useDom, expectAbsent, describedTexts } from '../testing/dom'

const { mount, user } = useDom()

test('SwitchField is a native checkbox with role=switch, named by its label alone, its hint the description', async () => {
  const changes: boolean[] = []
  const host = mount(<SwitchField label="Friends only" hint="Forced on." checked={false} onValueChange={(v) => changes.push(v)} />)
  const sw = within(host).getByRole('switch', { name: 'Friends only' }) as HTMLInputElement
  expect(sw.type).toBe('checkbox')
  expect(sw.hasAttribute('aria-checked')).toBe(false)
  expect(describedTexts(sw)).toEqual(['Forced on.'])
  await user.click(sw)
  expect(changes).toEqual([true])
})

test('SwitchField merges a caller aria-describedby with its hint', () => {
  const host = mount(
    <>
      <p id="why">Why</p>
      <SwitchField label="Start" hint="Hint" aria-describedby="why" checked={false} />
    </>,
  )
  const ids = within(host).getByRole('switch', { name: 'Start' }).getAttribute('aria-describedby')?.split(' ') ?? []
  expect(ids).toContain('why')
  expect(ids).toHaveLength(2)
})

test('a hint-less switch has no aria-describedby, and checked follows the prop', () => {
  const off = mount(<SwitchField label="Plain" checked={false} />)
  expect(within(off).getByRole('switch', { name: 'Plain' }).hasAttribute('aria-describedby')).toBe(false)
  const on = mount(<SwitchField label="Plain" checked />)
  expect((within(on).getByRole('switch', { name: 'Plain' }) as HTMLInputElement).checked).toBe(true)
})

test('the tip sits outside the switch label, so clicking it never toggles', async () => {
  const changes: boolean[] = []
  const host = mount(<SwitchField label="Friends only" info="Your friends can join." checked={false} onValueChange={(v) => changes.push(v)} />)
  const tip = within(host).getByRole('button', { name: 'More about Friends only' })
  expectAbsent(tip.closest('label'))
  await user.click(tip)
  expect(changes).toEqual([])
})

test('Row names its control with its own label and keeps the tip outside it, before the input', () => {
  const host = mount(
    <Row label="Password" info="Case-sensitive.">
      {(id) => <TextInput id={id} />}
    </Row>,
  )
  const tip = within(host).getByRole('button', { name: 'More about Password' })
  const input = within(host).getByRole('textbox', { name: 'Password' })
  expectAbsent(tip.closest('label'))
  expect(tip.compareDocumentPosition(input) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('the tip follows the label words in the same line, at every width', () => {
  const host = mount(
    <Row label="Folder" info="Where it lives.">
      {(id) => <TextInput id={id} />}
    </Row>,
  )
  const tip = within(host).getByRole('button', { name: 'More about Folder' })
  const label = host.querySelector('label')!
  expect(tip.parentElement).toBe(label.parentElement)
  expect(label.nextElementSibling).toBe(tip)
})

test('Row without info renders no tip', () => {
  const host = mount(<Row label="Folder">{(id) => <TextInput id={id} />}</Row>)
  expectAbsent(host.querySelector('.infotip-btn'))
})

test('the row words name and toggle the switch', async () => {
  const changes: boolean[] = []
  const host = mount(<SwitchField label="Debug log" hint="Slower." info="Writes a trace." checked={false} onValueChange={(v) => changes.push(v)} />)
  within(host).getByRole('switch', { name: 'Debug log' })
  await user.click(host.querySelector<HTMLElement>('.field-label > :first-child')!)
  expect(changes).toEqual([true])
})
