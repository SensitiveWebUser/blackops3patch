// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test } from 'bun:test'
import assert from 'node:assert/strict'

import { resolveLocale } from './index'

const A = ['en', 'de', 'pt', 'pt-BR', 'zh-Hant']
const hasMaximize = typeof Intl.Locale?.prototype.maximize === 'function'

const CASES: [string | null | undefined, string[], string][] = [
  ['zh-Hant-TW', A, 'zh-Hant'],
  ['zh-TW', A, 'zh-Hant'],
  ['zh-CN', A, 'en'],
  ['pt-BR', A, 'pt-BR'],
  ['pt-PT', A, 'pt'],
  ['pt-br', A, 'pt-BR'],
  ['', A, 'en'],
  [undefined, A, 'en'],
  [null, A, 'en'],
  ['C', A, 'en'],
  ['POSIX', A, 'en'],
  ['c.UTF-8', A, 'en'],
  ['de_DE.UTF-8', A, 'de'],
  ['de_AT@euro', A, 'de'],
  ['en-US', ['en'], 'en'],
  ['x-klingon', A, 'en'],
  ['!!', A, 'en'],
]

for (const [req, avail, want] of CASES) {
  if (req === 'zh-TW' && !hasMaximize) {
    console.log('skipped resolveLocale("zh-TW"): this engine has no Intl.Locale.prototype.maximize')
    continue
  }
  test(`resolveLocale(${JSON.stringify(req)})`, () => assert.equal(resolveLocale(req, avail), want))
}
