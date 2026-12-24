// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { afterAll, afterEach } from 'bun:test'
import { format } from 'node:util'

const ACT_WARNING = /not wrapped in act\(|not configured to support act\(/
const seen: string[] = []
const original = console.error

console.error = (...args: unknown[]) => {
  if (typeof args[0] === 'string' && ACT_WARNING.test(args[0])) seen.push(format(...args).split('\n')[0] ?? '')
  original(...args)
}

function check() {
  if (seen.length === 0) return
  const lines = seen.splice(0)
  throw new Error(`${lines.length} React act() warning(s):\n${lines.join('\n')}`)
}

afterEach(check)
afterAll(check)
