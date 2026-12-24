// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { expect, test } from 'bun:test'
import { Panel } from '../ui/Panel'

test('the tests run compiler output, not the source as written', () => {
  expect(Panel.toString()).toContain('_c(')
})
