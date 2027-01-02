// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { transformAsync } from '@babel/core'
import { COMPILER } from '../../vite.config'
import { Panel } from '../ui/Panel'

const compile = (body: string) =>
  transformAsync(`export function Age({ at }) { ${body} }`, {
    filename: 'Age.jsx',
    babelrc: false,
    configFile: false,
    parserOpts: { plugins: ['jsx'] },
    plugins: [['babel-plugin-react-compiler', COMPILER]],
  })

test('the tests run compiler output, not the source as written', () => {
  expect(Panel.toString()).toContain('_c(')
})

test('a clock read while rendering stops the build', async () => {
  expect((await compile('return <p>{at}</p>'))?.code).toContain('compiler-runtime')
  await expect(compile('return <p>{Date.now() - at}</p>')).rejects.toThrow(/impure/i)
})
