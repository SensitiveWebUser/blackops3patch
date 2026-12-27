// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect } from 'bun:test'
import BuildNotice from './BuildNotice'
import { t } from '../../i18n'
import en from '../../i18n/en'
import { STATES } from '../../testing/fixtures'
import { within } from '../../testing/render'
import { useDom, expectAbsent } from '../../testing/dom'

const { mount, user } = useDom()

const UNSUPPORTED = { time_date_stamp: 0x11111111, size_of_image: 0x22222000, entry_point: 0x00333333, supported: false }
const SUPPORTED = { time_date_stamp: 0x693d731e, size_of_image: 0x1d74b000, entry_point: 0x02bd40fc, supported: true }

test('BuildNotice renders nothing when the exe could not be read', () => {
  const host = mount(<BuildNotice build={null} />)
  expect(host.textContent).toBe('')
})

test('BuildNotice is silent for a supported build unless asked to be quiet-but-present', () => {
  expect(mount(<BuildNotice build={SUPPORTED} />).textContent).toBe('')
  expect(mount(<BuildNotice build={SUPPORTED} quiet />).textContent).toBe(t('build.supported'))
})

const reportToggle = (host: HTMLElement) => within(host).getByRole('button', { name: en['build.reportDetails'] })

test('BuildNotice warns about an unsupported build and shows the exact report block', async () => {
  const host = mount(<BuildNotice build={UNSUPPORTED} />)
  expect(host.textContent).toContain(t('build.unsupportedTitle'))
  await user.click(reportToggle(host))
  expect(host.querySelector<HTMLElement>('pre')!.textContent).toBe('TimeDateStamp: 0x11111111\nSizeOfImage:   0x22222000\nEntryPoint:    0x00333333')
})

test('BuildNotice copies the report block through the caller', async () => {
  let copied: string | undefined
  const host = mount(
    <BuildNotice
      build={UNSUPPORTED}
      onCopy={async (v) => {
        copied = v
        return true
      }}
    />,
  )
  await user.click(reportToggle(host))
  await user.click(within(host).getByRole('button', { name: en['action.copy'] }))
  expect(copied).toBe(host.querySelector<HTMLElement>('pre')!.textContent)
})

test('BuildNotice keeps its body short and folds the report block away until asked', async () => {
  const host = mount(<BuildNotice build={STATES.unsupported.game_build} />)
  expect(host.querySelector<HTMLElement>('.build-warn-body')!.textContent).toBe(en['build.unsupportedBody'])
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
