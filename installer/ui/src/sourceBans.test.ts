// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'

const BANS: [string, RegExp][] = [
  ['blur (WebKitGTK drops frames)', /(?<![\w-])blur(=|\s*:)|backdropFilter|backdrop-filter\s*:|\bblur\(\s*(?:[-+.\d'"`$]|[\w-]+\()/i],
  ['ColorSchemeScript (an inline script the CSP blocks)', /\bColorSchemeScript\b/],
  ["Mantine's full stylesheet (import the per-component .layer.css files)", /@mantine\/core\/styles(\.layer)?\.css/],
  ["Mantine's CopyButton (it writes the clipboard a second time)", /import\s*\{[^}]*\bCopyButton\b[^}]*\}\s*from\s*['"]@mantine\/core['"]/],
]

const SELF = new URL(import.meta.url).pathname
const ROOT = new URL('./', import.meta.url).pathname

const banned = (text: string) => BANS.filter(([, re]) => re.test(text)).map(([name]) => name)

test('no UI source file uses a banned Mantine feature', async () => {
  const files = [...new Bun.Glob('**/*.{js,jsx,ts,tsx,mjs,mts,css}').scanSync({ cwd: ROOT, absolute: true })]
  files.push(new URL('../index.html', import.meta.url).pathname)
  const hits: string[] = []
  for (const f of files.filter((f) => f !== SELF)) {
    for (const name of banned(await Bun.file(f).text())) hits.push(`${f.slice(ROOT.length)}: ${name}`)
  }
  expect(hits).toEqual([])
})

test('each ban catches its pattern and spares look-alikes', () => {
  for (const bad of [
    '<HoverCard blur={2}>',
    '{ blur: 4 }',
    'style={{ backdropFilter: "x" }}',
    '.a { backdrop-filter: blur(2px) }',
    '.a { filter: blur(2px) }',
    '.a { filter: grayscale(1) blur(var(--r)) }',
    "style={{ filter: 'blur(.5rem)' }}",
    'el.style.filter = `blur(${r}px)`',
    '.a { filter: blur(min(4px, 1vw)) }',
    '.a { filter: blur(clamp(1px, 2px, 3px)) }',
    '.a { filter: blur(+4px) }',
    "style={{ filter: 'blur(' + r + 'px)' }}",
    '.a { filter: BLUR(4px) }',
    '<ColorSchemeScript />',
    "import '@mantine/core/styles.css'",
    "@import '@mantine/core/styles.layer.css';",
    "import { Button, CopyButton } from '@mantine/core'",
  ])
    expect({ bad, hits: banned(bad).length }).toEqual({ bad, hits: 1 })
  for (const ok of [
    '<input onBlur={f} />',
    'export const blur = (el) => el',
    'onBlur: () => {}',
    'el.blur()',
    'blur(el)',
    'blur(ref.current)',
    'blur(document.querySelector("input"))',
    '.a { filter: none }',
    "import '@mantine/core/styles/Button.layer.css'",
    "import CopyButton from '../ui/CopyButton.jsx'",
    '/* no backdrop-filter or blur (slow) */',
  ])
    expect(banned(ok)).toEqual([])
})
