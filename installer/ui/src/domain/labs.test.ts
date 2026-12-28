// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import en from '../i18n/en'
import { lastSessionCounts } from './labs'
import type { BetaId, LastSessionReport } from '../lib/ipc'

type IdsOf<P extends string> = keyof typeof en extends infer K ? (K extends `${P}.${infer Id}` ? Id : never) : never
type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false
const named: Same<IdsOf<'labs.name'>, BetaId> = true
const tipped: Same<IdsOf<'labs.tip'>, BetaId> = true

test('every beta has its strings and no string outlives its beta (checked by tsc)', () => {
  expect(named && tipped).toBe(true)
})

const report = (beta_activity: LastSessionReport['beta_activity'], kind: 'checked' | 'no_log' = 'checked') =>
  ({
    session: kind === 'checked' ? { kind, at: null, counted: 1, off: 0, not_active_count: 0, not_active: [], online_refused: false, rows_missing: false } : { kind },
    beta_activity,
    activity_counted: true,
  }) satisfies Pick<LastSessionReport, 'session' | 'beta_activity' | 'activity_counted'>

test('lastSessionCounts: a dash without a checked session or for an off row', () => {
  expect(lastSessionCounts({ id: 'NET-042', mode: 'observe', counts: 'blocks' }, null)).toBe(null)
  expect(lastSessionCounts({ id: 'NET-042', mode: 'observe', counts: 'blocks' }, report([], 'no_log'))).toBe(null)
  expect(lastSessionCounts({ id: 'NET-042', mode: 'off', counts: 'blocks' }, report([{ id: 'NET-042', blocked: 3, would: 0, recorded: 0 }]))).toBe(null)
})

test('lastSessionCounts: a dash, never 0, when the debug log was off', () => {
  expect(lastSessionCounts({ id: 'NET-057', mode: 'enforce', counts: 'blocks' }, { ...report([]), activity_counted: false })).toBe(null)
})

test("lastSessionCounts: both verbs when both counted, else 0 under the mode's verb", () => {
  const r = report([{ id: 'NET-042', blocked: 2, would: 5, recorded: 0 }])
  expect(lastSessionCounts({ id: 'NET-042', mode: 'enforce', counts: 'blocks' }, r)).toEqual([
    { verb: 'blocked', count: 2 },
    { verb: 'would', count: 5 },
  ])
  expect(lastSessionCounts({ id: 'STEAM-034', mode: 'enforce', counts: 'blocks' }, r)).toEqual([{ verb: 'blocked', count: 0 }])
  expect(lastSessionCounts({ id: 'STEAM-034', mode: 'observe', counts: 'blocks' }, r)).toEqual([{ verb: 'would', count: 0 }])
})

test('lastSessionCounts: a record-only beta says recorded in both modes, its zero included', () => {
  const r = report([{ id: 'STEAM-037', blocked: 0, would: 0, recorded: 7 }])
  for (const mode of ['observe', 'enforce']) {
    expect(lastSessionCounts({ id: 'STEAM-037', mode, counts: 'records' }, r)).toEqual([{ verb: 'recorded', count: 7 }])
    expect(lastSessionCounts({ id: 'STEAM-040', mode, counts: 'records' }, r)).toEqual([{ verb: 'recorded', count: 0 }])
  }
})

test('lastSessionCounts: a dash for a beta that is never counted', () => {
  expect(lastSessionCounts({ id: 'CFG-017', mode: 'observe', counts: 'none' }, report([]))).toBe(null)
  expect(lastSessionCounts({ id: 'CFG-017', mode: 'enforce', counts: 'none' }, report([]))).toBe(null)
})
