// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { MantineProvider } from '@mantine/core'
import App from './app/App'
import { t, getLocale } from './i18n'
import ErrorBoundary from './ui/ErrorBoundary'
import { providerProps } from './mantine/theme'
import './mantine/mantine.css'
import './styles/tokens.css'
import './mantine/bridge.css'
import './styles/base.css'
import './styles/layout.css'
import './styles/motion.css'

const report = (what: string, detail: unknown) => {
  console.error(`BlackOps3Patch (ui): ${what}:`, detail)
}
window.addEventListener('error', (e) => report('error', e.error ?? e.message))
window.addEventListener('unhandledrejection', (e) => report('unhandled rejection', e.reason))

document.documentElement.lang = getLocale()
document.title = t('app.title')

async function boot() {
  if (import.meta.env.MODE === 'mock') (await import('./testing/mockPreview')).installMock(location.search)
  const root = document.getElementById('root')
  if (!root) throw new Error('index.html has no #root')
  createRoot(root).render(
    <StrictMode>
      <MantineProvider {...providerProps}>
        <ErrorBoundary>
          <App />
        </ErrorBoundary>
      </MantineProvider>
    </StrictMode>,
  )
}
boot()
