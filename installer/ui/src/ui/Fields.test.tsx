// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { TextInput } from '@mantine/core'
import { Field, SwitchField } from './Fields'
import { within } from '../testing/render'
import { useDom, expectAbsent } from '../testing/dom'

const { mount, user } = useDom()

test('SwitchField is a native checkbox with role=switch, named by its label alone, its hint the description', async () => {
  const changes: boolean[] = []
  const host = mount(<SwitchField label="Friends only" hint="Forced on." checked={false} onValueChange={(v) => changes.push(v)} />)
  const sw = within(host).getByRole('switch', { name: 'Friends only' }) as HTMLInputElement
  expect(sw.type).toBe('checkbox')
  expect(sw.hasAttribute('aria-checked')).toBe(false)
  expect(host.ownerDocument.getElementById(sw.getAttribute('aria-describedby') ?? '')?.textContent).toBe('Forced on.')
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
  const host = mount(<SwitchField label="Friends only" info="Only friends can join." checked={false} onValueChange={(v) => changes.push(v)} />)
  const tip = within(host).getByRole('button', { name: 'More about Friends only' })
  expectAbsent(tip.closest('label'))
  await user.click(tip)
  expect(changes).toEqual([])
})

test('Field names its control with its own label and keeps the tip outside it, before the input', () => {
  const host = mount(
    <Field label="Password" info="Case-sensitive.">
      {(id) => <TextInput id={id} />}
    </Field>,
  )
  const tip = within(host).getByRole('button', { name: 'More about Password' })
  const input = within(host).getByRole('textbox', { name: 'Password' })
  expectAbsent(tip.closest('label'))
  expect(tip.compareDocumentPosition(input) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
})

test('the tip follows the label words in the same line, at every width', () => {
  const host = mount(
    <Field row label="Folder" info="Where it lives.">
      {(id) => <TextInput id={id} />}
    </Field>,
  )
  const tip = within(host).getByRole('button', { name: 'More about Folder' })
  const label = host.querySelector('label')!
  expect(tip.parentElement).toBe(label.parentElement)
  expect(label.nextElementSibling).toBe(tip)
})

test('Field without info renders no tip; row adds the panel-row layout', () => {
  const host = mount(
    <Field row label="Folder">
      {(id) => <TextInput id={id} />}
    </Field>,
  )
  expectAbsent(host.querySelector('.infotip-btn'))
  expect(host.firstElementChild?.classList.contains('panel-row')).toBe(true)
})

test('a switch row has one <label>, its own, and the row words still name and toggle it', async () => {
  const changes: boolean[] = []
  const host = mount(<SwitchField row label="Debug log" hint="Slower." info="Writes a trace." checked={false} onValueChange={(v) => changes.push(v)} />)
  const sw = within(host).getByRole('switch', { name: 'Debug log' }) as HTMLInputElement
  expect(new Set(sw.labels).size).toBe(1)
  await user.click(host.querySelector<HTMLElement>('.field-label > :first-child')!)
  expect(changes).toEqual([true])
})
