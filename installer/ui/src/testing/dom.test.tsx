// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { useEffect, useState } from 'react'
import * as ipc from '../lib/ipc'
import { useDom, text, expectAbsent, expectSame, openTab, panelOf } from './dom'
import { fakeBackend } from './fakeBackend'
import { screen, within } from './render'
import { t } from '../i18n'
import { CFG, STATES } from './fixtures'

const { mount, advance, renderHook, mountApp, user } = useDom({ fakeTimers: true })

test('a mounted root is removed after its test (part 1)', () => {
  mount(<p id="left">x</p>)
})
test('a mounted root is removed after its test (part 2)', () => {
  expectAbsent(document.getElementById('left'))
  expect(document.body.children.length).toBe(0)
})

test('advance runs a 750 ms timer without waiting 750 ms', async () => {
  let hit = 0
  setTimeout(() => {
    hit++
  }, 750)
  await advance(749)
  expect(hit).toBe(0)
  await advance(1)
  expect(hit).toBe(1)
})

test('fakeBackend answers start-up commands and records save_config', async () => {
  const { saves, calls } = fakeBackend({ state: STATES.full })
  expect(await ipc.installState('/game')).toEqual(STATES.full)
  await ipc.saveConfig('/game', CFG)
  expect(saves).toEqual([{ dir: '/game', cfg: CFG }])
  expect(calls.map((c) => c.cmd)).toEqual(['install_state', 'save_config'])
  await expect(ipc.uninstall('/game')).rejects.toThrow('unexpected command uninstall')
})

test('a backend is restored after its test even without restore()', async () => {
  await expect(ipc.installState('/game')).rejects.toThrow()
})

test('restore is idempotent and puts back the transport it replaced', async () => {
  const outer = fakeBackend({ state: STATES.foreign })
  const inner = fakeBackend({ state: STATES.full })
  inner.restore()
  inner.restore()
  expect(await ipc.installState('/game')).toEqual(STATES.foreign)
  expect(outer.callsOf('install_state')).toEqual([{ dir: '/game' }])
})

test('restoring the older backend first still puts the original transport back', async () => {
  const a = fakeBackend({ state: STATES.foreign })
  const b = fakeBackend({ state: STATES.full })
  a.restore()
  b.restore()
  await expect(ipc.installState('/game')).rejects.toThrow()
  expect(a.callsOf('install_state')).toEqual([])
  expect(b.callsOf('install_state')).toEqual([])
})

test('callsOf and on: a handler added later wins, and callsOf returns the args in order', async () => {
  const b = fakeBackend()
  b.on('install_state', () => STATES.foreign)
  expect(await ipc.installState('/a')).toEqual(STATES.foreign)
  await ipc.installState('/b')
  expect(b.callsOf('install_state')).toEqual([{ dir: '/a' }, { dir: '/b' }])
  b.on('install', () => {
    throw 'GAME_IS_RUNNING'
  })
  await expect(ipc.install('/a')).rejects.toBe('GAME_IS_RUNNING')
})

test('confirmAnswers queues answers, lastConfirmText records the text, an unplanned confirm rejects', async () => {
  const b = fakeBackend()
  b.confirmAnswers(true, false)
  expect(b.lastConfirmText()).toBeNull()
  expect(await ipc.confirmUser('first?', {})).toBe(true)
  expect(await ipc.confirmUser('second?', {})).toBe(false)
  expect(b.lastConfirmText()).toBe('second?')
  await expect(ipc.confirmUser('third?', {})).rejects.toThrow('unexpected confirm: third?')
})

test('the folder picker returns picked', async () => {
  fakeBackend({ picked: 'D:\\Games\\BO3' })
  expect(await ipc.pickFolder('title')).toBe('D:\\Games\\BO3')
})

test('a radio button has the radio role and is named by its wrapping label', () => {
  const host = mount(
    <div>
      <label>
        <input type="radio" name="g" value="/a" defaultChecked /> /a
      </label>
      <label>
        <input type="radio" name="g" value="/b" /> /b
      </label>
    </div>,
  )
  expect(
    within(host)
      .getAllByRole('radio')
      .map((r) => (r as HTMLInputElement).value),
  ).toEqual(['/a', '/b'])
  expect((within(host).getByRole('radio', { name: '/b' }) as HTMLInputElement).value).toBe('/b')
  expectAbsent(within(host).queryByRole('checkbox'))
})

test('an explicit role wins over the implicit one: a switch-looking checkbox is a switch, not a checkbox', () => {
  const host = mount(
    <div>
      <input type="checkbox" role="switch" id="s" />
      <label htmlFor="s">Debug log</label>
    </div>,
  )
  expect((within(host).getByRole('switch', { name: 'Debug log' }) as HTMLInputElement).type).toBe('checkbox')
  expectAbsent(within(host).queryByRole('checkbox'))
})

