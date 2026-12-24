// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { plugin } from 'bun'
import { transformAsync } from '@babel/core'
import { COMPILER } from '../../vite.config'

const SOURCE = /[\\/]installer[\\/]ui[\\/]src[\\/](app|domain|features|i18n|lib|ui)[\\/].*\.[jt]sx?$/
const TEST_FILE = /\.test\.[jt]sx?$/

const PARSER = {
  js: ['jsx'],
  jsx: ['jsx'],
  ts: ['typescript'],
  tsx: ['typescript', 'jsx'],
} as const
const LOADER = { js: 'jsx', jsx: 'jsx', ts: 'ts', tsx: 'tsx' } as const

plugin({
  name: 'react-compiler',
  setup(build) {
    build.onLoad({ filter: SOURCE }, async ({ path }) => {
      const ext = path.slice(path.lastIndexOf('.') + 1) as keyof typeof LOADER
      const source = await Bun.file(path).text()
      if (TEST_FILE.test(path)) return { contents: source, loader: LOADER[ext] }
      const out = await transformAsync(source, {
        filename: path,
        babelrc: false,
        configFile: false,
        sourceMaps: 'inline',
        parserOpts: { plugins: [...PARSER[ext]] },
        plugins: [['babel-plugin-react-compiler', COMPILER]],
      })
      return { contents: out?.code ?? source, loader: LOADER[ext] }
    })
  },
})
