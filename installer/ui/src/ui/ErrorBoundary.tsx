// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Component } from 'react'
import type { ErrorInfo, ReactNode } from 'react'
import { Button, Group, Paper, Stack, Text } from '@mantine/core'
import { IconAlertTriangle } from '@tabler/icons-react'
import CopyButton from './CopyButton'
import { t } from '../i18n'

/** The message once, then the error's own stack and the component stack. */
function describe(error: unknown, info: ErrorInfo | null) {
  const parts: string[] = []
  try {
    const e = error as { stack?: unknown; message?: unknown } | null | undefined
    const message = e?.message ? String(e.message) : ''
    const stack = e?.stack ? String(e.stack) : ''
    const headed = !message || stack.includes(`: ${message}`)
    parts.push(stack && headed ? stack : [message, stack].filter(Boolean).join('\n') || String(error))
  } catch {
    parts.push('the error could not be converted to text')
  }
  try {
    const stack = info?.componentStack
    if (stack) parts.push(String(stack).trim())
  } catch {}
  return parts.join('\n\n')
}

interface State {
  error: unknown
  info: ErrorInfo | null
}

export default class ErrorBoundary extends Component<{ children?: ReactNode }, State> {
  override state: State = { error: null, info: null }

  static getDerivedStateFromError(error: unknown) {
    return { error: error || new Error('a falsy value was thrown') }
  }

  override componentDidCatch(error: unknown, info: ErrorInfo) {
    this.setState({ info })
    try {
      console.error('BlackOps3Patch UI: uncaught render error', error, info)
    } catch {}
  }

  reset = () => this.setState({ error: null, info: null })

  override render() {
    const { error, info } = this.state
    if (!error) return this.props.children

    const detail = describe(error, info)

    return (
      <div className="error-pane" role="alert">
        <Paper component="section" aria-labelledby="crash-title" bd="1px solid var(--danger-line)" bg="var(--surface)" px="lg" py="md">
          <Stack gap="md">
            <Group gap="sm" c="var(--danger-text)">
              <IconAlertTriangle size={18} aria-hidden />
              <Text component="h2" id="crash-title" m={0} fz="md" fw={600}>
                {t('crash.title')}
              </Text>
            </Group>
            <Stack gap="sm" miw={0}>
              <Text m={0} c="var(--text-2)">
                {t('crash.body')}
              </Text>
              <pre className="error-detail mono" tabIndex={0} aria-label={t('crash.details')}>
                {detail}
              </pre>
            </Stack>
            <Group gap="sm" justify="flex-end">
              <CopyButton value={detail} label={t('crash.copy')} />
              <Button variant="filled" onClick={this.reset}>
                {t('action.retry')}
              </Button>
            </Group>
          </Stack>
        </Paper>
      </div>
    )
  }
}
