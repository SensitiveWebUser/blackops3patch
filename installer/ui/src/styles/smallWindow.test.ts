// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { mediaBlock, rule, readCss } from '../testing/css'

test('forced colours mark the selected tab without colour', async () => {
  const forced = mediaBlock(await readCss('styles/base.css'), '(forced-colors: active)')
  const sel = rule(forced, '.ui-tab[aria-selected="true"]')
  expect(sel).toMatch(/border-bottom:\s*[2-9]px solid Highlight/)
  expect(sel).toMatch(/font-weight:\s*[6-9]00/)
})

test('forced colours give an enabled filled button a system colour pair, and leave disabled ones GrayText', async () => {
  const forced = mediaBlock(await readCss('styles/base.css'), '(forced-colors: active)')
  const filled = rule(forced, '.ui-button[data-variant="filled"]:not(:disabled, [data-disabled])')
  expect(filled).toMatch(/(?:^|[;\s])color:\s*ButtonText;/)
  expect(filled).toMatch(/background-color:\s*ButtonFace;/)
  expect(filled).not.toMatch(/forced-color-adjust/)
})

test('forced colours outline every switch, fill only an on switch that can be used, and grey the thumb of a locked one', async () => {
  const forced = mediaBlock(await readCss('styles/base.css'), '(forced-colors: active)')
  expect(rule(forced, '.ui-switch-track')).toMatch(/border:\s*1px solid CanvasText/)
  expect([...forced.matchAll(/([^{}]+) \{[^}]*background: Highlight(?:Text)?;/g)].map(([, sel = '']) => sel.trim())).toEqual([
    '.ui-switch-input:checked:not(:disabled) + .ui-switch-track',
    '.ui-switch-input:checked:not(:disabled) + .ui-switch-track > .ui-switch-thumb',
  ])
  expect(rule(forced, '.ui-switch-input:disabled + .ui-switch-track > .ui-switch-thumb')).toMatch(/background:\s*GrayText/)
})

test('with reduced motion an endless animation stops instead of running at full speed', async () => {
  const reduced = mediaBlock(await readCss('styles/base.css'), '(prefers-reduced-motion: reduce)')
  expect(reduced).toMatch(/animation-duration:\s*1ms !important/)
  expect(reduced).toMatch(/animation-iteration-count:\s*1 !important/)
})

test('a button never shrinks below its own label', async () => {
  expect(rule(await readCss('mantine/bridge.css'), '.ui-button')).toMatch(/flex-shrink:\s*0/)
})

test('text boxes, unselected radios and off switches share the 3:1 line; a locked switch has colours of its own', async () => {
  const bridge = await readCss('mantine/bridge.css')
  expect(rule(bridge, '.ui-input[data-variant="default"]:not([data-error])')).toMatch(/--input-bd:\s*var\(--control-line\)/)
  expect(rule(bridge, '.ui-radio:not(:checked)')).toMatch(/border-color:\s*var\(--control-line\)/)
  expect(rule(bridge, '.ui-switch-input:not(:checked, :disabled) + .ui-switch-track')).toMatch(/--switch-bg:\s*var\(--control-line\)/)
  expect(rule(bridge, '.ui-switch-input:disabled + .ui-switch-track')).toMatch(/--switch-bg:\s*var\(--surface-2\)/)
})

test('notices take their own height from the page, so they cover no control at any size', async () => {
  const css = await readCss('ui/Notices.css')
  expect(rule(css, '.notices[data-position="bottom-center"]')).toMatch(/position:\s*static/)
  expect(css).not.toMatch(/@media|nowrap|ellipsis|overflow/)
  const layout = await readCss('styles/layout.css')
  expect(rule(layout, '.app')).toMatch(/flex-direction:\s*column/)
  for (const frame of ['.app-main', '.scroll-frame']) {
    expect(rule(layout, frame)).toMatch(/flex:\s*1/)
    expect(rule(layout, frame)).toMatch(/min-height:\s*0/)
  }
})

test('a scrolling frame contains the absolutely placed boxes inside it and reserves the scrollbar gutter', async () => {
  const frame = rule(await readCss('styles/layout.css'), '.scroll-frame')
  expect(frame).toMatch(/position:\s*relative/)
  expect(frame).toMatch(/scrollbar-gutter:\s*stable/)
})

test('a setup step not yet reached is dimmed by colour, not opacity', async () => {
  expect(await readCss('features/setup/SetupStepper.css')).not.toMatch(/opacity\s*:/)
})
