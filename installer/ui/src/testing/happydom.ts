// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { afterEach } from 'bun:test'
import { GlobalRegistrator } from '@happy-dom/global-registrator'

GlobalRegistrator.register({ url: 'http://localhost' })

const { cleanup } = await import('@testing-library/react')
const { notifications } = await import('@mantine/notifications')

afterEach(() => {
  cleanup()
  notifications.clean()
  for (const node of document.querySelectorAll('[data-mantine-shared-portal-node]')) node.remove()
})
