// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, afterEach } from 'bun:test'
import CopyButton from './CopyButton'
import type { ReactElement } from 'react'
import PasswordField from '../features/shared/PasswordField'
import StatusLog from './StatusLog'
import ErrorBoundary from './ErrorBoundary'
import AboutPanel from '../features/advanced/AboutPanel'
import ModAnswersPanel from '../features/advanced/ModAnswersPanel'
import en from '../i18n/en'
import { __setCataloguesForTest, setLocale } from '../i18n'
import { pseudoCatalogue } from '../testing/pseudo'
import { INFO } from '../testing/fixtures'
import { within } from '../testing/render'
import { useDom, text } from '../testing/dom'

const { mount, unmount, settle } = useDom()

afterEach(() => {
  __setCataloguesForTest(null)
  setLocale('en')
})

test('components render catalogue text without a labels prop', () => {
  const a = mount(<CopyButton value="x" />)
  within(a).getByRole('button', { name: en['action.copy'] })
  const c = mount(<StatusLog entries={[]} onClear={() => {}} />)
  expect(text(within(c).queryByText(en['status.empty']))).toBe(en['status.empty'])
})

test('the crash pane is translated', () => {
  const Boom = () => {
    throw new Error('x')
  }
  const host = mount(
    <ErrorBoundary>
      <Boom />
    </ErrorBoundary>,
  )
  expect(within(host).getByRole('heading').textContent).toBe(en['crash.title'])
  within(host).getByRole('button', { name: en['crash.retry'] })
  within(host).getByRole('button', { name: en['crash.copy'] })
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

test('no component renders English that did not come from the catalogue', async () => {
  __setCataloguesForTest({ en, xx: pseudoCatalogue(en) })
  setLocale('xx')
  const Boom = () => {
    throw new Error('boom')
  }
  const DATA_VALUES = ['DATA', 'a'.repeat(64), ...Object.values(INFO).filter((v) => typeof v === 'string')]
  const about = <AboutPanel license={INFO.license} sourceUrl={INFO.source_url} loadTexts={async () => ({ license: 'L', notice: 'N', third_party: 'T' })} />
  const answers = [
    { sha256: 'a'.repeat(64), name: 'DATA', answer: 'allow' },
    { sha256: 'b'.repeat(64), name: '', answer: 'deny' },
  ]
  const cases: [string, ReactElement][] = [
    ['CopyButton', <CopyButton value="DATA" />],
    ['PasswordField', <PasswordField cfg={{ networkpassword: 'DATA' }} onEdit={() => {}} onTrim={() => {}} />],
    ['StatusLog', <StatusLog entries={[]} onClear={() => {}} />],
    [
      'ErrorBoundary',
      <ErrorBoundary>
        <Boom />
      </ErrorBoundary>,
    ],
    ['AboutPanel', about],
    ['ModAnswersPanel', <ModAnswersPanel answers={answers} modifiedMs={Date.now()} confirm={async () => false} onClear={() => {}} onClearAll={() => {}} />],
  ]
  for (const [name, el] of cases) {
    const host = mount(el)
    await settle()
    const bare = [...textNodes(host).map((n) => n.data), ...attributeTexts(host)]
      .map((s) => s.trim())
      .filter((s) => s && !s.includes('\u27e6') && !DATA_VALUES.some((d) => d.includes(s) || s.includes(d)) && !/^[\d\s:.,/()-]+$/.test(s))
    expect(bare, name).toEqual([])
    unmount(host)
  }
})
