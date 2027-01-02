// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { expect, test } from 'bun:test'

test('in the setup steps only a button directly in the step gets a margin, not the Copy button beside a command', async () => {
  const css = await Bun.file(new URL('site.css', import.meta.url)).text()
  const withMargin = [...css.matchAll(/(\.steps [^{}]*\.button) \{[^}]*margin/g)].map(([, selector]) => selector)
  expect(withMargin).toEqual(['.steps li > div > .button'])
})
