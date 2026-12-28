// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { Panel, PanelRow, PanelTable } from './Panel'
import { SwitchField } from './Fields'
import { within } from '../testing/render'
import { useDom, text, expectAbsent, nth } from '../testing/dom'
import { mediaBlock, rule, readCss } from '../testing/css'

const { mount, user } = useDom()

test('Panel is a region named by its title heading, with its actions beside the title', () => {
  const host = mount(
    <Panel title="Debugging" actions={<button type="button">Copy diagnostics</button>}>
      <p>body</p>
    </Panel>,
  )
  const heading = within(host).getByRole('heading', { name: 'Debugging' })
  const section = host.querySelector<HTMLElement>('section')!
  expect(section.getAttribute('aria-labelledby')).toBe(heading.id)
  expectAbsent(heading.querySelector('button'))
  expect(heading.parentElement!.contains(within(host).getByRole('button', { name: 'Copy diagnostics' }))).toBe(true)
  expect(text(host.querySelector('section > p'))).toBe('body')
})

test('Panel info puts an (i) beside the title, outside the heading, named for the title', async () => {
  const host = mount(
    <Panel title="Mod library answers" info="Answers given in the game.">
      <span />
    </Panel>,
  )
  const heading = within(host).getByRole('heading', { name: 'Mod library answers' })
  const tip = within(host).getByRole('button', { name: 'More about Mod library answers' })
  expect(heading.contains(tip)).toBe(false)
  expect(heading.parentElement!.contains(tip)).toBe(true)
  expect(heading.compareDocumentPosition(tip) & 4).toBe(4)
  await user.hover(tip)
  expect(host.textContent).toContain('Answers given in the game.')
})

test('Panel without actions renders only the title in its head', () => {
  const host = mount(
    <Panel title="Online">
      <span />
    </Panel>,
  )
  expect(within(host).getByRole('heading', { name: 'Online' }).parentElement!.children.length).toBe(1)
})

test('PanelRow is a group named by its label, with the info icon after the label and before the content', () => {
  const host = mount(
    <PanelRow label="Patch files" info="What is installed.">
      <button>Repair</button>
    </PanelRow>,
  )
  const group = within(host).getByRole('group', { name: 'Patch files' })
  const tip = within(group).getByRole('button', { name: 'More about Patch files' })
  const label = host.querySelector<HTMLElement>('.row-label')!
  expect(label.compareDocumentPosition(tip) & 4).toBe(4)
  expect(tip.compareDocumentPosition(within(group).getByRole('button', { name: 'Repair' })) & 4).toBe(4)
  expect(label.contains(tip)).toBe(false)
})

test('PanelTable renders its column headings and rows', () => {
  const host = mount(
    <PanelTable
      columns={[
        { key: 'file', label: 'File' },
        { key: 'act', label: 'Actions', align: 'end' },
      ]}
      rows={[
        { id: 'a', file: 'blackops3patch.log', act: <button type="button">Show</button> },
        { id: 'b', file: 'crash.log', act: null },
      ]}
      empty="No logs yet."
    />,
  )
  expect([...host.querySelectorAll('th')].map((th) => th.textContent)).toEqual(['File', 'Actions'])
  expect([...host.querySelectorAll('th')].map((th) => th.getAttribute('scope'))).toEqual(['col', 'col'])
  const rows = host.querySelectorAll<HTMLElement>('tbody tr')
  expect(rows.length).toBe(2)
  expect(nth(rows, 0).querySelector<HTMLElement>('td')!.textContent).toBe('blackops3patch.log')
  for (const cell of [nth(host.querySelectorAll('th'), 1), nth(nth(rows, 0).querySelectorAll('td'), 1)]) {
    expect(cell.style.textAlign).toBe('end')
    expect(cell.style.whiteSpace).toBe('nowrap')
  }
  expect(nth(rows, 0).querySelector<HTMLElement>('td')!.style.whiteSpace).toBe('')
  expect(nth(rows, 0).querySelector<HTMLElement>('td')!.style.overflowWrap).toBe('anywhere')
  expect(host.textContent).not.toContain('No logs yet.')
})

test('PanelTable shows the empty line when there are no rows', () => {
  const host = mount(
    <PanelTable
      columns={[
        { key: 'file', label: 'File' },
        { key: 'x', label: 'X' },
      ]}
      rows={[]}
      empty="No logs yet."
    />,
  )
  const cells = host.querySelectorAll<HTMLElement>('tbody td')
  expect(cells.length).toBe(1)
  expect(nth(cells, 0).textContent).toBe('No logs yet.')
  expect(nth(cells, 0).getAttribute('colspan')).toBe('2')
})

test('CSS: the row label column is 176px, and a switch sits in the control column like any other control', async () => {
  expect(rule(await readCss('ui/Panel.css'), '.panel-row')).toMatch(/grid-template-columns:\s*176px minmax\(0, 1fr\)/)
  expect(rule(await readCss('ui/Panel.css'), '.row-body')).toMatch(/grid-area:\s*ctl/)
  const host = mount(<SwitchField row label="Debug log" checked={false} />)
  expect(within(host).getByRole('switch', { name: 'Debug log' }).closest('.panel-row > .row-body')).not.toBeNull()
})

test('CSS: at 480px and below a panel row stacks into one column', async () => {
  const small = mediaBlock(await readCss('ui/Panel.css'), '(max-width: 480px)')
  expect(rule(small, '.panel-row')).toMatch(/grid-template-columns:\s*minmax\(0, 1fr\)/)
  expect(rule(small, '.panel-row')).toMatch(/grid-template-areas:\s*"label" "ctl"/)
})

test('CSS: forced colours draw the switch with system colours', async () => {
  const forced = mediaBlock(await readCss('styles/base.css'), '(forced-colors: active)')
  expect(rule(forced, '.ui-switch-track')).toMatch(/border:\s*1px solid CanvasText/)
  expect(rule(forced, '.ui-switch-input:checked + .ui-switch-track')).toMatch(/background:\s*Highlight/)
})
