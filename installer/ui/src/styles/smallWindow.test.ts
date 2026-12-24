// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { mediaBlock, rule, readCss, readTokens } from '../testing/css'

function bottomPadding(decls: string) {
  const own = decls.match(/padding-bottom:\s*([^;]+);/)?.[1]
  if (own) return own.trim()
  const short = decls.match(/(?:^|[;\s])padding:\s*([^;]+);/)?.[1]
  if (!short) return null
  const v = short.trim().split(/\s+/)
  return v.length >= 3 ? v[2] : v[0]
}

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

test('notifications sit above the footer at every size', async () => {
  const css = await readCss('ui/ActivityNotifications.css')
  expect(rule(css, '.notify-root[data-position^="bottom"]')).toMatch(/bottom:\s*calc\(var\(--footbar-h\)/)
  expect(css).not.toMatch(/\.notify-root\s*\{/)
  expect((await readTokens()).light['--footbar-h']).toMatch(/^\d+px$/)
})

test('in the smallest window notifications sit under the tab bar, and the pane starts below them', async () => {
  const small = mediaBlock(await readCss('ui/ActivityNotifications.css'), '(max-width: 480px)')
  expect(rule(small, '.notify-root[data-position="top-center"]')).toMatch(/top:\s*calc\(var\(--tabbar-h\)/)
  const pane = rule(small, 'body:has(.notify-root .ui-notification) :is(.tabpanel, .setup-frame)')
  expect(pane).toMatch(/margin-top:\s*calc\(var\(--notify-h\)/)
  expect(pane).not.toMatch(/padding-top/)
  const tokens = (await readTokens()).light
  expect(tokens['--tabbar-h']).toMatch(/^\d+px$/)
  expect(tokens['--notify-h']).toMatch(/^\d+px$/)
})

test('in the smallest window the footer drops its version while Choose folder is shown', async () => {
  const small = mediaBlock(await readCss('styles/layout.css'), '(max-width: 480px)')
  expect(rule(small, '.footbar:has(.foot-fix) > .foot-version')).toMatch(/display:\s*none/)
})

test('forced colours keep the footer status marker visible', async () => {
  const forced = mediaBlock(await readCss('styles/base.css'), '(forced-colors: active)')
  expect(rule(forced, '.foot-dot')).toMatch(/border:\s*1px solid CanvasText/)
})

test('the footer keeps each part of the log toggle on one line', async () => {
  expect(rule(await readCss('ui/StatusLog.css'), '.log-summary > span')).toMatch(/white-space:\s*nowrap/)
})

test('the controls of a row wrap in a small window', async () => {
  const small = mediaBlock(await readCss('ui/Panel.css'), '(max-width: 480px)')
  expect(rule(small, '.row-ctl')).toMatch(/flex-wrap:\s*wrap/)
})

test('the setup flow keeps no spare space below its last step, so step 3 fits under an open step 2 at 540 high', async () => {
  const css = await readCss('features/setup/SetupStepper.css')
  expect(bottomPadding(rule(css, '.setup'))).toBe('0')
})

test('the scrolling tab panel is the containing block of the absolutely placed boxes inside it', async () => {
  expect(rule(await readCss('styles/layout.css'), '.tabpanel')).toMatch(/position:\s*relative/)
})

test('both scrolling frames reserve the scrollbar gutter', async () => {
  expect(rule(await readCss('styles/layout.css'), '.tabpanel')).toMatch(/scrollbar-gutter:\s*stable/)
  expect(rule(await readCss('features/setup/SetupStepper.css'), '.setup-frame')).toMatch(/scrollbar-gutter:\s*stable/)
})

test('a setup step not yet reached is dimmed by colour, not opacity', async () => {
  expect(await readCss('features/setup/SetupStepper.css')).not.toMatch(/opacity\s*:/)
})
