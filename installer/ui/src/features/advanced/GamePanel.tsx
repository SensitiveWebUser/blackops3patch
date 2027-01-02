// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useT } from '../../i18n'
import { SwitchField } from '../../ui/Fields'
import { Panel } from '../../ui/Panel'
import type { SettingsForm } from '../shared/form'

export default function GamePanel({ form: { cfg, edit, off, note } }: { form: SettingsForm }) {
  const t = useT()
  return (
    <Panel title={t('game.title')}>
      {note}
      <SwitchField
        label={t('online.allowDedicated')}
        hint={t('online.allowDedicatedHint')}
        info={t('online.allowDedicatedInfo')}
        checked={cfg.allowdedicatedservers !== false}
        disabled={off}
        onValueChange={(v) => edit({ allowdedicatedservers: v })}
      />
      <SwitchField
        label={t('online.incomingVoice')}
        hint={t('online.incomingVoiceHint')}
        info={t('online.incomingVoiceInfo')}
        checked={cfg.allowincomingvoice === true}
        disabled={off}
        onValueChange={(v) => edit({ allowincomingvoice: v })}
      />
    </Panel>
  )
}
