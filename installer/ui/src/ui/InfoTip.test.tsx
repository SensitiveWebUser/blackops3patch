// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { act, fireEvent, render, screen, waitFor } from '../testing/render'
import { useDom, expectAbsent, expectSame } from '../testing/dom'
import InfoTip from './InfoTip'

const { user } = useDom()

const setup = () => {
  const view = render(
    <>
      <InfoTip topic="Password">Case-sensitive.</InfoTip>
      <button type="button">Next</button>
    </>,
  )
  const btn = screen.getByRole('button', { name: 'More about Password' })
  return { user, view, btn }
}

test('closed: a button named after the topic, with no text in the page', () => {
  const { view, btn } = setup()
  expect(btn.getAttribute('type')).toBe('button')
  expect(btn.hasAttribute('title')).toBe(false)
  expect(btn.hasAttribute('aria-describedby')).toBe(false)
  expect(view.container.textContent).not.toContain('Case-sensitive.')
})

test("keyboard focus opens it as the button's description; Escape closes it and keeps focus", async () => {
  const { user, btn } = setup()
  await user.tab()
  expectSame(document.activeElement, btn)
  const tip = screen.getByRole('tooltip')
  expect(tip.textContent).toBe('Case-sensitive.')
  expect(btn.getAttribute('aria-describedby')).toBe(tip.id)
  await user.keyboard('{Escape}')
  expectAbsent(screen.queryByRole('tooltip'))
  expectSame(document.activeElement, btn)
})

test('tabbing away closes it', async () => {
  const { user } = setup()
  await user.tab()
  screen.getByRole('tooltip')
  await user.tab()
  expectAbsent(screen.queryByRole('tooltip'))
})

test('hover opens it and Escape closes it', async () => {
  const { user, btn } = setup()
  await user.hover(btn)
  expect(screen.getByRole('tooltip').textContent).toBe('Case-sensitive.')
  await user.keyboard('{Escape}')
  expectAbsent(screen.queryByRole('tooltip'))
})

test('a click does not pin it: leaving closes it', async () => {
  const { user, btn } = setup()
  await user.click(btn)
  await user.unhover(btn)
  await waitFor(() => expectAbsent(screen.queryByRole('tooltip')))
})

test('a tap opens it on touch', async () => {
  const { btn } = setup()
  await act(async () => {
    fireEvent.pointerEnter(btn, { pointerType: 'touch' })
    fireEvent.mouseEnter(btn)
  })
  expect(screen.getByRole('tooltip').textContent).toBe('Case-sensitive.')
})

function sizePx(value: string) {
  const rem = /^calc\(([\d.]+)rem \* var\(--mantine-scale\)\)$/.exec(value)?.[1]
  const px = /^([\d.]+)px$/.exec(value)?.[1]
  return rem ? Number(rem) * 16 : px ? Number(px) : NaN
}

test('the target is at least 24px and shows the info icon, hidden from assistive tech', () => {
  const { btn } = setup()
  expect(sizePx(btn.style.getPropertyValue('--ai-size'))).toBeGreaterThanOrEqual(24)
  const icon = btn.querySelector('svg')!
  expect(icon.classList.contains('tabler-icon-info-circle')).toBe(true)
  expect(icon.getAttribute('aria-hidden')).toBe('true')
  expect(btn.textContent).toBe('')
})
