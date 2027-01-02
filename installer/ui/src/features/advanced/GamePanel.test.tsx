// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import GamePanel from './GamePanel'
import en from '../../i18n/en'
import type { PatchConfig } from '../../lib/ipc'
import { within } from '../../testing/render'
import { useDom } from '../../testing/dom'
import { CFG, formOf } from '../../testing/fixtures'

const { mount, user } = useDom()
const panel = (over: Parameters<typeof formOf>[0] = {}) => mount(<GamePanel form={formOf(over)} />)

test('both rows carry an (i)', () => {
  const host = panel()
  for (const topic of [en['online.allowDedicated'], en['online.incomingVoice']]) within(host).getByRole('button', { name: `More about ${topic}` })
})

test('a locked form disables both rows and says why', () => {
  const host = panel({ off: true, note: 'Locked for a reason.' })
  for (const name of [en['online.allowDedicated'], en['online.incomingVoice']]) expect(within(host).getByRole<HTMLInputElement>('switch', { name }).disabled).toBe(true)
  expect(host.textContent).toContain('Locked for a reason.')
})

test('the dedicated-server row edits the conf; absent means on, as the DLL reads it', async () => {
  const edits: PatchConfig[] = []
  const { allowdedicatedservers: _, ...missing } = CFG
  const host = panel({
    cfg: missing,
    edit: (p) => {
      edits.push(p)
    },
  })
  const box = within(host).getByRole<HTMLInputElement>('switch', { name: en['online.allowDedicated'] })
  expect(box.checked).toBe(true)
  await user.click(box)
  expect(edits).toEqual([{ allowdedicatedservers: false }])
})

test('the voice row edits the conf; absent or false means off, as the DLL reads it', async () => {
  const edits: PatchConfig[] = []
  const { allowincomingvoice: _, ...missing } = CFG
  const host = panel({
    cfg: missing,
    edit: (p) => {
      edits.push(p)
    },
  })
  const box = within(host).getByRole<HTMLInputElement>('switch', { name: en['online.incomingVoice'] })
  expect(box.checked).toBe(false)
  await user.click(box)
  expect(edits).toEqual([{ allowincomingvoice: true }])
  expect(
    within(panel({ cfg: { ...CFG, allowincomingvoice: true } }))
      .getAllByRole<HTMLInputElement>('switch', { name: en['online.incomingVoice'] })
      .some((b) => b.checked),
  ).toBe(true)
})