test('getByRole finds by implicit role and accessible name, and counts strictly', () => {
  const host = mount(
    <div>
      <button>Save</button>
      <button aria-label="Close">x</button>
      <label>
        Friends only <input type="checkbox" />
      </label>
      <label htmlFor="n">Player name</label>
      <input id="n" />
      <div hidden>
        <button>Save</button>
      </div>
    </div>,
  )
  expect(within(host).getByRole('button', { name: 'Save' }).textContent).toBe('Save')
  expect(within(host).getByRole('button', { name: 'Close' }).textContent).toBe('x')
  expect((within(host).getByRole('checkbox', { name: 'Friends only' }) as HTMLInputElement).type).toBe('checkbox')
  expect(within(host).getByLabelText('Player name').id).toBe('n')
  expect(within(host).getAllByRole('button').length).toBe(2)
  expectAbsent(within(host).queryByRole('link'))
  expect(() => within(host).getByRole('button', { name: /./ })).toThrow('Found multiple elements')
  expect(() => within(host).getByRole('link')).toThrow('Unable to find')
  expect(() => within(host).getAllByRole('link')).toThrow('Unable to find')
  expect(within(host.firstElementChild as HTMLElement).queryByText('Player name')?.tagName).toBe('LABEL')
})

test('aria-labelledby names an element before its own text, and an explicit role wins', () => {
  const host = mount(
    <div>
      <span id="t1">Basic</span>
      <span id="t2">settings</span>
      <div role="tab" aria-labelledby="t1 t2">
        ignored
      </div>
      <a href="#x">Read more</a>
      <a>not a link</a>
    </div>,
  )
  expect(within(host).getByRole('tab', { name: 'Basic settings' }).textContent).toBe('ignored')
  expect(within(host).getAllByRole('link').length).toBe(1)
})

test('text collapses and trims whitespace', () => {
  const host = mount(<p> Friends{'\n'} only </p>)
  expect(text(host.firstChild!)).toBe('Friends only')
})

test('user.type sets the value React sees; tabbing away blurs', async () => {
  let seen = ''
  let left = 0
  const host = mount(
    <input
      aria-label="n"
      onChange={(e) => {
        seen = e.target.value
      }}
      onBlur={() => left++}
    />,
  )
  const el = within(host).getByLabelText('n')
  await user.type(el, 'Al')
  expect(seen).toBe('Al')
  await user.tab()
  expect(left).toBe(1)
})

test('moving focus with a click carries the new target as relatedTarget', async () => {
  let to: unknown = 'unset'
  const host = mount(
    <div>
      <input
        aria-label="a"
        onBlur={(e) => {
          to = e.relatedTarget
        }}
      />
      <button>b</button>
    </div>,
  )
  const b = within(host).getByRole('button', { name: 'b' })
  await user.click(within(host).getByLabelText('a'))
  await user.click(b)
  expectSame(to, b)
})

test('renderHook exposes the latest return value, rerenders, and unmounts', () => {
  let renders = 0
  let cleaned = 0
  const h = renderHook(() => {
    renders++
    const [n] = useState(7)
    useEffect(
      () => () => {
        cleaned++
      },
      [],
    )
    return n
  })
  expect(h.result.current).toBe(7)
  const before = renders
  h.rerender()
  expect(renders).toBe(before + 1)
  h.unmount()
  expect(cleaned).toBe(1)
})

test('expectAbsent throws for a React-rendered node and passes for null', () => {
  const host = mount(
    <div>
      <button aria-label="here">x</button>
    </div>,
  )
  const node = host.querySelector('button')
  let thrown: Error | null = null
  try {
    expectAbsent(node)
  } catch (e) {
    thrown = e as Error
  }
  expect(thrown instanceof Error).toBe(true)
  expect(thrown?.message).toContain('aria-label="here"')
  expectAbsent(host.querySelector('a'))
})

test('expectSame throws for two different React-rendered nodes and passes for one', () => {
  const host = mount(
    <div>
      <button id="one">1</button>
      <button aria-label="two">2</button>
    </div>,
  )
  const [one, two] = host.querySelectorAll('button')
  let thrown: Error | null = null
  try {
    expectSame(one, two)
  } catch (e) {
    thrown = e as Error
  }
  expect(thrown instanceof Error).toBe(true)
  expect(thrown?.message).toContain('<button#one>')
  expect(thrown?.message).toContain('aria-label="two"')
  expectSame(one, host.querySelector('#one'))
})

test('openTab selects a tab by its catalogue name and panelOf finds the panel it controls', async () => {
  const { host } = await mountApp({ state: STATES.full })
  await openTab(user, host, 'advanced')
  expect(
    within(host)
      .getByRole('tab', { name: t('tab.advanced') })
      .getAttribute('aria-selected'),
  ).toBe('true')
  const panel = panelOf(host, 'advanced')
  expect(panel.getAttribute('role')).toBe('tabpanel')
  expect(panel.style.display).toBe('')
  expect(panelOf(host, 'basic').style.display).toBe('none')
})

test('screen and userEvent work under fake timers', async () => {
  let seen = ''
  mount(
    <input
      aria-label="Player name"
      onChange={(e) => {
        seen = e.target.value
      }}
    />,
  )
  await user.type(screen.getByRole('textbox', { name: 'Player name' }), 'Al')
  expect(seen).toBe('Al')
  expectSame(document.activeElement, screen.getByRole('textbox'))
})
