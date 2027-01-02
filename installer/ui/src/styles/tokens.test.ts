// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { contrastRatio } from '../testing/contrast'
import { readCss, readTokens } from '../testing/css'
import { shippedSources } from '../testing/sources'

const allCss = async () => (await shippedSources('**/*.{css,ts,tsx}')).map(({ text }) => text)

const definedIn = (css: string) => new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]))
const usedIn = (sheets: string[]) => new Set(sheets.flatMap((css) => [...css.matchAll(/var\((--[\w-]+)/g)].map((m) => m[1])))

test('every var(--token) used in a stylesheet is defined in styles/tokens.css, the Mantine bridge or the status card', async () => {
  const defined = definedIn((await Promise.all(['styles/tokens.css', 'mantine/bridge.css', 'features/basic/BasicPane.css'].map(readCss))).join(''))
  const used = usedIn(await allCss())
  expect([...used].filter((v) => !defined.has(v)).sort()).toEqual([])
})

test('every token defined in styles/tokens.css is used somewhere', async () => {
  const defined = definedIn(await readCss('styles/tokens.css'))
  const used = usedIn(await allCss())
  expect([...defined].filter((v) => !used.has(v)).sort()).toEqual([])
})

const tokens = await readTokens()
const SURFACES = ['--bg', '--surface', '--surface-2']

test('every colour token gives a light and a dark value', async () => {
  const css = await readCss('styles/tokens.css')
  expect(css.replaceAll(/light-dark\(#\w+, #\w+\)/g, '')).not.toMatch(/#[0-9a-f]{3}/i)
  expect(css).toContain('color-scheme: light dark')
})

for (const theme of ['light', 'dark'] as const) {
  test(`${theme}: hint and body text meet AA on every surface`, () => {
    const v = tokens[theme]
    for (const bg of [...SURFACES, '--pop-bg']) for (const fg of ['--text', '--text-2', '--text-3']) expect(contrastRatio(v[fg], v[bg])).toBeGreaterThanOrEqual(4.5)
  })
  test(`${theme}: accent, status text and the focus ring`, () => {
    const v = tokens[theme]
    expect(contrastRatio(v['--accent-ink'], v['--accent'])).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(v['--accent-ink'], v['--accent-hi'])).toBeGreaterThanOrEqual(4.5)
    for (const s of ['ok', 'warn', 'danger'])
      for (const fg of ['--text', '--text-2', '--danger-text', `--${s}-text`]) expect(contrastRatio(v[fg], v[`--${s}-soft`])).toBeGreaterThanOrEqual(4.5)
    for (const bg of SURFACES) for (const fg of ['--accent', '--ok-text', '--warn-text', '--danger-text']) expect(contrastRatio(v[fg], v[bg])).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(v['--focus'], v['--bg'])).toBeGreaterThanOrEqual(3)
    for (const s of ['ok', 'warn', 'danger']) expect(contrastRatio(v['--surface'], v[`--${s}-text`])).toBeGreaterThanOrEqual(4.5)
  })
  test(`${theme}: control borders, the off switch track and its knob meet 3:1`, () => {
    const v = tokens[theme]
    for (const bg of SURFACES) expect(contrastRatio(v['--control-line'], v[bg])).toBeGreaterThanOrEqual(3)
    expect(contrastRatio(v['--switch-knob'], v['--control-line'])).toBeGreaterThanOrEqual(3)
  })
}

test('no --shadow token is defined', () => {
  expect(Object.keys(tokens.light).filter((k) => k.startsWith('--shadow'))).toEqual([])
})
