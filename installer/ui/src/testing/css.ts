// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

export const readCss = (rel: string) => Bun.file(new URL('../' + rel, import.meta.url)).text()

export function rule(css: string, selector: string) {
  const at = css.indexOf(selector + ' {')
  return at < 0 ? '' : css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at))
}

export function mediaBlock(css: string, query: string) {
  const at = css.indexOf('@media ' + query)
  if (at < 0) return ''
  let depth = 0
  for (let i = css.indexOf('{', at); i < css.length; i++) {
    if (css[i] === '{') depth++
    else if (css[i] === '}' && --depth === 0) return css.slice(css.indexOf('{', at) + 1, i)
  }
  return ''
}

function blockAfter(css: string, selector: string): Record<string, string> {
  const at = css.indexOf(selector + ' {')
  if (at < 0) throw new Error('no block for ' + selector)
  const body = css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at))
  return Object.fromEntries([...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map(([, name = '', value = '']) => [name, value.trim()]))
}

export async function readTokens() {
  const css = await readCss('styles/tokens.css')
  const media = css.slice(css.indexOf('@media (prefers-color-scheme: dark)'))
  return {
    light: blockAfter(css, ':root'),
    dark: blockAfter(css, ':root[data-mantine-color-scheme="dark"]'),
    darkMedia: blockAfter(media, ':root:not([data-mantine-color-scheme])'),
  }
}
