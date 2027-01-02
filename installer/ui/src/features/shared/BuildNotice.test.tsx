// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import BuildNotice from './BuildNotice'
import en from '../../i18n/en'
import { STATES } from '../../testing/fixtures'
import { within } from '../../testing/render'
import { useDom, expectAbsent } from '../../testing/dom'

const { mount, user } = useDom()

test('BuildNotice renders nothing for a supported build or an exe that could not be read', () => {
  for (const build of [null, STATES.full.game_build]) expect(mount(<BuildNotice build={build} />).textContent).toBe('')
})

const reportToggle = (host: HTMLElement) => within(host).getByRole('button', { name: en['build.reportDetails'] })

test('BuildNotice keeps its body short and folds the report block away until asked', async () => {
  const host = mount(<BuildNotice build={STATES.unsupported.game_build} />)
  expect(host.textContent).toContain(en['build.unsupportedTitle'])
  expect(host.textContent).toContain(en['build.unsupportedBody'])
  const toggle = reportToggle(host)
  expect(toggle.textContent).toBe('Report details')
  expect(toggle.getAttribute('aria-expanded')).toBe('false')
  expectAbsent(host.querySelector('pre'))
  await user.click(toggle)
  expect(toggle.getAttribute('aria-expanded')).toBe('true')
  expect(within(host).getByRole('region', { name: 'Report details' }).querySelector<HTMLElement>('pre')!.textContent).toBe(
    'TimeDateStamp: 0x11111111\nSizeOfImage:   0x22222000\nEntryPoint:    0x00333333',
  )
})
