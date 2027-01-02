// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useId, useState } from 'react'
import { Accordion, Stack } from '@mantine/core'
import * as ipc from '../../lib/ipc'
import type { LicenceTexts } from '../../lib/ipc'
import { useT } from '../../i18n'
import ActionButton from '../../ui/ActionButton'
import CopyButton from '../../ui/CopyButton'
import { Panel, Row } from '../../ui/Panel'
import TextBlock from '../../ui/TextBlock'

interface State {
  open: boolean
  texts: LicenceTexts | null
  error: string | null
  loading: boolean
}

export default function AboutPanel({ license, sourceUrl, loadTexts }: { license: string; sourceUrl: string; loadTexts: () => Promise<LicenceTexts> }) {
  const t = useT()
  const textsId = useId()
  const [state, setState] = useState<State>({ open: false, texts: null, error: null, loading: false })

  const toggle = async () => {
    if (state.open) return setState((s) => ({ ...s, open: false }))
    if (state.texts) return setState((s) => ({ ...s, open: true }))
    setState((s) => ({ ...s, open: true, loading: true, error: null }))
    try {
      const texts = await loadTexts()
      setState({ open: true, texts, error: null, loading: false })
    } catch (e) {
      setState({ open: true, texts: null, error: ipc.errorText(e), loading: false })
    }
  }

  const { open, texts, error, loading } = state
  const shown = open && (error || texts)
  return (
    <Panel title={t('about.title')} className="about">
      <Row label={t('about.licence')} hint={license} info={t('about.licenceInfo')}>
        <ActionButton aria-expanded={open} aria-controls={shown ? textsId : undefined} onClick={toggle} loading={loading}>
          {t('about.texts')}
        </ActionButton>
      </Row>
      {shown && (
        <Stack className="panel-sub about-texts" id={textsId} gap="xs">
          {error && (
            <p className="failure" role="alert">
              {t('about.failed', { reason: error })}
            </p>
          )}
          {texts && (
            <Accordion multiple chevronPosition="left" chevronIconSize={12}>
              {(
                [
                  ['license', t('about.license'), texts.license],
                  ['notice', t('about.notice'), texts.notice],
                  ['thirdParty', t('about.thirdParty'), texts.third_party],
                ] as const
              ).map(([key, name, body]) => (
                <Accordion.Item key={key} value={key}>
                  <Accordion.Control>{name}</Accordion.Control>
                  <Accordion.Panel>
                    <TextBlock label={name} p="sm" bdrs="md">
                      {body}
                    </TextBlock>
                  </Accordion.Panel>
                </Accordion.Item>
              ))}
            </Accordion>
          )}
        </Stack>
      )}

      <Row label={t('about.source')} hint={<span className="mono about-url">{sourceUrl}</span>}>
        <CopyButton value={sourceUrl} />
      </Row>
    </Panel>
  )
}
