// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import CopyButton from './CopyButton'
import type { ReactElement } from 'react'
import PasswordField from '../features/shared/PasswordField'
import ErrorBoundary from './ErrorBoundary'
import AboutPanel from '../features/advanced/AboutPanel'
import ModAnswersPanel from '../features/advanced/ModAnswersPanel'
import en from '../i18n/en'
import { __setCataloguesForTest, setLocale } from '../i18n'
import { pseudoCatalogue } from '../testing/pseudo'
import { INFO, formOf } from '../testing/fixtures'
import { useDom } from '../testing/dom'

const { mount, unmount, settle } = useDom()

afterEach(() => {
  __setCataloguesForTest(null)
  setLocale('en')
})

const attributeTexts = (root: HTMLElement) =>
  ['aria-label', 'title', 'placeholder', 'alt'].flatMap((name) => [...root.querySelectorAll(`[${name}]`)].map((el) => el.getAttribute(name)!))

function textNodes(root: HTMLElement) {
  const walker = root.ownerDocument.createTreeWalker(root, 4)
  const out: Text[] = []
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (!n.parentElement?.closest('pre')) out.push(n as Text)
  }
  return out
}

/** `text` without its catalogue strings, which `pseudoCatalogue` puts in brackets, and without `data`. */
function ownWords(text: string, data: string[]) {
  const innermost = /\u27e6[^\u27e6\u27e7]*\u27e7/u
  let rest = text
  while (innermost.test(rest)) rest = rest.replace(innermost, '')
  return data.reduce((left, value) => left.replaceAll(value, ''), rest)
}

test('only words from outside the catalogue and the data count as our own', () => {
  const own = (text: string) => ownWords(text, ['DATA'])
  expect(own('\u27e6More about \u27e6x\u27e7\u27e7 DATA')).toBe(' ')
  expect(own('Forget DATA')).toBe('Forget ')
  expect(own('Hash: \u27e6x\u27e7')).toBe('Hash: ')
})

test('CopyButton, PasswordField, ErrorBoundary, AboutPanel and ModAnswersPanel render no words of their own', async () => {
  __setCataloguesForTest({ en, xx: pseudoCatalogue(en) })
  setLocale('xx')
  const Boom = () => {
    throw new Error('boom')
  }
  const DATA_VALUES = ['DATA', 'a'.repeat(64), ...Object.values(INFO).filter((v) => typeof v === 'string')].toSorted((a, b) => b.length - a.length)
  const about = <AboutPanel license={INFO.license} sourceUrl={INFO.source_url} loadTexts={async () => ({ license: 'L', notice: 'N', third_party: 'T' })} />
  const answers = [
    { sha256: 'a'.repeat(64), name: 'DATA', answer: 'allow' },
    { sha256: 'b'.repeat(64), name: '', answer: 'deny' },
  ]
  const cases: [string, ReactElement][] = [
    ['CopyButton', <CopyButton value="DATA" />],
    ['PasswordField', <PasswordField form={formOf({ cfg: { networkpassword: 'DATA' } })} />],
    [
      'ErrorBoundary',
      <ErrorBoundary>
        <Boom />
      </ErrorBoundary>,
    ],
    ['AboutPanel', about],
    ['ModAnswersPanel', <ModAnswersPanel answers={answers} error={undefined} onRetry={() => {}} failure={null} busy={null} onClear={() => {}} onClearAll={() => {}} />],
  ]
  for (const [name, el] of cases) {
    const host = mount(el)
    await settle()
    const bare = [...textNodes(host).map((n) => n.data), ...attributeTexts(host)].filter((s) => /\p{L}/u.test(ownWords(s, DATA_VALUES)))
    expect(bare, name).toEqual([])
    unmount(host)
  }
})
