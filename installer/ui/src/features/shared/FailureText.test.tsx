// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { test, expect, spyOn } from 'bun:test'
import FailureText from './FailureText'
import type { FailedAction, Failure } from '../../app/useInstaller'
import en from '../../i18n/en'
import { t } from '../../i18n'
import { useDom, text } from '../../testing/dom'
import type { IdsOf, Same } from '../../testing/types'

const failed: Same<IdsOf<'failed'>, FailedAction> = true

test('every action that can fail has its string and no string outlives its action (checked by tsc)', () => {
  expect(failed).toBe(true)
})

const { mount, unmount } = useDom()

test.each<[string, Failure, string]>([
  ['an error', { action: 'repair', error: 'DISK_FULL' }, `${en['failed.repair']} ${en['error.DISK_FULL']}`],
  ['refused rights', { action: 'install', elevation: 'refused' }, `${en['failed.install']} ${en['error.elevateRefused']}`],
  [
    'a failed restart',
    { action: 'uninstall', error: 'OPEN_FAILED', elevation: 'failed' },
    `${en['failed.uninstall']} ${t('error.elevateFailed', { reason: en['error.OPEN_FAILED'] })}`,
  ],
])('%s is one alert that says what did not happen and why', (_, failure, said) => {
  const alert = mount(<FailureText failure={failure} />).querySelector('[role="alert"]')
  expect(text(alert)).toBe(said)
})

test('a failure is scrolled into view, and nothing is drawn without one', () => {
  expect(mount(<FailureText failure={null} />).querySelector('.failure')).toBeNull()
  const errors = spyOn(console, 'error')
  const scroll = spyOn(Element.prototype, 'scrollIntoView').mockImplementation((() => Promise.resolve()) as () => void)
  try {
    const host = mount(<FailureText failure={{ action: 'install', error: 'DISK_FULL' }} />)
    expect(scroll).toHaveBeenCalledWith({ block: 'nearest' })
    unmount(host)
    expect(errors).not.toHaveBeenCalled()
  } finally {
    scroll.mockRestore()
    errors.mockRestore()
  }
})
