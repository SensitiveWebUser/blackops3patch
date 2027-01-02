// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { readFileSync } from 'node:fs'
import { CHECKLIST_VERSION, diagnosticsReport } from './diagnostics'
import { CFG, INFO, STATES } from '../testing/fixtures'
import type { LastSessionReport } from '../lib/ipc'

test('CHECKLIST_VERSION is the contracts FORMAT_VERSION', () => {
  const rust = readFileSync(new URL('../../../../crates/contracts/src/checklist.rs', import.meta.url), 'utf8')
  const v = /pub const FORMAT_VERSION: u32 = (\d+);/.exec(rust)?.[1]
  expect(v).toBeDefined()
  expect(CHECKLIST_VERSION).toBe(Number(v))
})

test('report has versions and state, never a name, password or folder path', () => {
  const state = {
    ...STATES.full,
    game_build: { time_date_stamp: 0x6a7b6355, size_of_image: 0x1d75bc00, entry_point: 0, supported: true },
    patch_matches_payload: true,
    dsound_matches_payload: true,
  }
  const input = {
    info: { ...INFO, version: '0.0.1', os: 'windows' },
    state,
    dir: 'C:\\Users\\alice\\Steam\\BO3',
    cfg: { ...CFG, playername: 'Bob', networkpassword: 'hunter2' },
  }
  const r = diagnosticsReport(input)
  expect(r).toContain('blackops3patch installer 0.0.1 (commit 0123456789ab)\n')
  expect(r).toContain('os: windows')
  expect(r).toContain('game build: 6A7B6355-1D75BC00 (supported)')
  expect(r).toContain('patch: installed, matches')
  for (const secret of ['alice', 'Bob', 'hunter2', 'C:\\']) expect(r).not.toContain(secret)
})

test('report says what it does not know instead of guessing', () => {
  const r = diagnosticsReport({ info: INFO, state: { ...STATES.unsupported, patch_matches_payload: false } })
  expect(r).toContain('(unsupported)')
  expect(r).toContain('patch: installed, differs')
  expect(r).toContain('dsound proxy: installed, not compared')
  const none = diagnosticsReport({ info: null })
  expect(none).toContain('blackops3patch installer unknown (commit unknown)\n')
  expect(none).toContain('game build: unknown')
  expect(none).toContain('patch: not checked')
})

test('report never calls a folder wrong or unpatched when it was not seen', () => {
  const body = (input: Parameters<typeof diagnosticsReport>[0]) =>
    diagnosticsReport({ info: INFO, ...input })
      .split('\n')
      .slice(2, -1)
  const all = (folder: string, words: string) => [
    `game folder: ${folder}`,
    'game build: unknown',
    ...['patch', 'dsound proxy', 'conf', 'last start', 'last session'].map((name) => `${name}: ${words}`),
  ]
  expect(body({ state: null })).toEqual(all('not checked', 'not checked'))
  expect(body({ state: STATES.noFolder, noFolder: true })).toEqual(all('none chosen', 'not checked'))
  expect(body({ state: { ...STATES.noFolder, unread: { key: 'state.unread', args: { reason: '/home/alice' } } } })).toEqual(all('could not be read', 'could not be read'))
  const updating = body({ state: { ...STATES.wrongFolder, updating: true } })
  expect(updating).toContain('game folder: game file missing for now')
  expect(updating).toContain('patch: installed, not compared')
})

test('report has a last session line with IDs only, never the reason text', () => {
  const lastSession: LastSessionReport = {
    session: {
      kind: 'checked',
      counted: 20,
      not_active_count: 1,
      not_active: [{ id: 'STEAM-020', reason: 'hook hkX not installed' }],
      rows_missing: false,
    },
    log_modified_secs: 1,
    installed_secs: 1,
    launch_option_confirmed: false,
    last_start: { outcome: 'degraded' as const, secs: 1 },
  }
  const r = diagnosticsReport({ info: INFO, state: STATES.full, lastSession })
  expect(r).toContain('last session: v1, 20 counted, 1 not active (STEAM-020), confirmed no')
  expect(r).not.toContain('hkX')
  expect(r).toContain('last start: degraded\n')
  for (const [kind, words] of [
    ['no_log', 'no log'],
    ['no_checklist', 'no checklist'],
  ] as const) {
    expect(diagnosticsReport({ info: INFO, state: STATES.full, lastSession: { session: { kind }, launch_option_confirmed: false } })).toContain(
      `last session: ${words}, confirmed no`,
    )
  }
  expect(diagnosticsReport({ info: INFO, state: STATES.full, lastSession: { ...lastSession, launch_option_confirmed: true } })).toContain('confirmed yes')
  expect(diagnosticsReport({ info: INFO, state: STATES.full, lastSession: { session: { kind: 'unknown_format', version: 0 }, launch_option_confirmed: false } })).toContain(
    'last session: unknown format v0, confirmed no',
  )
  expect(diagnosticsReport({ info: INFO, state: STATES.full })).toContain('last session: unknown')
  expect(diagnosticsReport({ info: INFO, state: STATES.full })).toContain('last start: no record\n')
  expect(diagnosticsReport({ info: INFO, state: STATES.full, sessionUnread: true })).toContain('last start: could not be read\nlast session: could not be read\n')
})

test('report names a foreign dsound.dll, and says whether the conf is there', () => {
  expect(diagnosticsReport({ info: INFO, state: STATES.foreign })).toContain('dsound proxy: another dsound.dll is in place\n')
  expect(diagnosticsReport({ info: INFO, state: STATES.full })).toContain('conf: present\n')
  expect(diagnosticsReport({ info: INFO, state: STATES.fullNoConf })).toContain('conf: missing\n')
})
