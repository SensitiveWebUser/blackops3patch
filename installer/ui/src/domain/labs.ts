// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { BetaState, LastSessionReport } from '../lib/ipc'

export type SessionCount = { verb: 'blocked' | 'would' | 'recorded'; count: number }

export function lastSessionCounts(
  row: Pick<BetaState, 'id' | 'mode' | 'counts'>,
  report: Pick<LastSessionReport, 'session' | 'beta_activity' | 'activity_counted'> | null | undefined,
): SessionCount[] | null {
  if (report?.session?.kind !== 'checked' || row.mode === 'off' || row.counts === 'none' || !report.activity_counted) return null
  const a = (report.beta_activity ?? []).find((x) => x.id === row.id)
  if (row.counts === 'records') return [{ verb: 'recorded', count: a?.recorded ?? 0 }]
  const counts: SessionCount[] = []
  if (a?.blocked) counts.push({ verb: 'blocked', count: a.blocked })
  if (a?.would) counts.push({ verb: 'would', count: a.would })
  return counts.length ? counts : [{ verb: row.mode === 'enforce' ? 'blocked' : 'would', count: 0 }]
}
