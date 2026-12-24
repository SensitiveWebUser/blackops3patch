// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { contrastRatio } from '../testing/contrast'
import { readCss, readTokens } from '../testing/css'

async function allCss() {
  const root = new URL('../', import.meta.url).pathname
  const files = [...new Bun.Glob('**/*.{css,js,jsx,ts,tsx}').scanSync({ cwd: root })].filter((f) => !/\.test\.|^testing\//.test(f))
  return Promise.all(files.map((f) => readCss(f)))
}

const definedIn = (css: string) => new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]))
const usedIn = (sheets: string[]) => new Set(sheets.flatMap((css) => [...css.matchAll(/var\((--[\w-]+)/g)].map((m) => m[1])))

test('every var(--token) used in a stylesheet is defined in styles/tokens.css or the Mantine bridge', async () => {
  const defined = definedIn((await readCss('styles/tokens.css')) + (await readCss('mantine/bridge.css')))
  const used = usedIn(await allCss())
  expect([...used].filter((v) => !defined.has(v)).sort()).toEqual([])
})

const RESERVED: string[] = []

test('every token defined in styles/tokens.css is used somewhere, apart from the reserved list', async () => {
  const defined = definedIn(await readCss('styles/tokens.css'))
  const used = usedIn(await allCss())
  expect([...defined].filter((v) => !used.has(v)).sort()).toEqual(RESERVED)
})

const tokens = await readTokens()

test('the dark override redefines every colour token the light theme defines', () => {
  const colours = (block: Record<string, string>) => Object.entries(block).filter(([, v]) => /^#/.test(v)).map(([k]) => k)
  expect(colours(tokens.light).filter((n) => !(n in tokens.dark))).toEqual([])
})

for (const theme of ['light', 'dark'] as const) {
  test(`${theme}: hint and body text meet AA on every surface`, () => {
    const v = tokens[theme]
    for (const bg of ['--bg', '--surface', '--surface-2'])
      for (const fg of ['--text', '--text-2', '--text-3'])
        expect(contrastRatio(v[fg], v[bg])).toBeGreaterThanOrEqual(4.5)
  })
  test(`${theme}: accent, status text and the focus ring`, () => {
    const v = tokens[theme]
    expect(contrastRatio(v['--accent-ink'], v['--accent'])).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(v['--accent-ink'], v['--accent-hi'])).toBeGreaterThanOrEqual(4.5)
    for (const s of ['ok', 'warn', 'danger', 'info'])
      expect(contrastRatio(v[`--${s}-text`], v[`--${s}-soft`])).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(v['--focus'], v['--bg'])).toBeGreaterThanOrEqual(3)
  })
  test(`${theme}: the off switch track and its knob meet 3:1`, () => {
    const v = tokens[theme]
    for (const bg of ['--bg', '--surface', '--surface-2'])
      expect(contrastRatio(v['--switch-track'], v[bg])).toBeGreaterThanOrEqual(3)
    expect(contrastRatio(v['--switch-knob'], v['--switch-track'])).toBeGreaterThanOrEqual(3)
  })
}

test('the first-frame dark fallback equals the data-mantine-color-scheme=dark block', () => {
  expect(tokens.darkMedia).toEqual(tokens.dark)
})

test('no --shadow token is defined', () => {
  expect(Object.keys(tokens.light).filter((k) => k.startsWith('--shadow'))).toEqual([])
})
