// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import babel from '@rolldown/plugin-babel'
import react, { reactCompilerPreset } from '@vitejs/plugin-react'
import { defineConfig, type ConfigEnv, type Plugin, type UserConfig } from 'vite'

export const COMPILER = { panicThreshold: 'all_errors', environment: { validateNoImpureFunctionsInRender: true } }

export const noPreviewBackend = {
  name: 'no-preview-backend',
  apply: (_: UserConfig, { command, mode }: ConfigEnv) => command === 'build' && mode !== 'mock',
  generateBundle(_: unknown, bundle: Record<string, { type: 'chunk'; code: string } | { type: 'asset' }>) {
    for (const [name, file] of Object.entries(bundle)) {
      if (file.type === 'chunk' && file.code.includes('BO3P_MOCK_PREVIEW')) throw new Error(`${name} contains the preview backend`)
    }
  },
} satisfies Plugin

export default defineConfig({
  plugins: [react(), babel({ presets: [reactCompilerPreset(COMPILER)] }), noPreviewBackend],
  base: './',
  build: { outDir: 'dist', emptyOutDir: true },
  server: { port: 5173, strictPort: true },
})
