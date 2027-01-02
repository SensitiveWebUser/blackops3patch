// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export const readCss = (rel: string) => Bun.file(new URL('../' + rel, import.meta.url)).text()

export function rule(css: string, selector: string) {
  const at = css.indexOf(selector + ' {')
  if (at < 0) throw new Error('no block for ' + selector)
  return css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at))
}

export function mediaBlock(css: string, query: string) {
  const at = css.indexOf('@media ' + query)
  if (at < 0) throw new Error('no @media ' + query)
  let depth = 0
  for (let i = css.indexOf('{', at); i < css.length; i++) {
    if (css[i] === '{') depth++
    else if (css[i] === '}' && --depth === 0) return css.slice(css.indexOf('{', at) + 1, i)
  }
  throw new Error('unclosed @media ' + query)
}

const declarations = (block: string): Record<string, string> =>
  Object.fromEntries([...block.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map(([, name = '', value = '']) => [name, value.trim()]))

export async function readTokens() {
  const all = declarations(rule(await readCss('styles/tokens.css'), ':root'))
  const side = (i: number) => Object.fromEntries(Object.entries(all).map(([name, value]) => [name, /^light-dark\((#\w+), (#\w+)\)$/.exec(value)?.[i] ?? value]))
  return { light: side(1), dark: side(2) }
}
