// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import { useT } from '../../i18n'
import { SwitchField } from '../../ui/Fields'
import type { SettingsForm } from './form'

/** `brief`: Privacy mode has a row only once it has been on. */
export default function LobbyPrivacyFields({ form: { cfg, edit, off }, brief = false }: { form: SettingsForm; brief?: boolean }) {
  const t = useT()
  const [wasPrivate, setWasPrivate] = useState(false)
  if (cfg.privacymode && !wasPrivate) setWasPrivate(true)
  return (
    <>
      <SwitchField
        label={t('online.friendsOnly')}
        hint={cfg.privacymode ? t('online.friendsOnlyForced') : undefined}
        info={t('online.friendsOnlyInfo')}
        checked={!!cfg.isfriendsonly || !!cfg.privacymode}
        disabled={off || !!cfg.privacymode}
        onValueChange={(v) => edit({ isfriendsonly: v })}
      />
      {(!brief || wasPrivate) && (
        <SwitchField
          label={t('online.privacyMode')}
          hint={t('online.privacyModeHint')}
          info={t('online.privacyModeInfo')}
          checked={!!cfg.privacymode}
          disabled={off}
          onValueChange={(v) => edit({ privacymode: v })}
        />
      )}
    </>
  )
}
