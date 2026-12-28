// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { readFile, rm, writeFile } from 'node:fs/promises'

const EMPTY = '<div id="root"></div>'
const built = new URL('./dist-ssr/prerender.js', import.meta.url)
const index = new URL('./dist/index.html', import.meta.url)

const { page } = (await import(built.href)) as { page: () => string }
const html = await readFile(index, 'utf8')
const body = page().replaceAll('"/assets/', '"./assets/')
if (!html.includes(EMPTY) || !body.includes('<h1')) throw new Error('prerender: the page or its root element is missing')
await writeFile(
  index,
  html.replace(EMPTY, () => `<div id="root">${body}</div>`),
)
await rm(new URL('./dist-ssr/', import.meta.url), { recursive: true })
