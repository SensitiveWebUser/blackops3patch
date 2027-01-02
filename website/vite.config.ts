// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'
import { LATEST_API } from './src/links'

const CSP = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "img-src 'self'",
  "font-src 'self'",
  `connect-src ${LATEST_API}`,
  "base-uri 'none'",
  "form-action 'none'",
].join('; ')

const csp: Plugin = {
  name: 'csp',
  apply: 'build',
  transformIndexHtml: () => [{ tag: 'meta', attrs: { 'http-equiv': 'Content-Security-Policy', content: CSP }, injectTo: 'head-prepend' }],
}

export default defineConfig({
  plugins: [react(), csp],
  base: './',
  build: { assetsInlineLimit: 0, license: { fileName: 'licences.txt' } },
})
