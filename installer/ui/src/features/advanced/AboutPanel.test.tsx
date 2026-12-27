// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import { readFileSync } from 'node:fs'
import AboutPanel from './AboutPanel'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { within } from '../../testing/render'
import { useDom, expectAbsent, nth } from '../../testing/dom'

const { mount, user } = useDom()

const workspaceRepository = nth(/^repository = "([^"]+)"/m.exec(readFileSync(new URL('../../../../../Cargo.toml', import.meta.url), 'utf8')) ?? [], 1)

const TEXTS = { license: 'GNU AFFERO text', notice: 'NOTICE text', third_party: 'react 18.3.1 MIT' }
const textsButton = (host: HTMLElement) => within(host).getByRole('button', { name: en['about.texts'] })

test('a panel titled About: the licence row and the source code row, without any click', () => {
  const host = mount(<AboutPanel license="AGPL-3.0-or-later" sourceUrl={workspaceRepository} loadTexts={async () => TEXTS} />)
  within(host).getByRole('heading', { name: en['about.title'] })
  const licence = within(host).getByRole('group', { name: en['about.licence'] })
  expect(licence.querySelector<HTMLElement>('.about-licence')!.textContent).toBe('AGPL-3.0-or-later')
  expect(licence.contains(textsButton(host))).toBe(true)
  const source = within(host).getByRole('group', { name: en['about.source'] })
  const url = source.querySelector<HTMLElement>('.about-url')!
  expect(url.textContent).toBe(workspaceRepository)
  expect(url.style.overflowWrap).toBe('anywhere')
  expect(url.style.minWidth).toMatch(/^0(px|rem)?$/)
  within(source).getByRole('button', { name: en['action.copy'] })
  expectAbsent(host.querySelector('pre'))
  expect(textsButton(host).getAttribute('aria-expanded')).toBe('false')
})

test("the licence row's (i) says what the licence allows", async () => {
  const host = mount(<AboutPanel license="AGPL-3.0-or-later" sourceUrl="x" loadTexts={async () => TEXTS} />)
  await user.hover(within(host).getByRole('button', { name: `More about ${en['about.licence']}` }))
  expect(host.textContent).toContain(en['about.licenceInfo'])
})

test('Licence texts loads the three texts once, opens them below the licence row, and closes them', async () => {
  let calls = 0
  const host = mount(
    <AboutPanel
      license="AGPL-3.0-or-later"
      sourceUrl={workspaceRepository}
      loadTexts={async () => {
        calls += 1
        return TEXTS
      }}
    />,
  )
  await user.click(textsButton(host))
  expect(textsButton(host).getAttribute('aria-expanded')).toBe('true')
  const names = [en['about.license'], en['about.notice'], en['about.thirdParty']]
  for (const name of names) {
    const toggle = within(host).getByRole('button', { name })
    expect(toggle.getAttribute('aria-expanded')).toBe('false')
    await user.click(toggle)
  }
  const bodies = [...host.querySelectorAll('pre')].map((p) => p.textContent)
  expect(bodies).toEqual(['GNU AFFERO text', 'NOTICE text', 'react 18.3.1 MIT'])
  for (const name of names) expect(within(host).getByRole('group', { name }).tabIndex).toBe(0)
  const notice = within(host).getByRole('button', { name: en['about.notice'] })
  await user.click(notice)
  expect(notice.getAttribute('aria-expanded')).toBe('false')
  expect(within(host).getByRole('button', { name: en['about.license'] }).getAttribute('aria-expanded')).toBe('true')
  expect(within(host).getByRole('region', { name: en['about.license'] }).textContent).toBe('GNU AFFERO text')
  const texts = host.querySelector<HTMLElement>('.about-texts')!
  expect(within(host).getByRole('group', { name: en['about.licence'] }).compareDocumentPosition(texts) & 4).toBe(4)
  expect(texts.compareDocumentPosition(within(host).getByRole('group', { name: en['about.source'] })) & 4).toBe(4)
  await user.click(textsButton(host))
  expectAbsent(host.querySelector('pre'))
  expect(textsButton(host).getAttribute('aria-expanded')).toBe('false')
  await user.click(textsButton(host))
  expect(calls).toBe(1)
})

test('a failed load shows the error and can be retried', async () => {
  let n = 0
  const host = mount(
    <AboutPanel
      license="x"
      sourceUrl="https://example.invalid/r"
      loadTexts={async () => {
        n += 1
        if (n === 1) throw new Error('boom')
        return TEXTS
      }}
    />,
  )
  await user.click(textsButton(host))
  expect(host.querySelector<HTMLElement>('[role=alert]')!.textContent).toBe(t('about.failed', { reason: t('error.UNEXPECTED', { detail: 'boom' }) }))
  await user.click(textsButton(host))
  await user.click(textsButton(host))
  expectAbsent(host.querySelector('[role=alert]'))
  expect(host.querySelectorAll<HTMLElement>('.about-texts button[aria-expanded]').length).toBe(3)
})
