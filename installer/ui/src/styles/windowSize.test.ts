// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { rule } from '../testing/css'

const read = (rel: string) => Bun.file(new URL('../../../' + rel, import.meta.url)).text()

async function mainWindow() {
  const conf = JSON.parse(await read('src-tauri/tauri.conf.json'))
  return conf.app.windows.find((w: { label: string }) => w.label === 'main')
}

test('the window opens at 600x540, centred, and stays between 420x400 and 900x800', async () => {
  const w = await mainWindow()
  expect([w.width, w.height]).toEqual([600, 540])
  expect([w.minWidth, w.minHeight]).toEqual([420, 400])
  expect([w.maxWidth, w.maxHeight]).toEqual([900, 800])
  expect(w.resizable).toBe(true)
  expect(w.center).toBe(true)
})

test('the window cannot be maximised on Windows', async () => {
  expect((await mainWindow()).maximizable).toBe(false)
})

test('the window-state plugin remembers the position only', async () => {
  const src = await read('src-tauri/src/main.rs')
  const flags = src.match(/\.with_state_flags\(([^)]*)\)/)
  expect(flags).not.toBeNull()
  expect(flags?.[1]?.replace(/\s+/g, '').replace(/,$/, '')).toMatch(/^(?:[A-Za-z_][\w]*::)*StateFlags::POSITION$/)
})

test('the pane columns are capped near 760px and centred', async () => {
  const layout = await read('ui/src/styles/layout.css')
  const pane = rule(layout, '.tabpanel > *')
  expect(pane).toMatch(/max-width:\s*760px/)
  expect(pane).toMatch(/margin-inline:\s*auto/)
})
