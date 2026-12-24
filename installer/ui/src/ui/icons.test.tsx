// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { IconCheck } from '@tabler/icons-react'
import PasswordField from '../features/shared/PasswordField'
import CopyButton from './CopyButton'
import en from '../i18n/en'
import { within } from '../testing/render'
import { useDom, expectAbsent } from '../testing/dom'

const { mount } = useDom()

const root = new URL('../', import.meta.url).pathname
const sources = async () => {
  const files = [...new Bun.Glob('**/*.{ts,tsx}').scanSync({ cwd: root })].filter((f) => !/\.test\.[jt]sx?$/.test(f) && !f.startsWith('testing/'))
  return Promise.all(files.map(async (f) => ({ f, text: await Bun.file(root + f).text() })))
}

test('a Tabler icon renders one 24-unit outline svg in the text colour, at the given size', () => {
  const svg = mount(<IconCheck size={12} aria-hidden />).querySelector('svg')!
  expect(svg.getAttribute('viewBox')).toBe('0 0 24 24')
  expect(svg.getAttribute('aria-hidden')).toBe('true')
  expect(svg.getAttribute('stroke')).toBe('currentColor')
  expect(svg.getAttribute('stroke-width')).toBe('2')
  expect([svg.getAttribute('width'), svg.getAttribute('height')]).toEqual(['12', '12'])
})

test('every icon element in the UI source is aria-hidden, sized and keeps the default stroke', async () => {
  const bad: string[] = []
  for (const { f, text } of await sources()) {
    for (const [tag] of text.matchAll(/<(?:Icon[A-Z]\w*|ToneIcon|PrimaryIcon)\b[^>]*\/>/g)) {
      if (!/\saria-hidden[\s/]/.test(tag) || !/\ssize=\{\d+\}/.test(tag) || /\sstroke=/.test(tag)) bad.push(`${f}: ${tag}`)
    }
  }
  expect(bad).toEqual([])
})

test('icons are imported by name from @tabler/icons-react only', async () => {
  const bad: string[] = []
  for (const { f, text } of await sources()) {
    for (const [line] of text.matchAll(/^import[^\n]*@tabler\/[^\n]*$/gm)) {
      if (!/^import \{[^}*]+\} from '@tabler\/icons-react'$/.test(line)) bad.push(`${f}: ${line}`)
    }
  }
  expect(bad).toEqual([])
})

test('CopyButton keeps its text name beside the icon, and the password\'s Generate and Copy are text only', () => {
  const copy = within(mount(<CopyButton value="x" />)).getByRole('button', { name: en['action.copy'] })
  expect(copy.querySelector('svg.tabler-icon-copy[aria-hidden="true"]')).not.toBe(null)
  const host = mount(<PasswordField cfg={{ networkpassword: 'x' }} onEdit={() => {}} onTrim={() => {}} />)
  for (const name of [en['action.generate'], en['action.copy']]) {
    expectAbsent(within(host).getByRole('button', { name }).querySelector('svg'))
  }
})
