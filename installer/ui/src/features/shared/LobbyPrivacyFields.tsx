// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { PatchConfig } from '../../lib/ipc'
import { useT } from '../../i18n'
import { SwitchField } from '../../ui/Fields'

interface Props {
  cfg: PatchConfig
  onEdit: (patch: PatchConfig) => void
  disabled?: boolean
  row?: boolean
}

export default function LobbyPrivacyFields({ cfg, onEdit, disabled = false, row = false }: Props) {
  const t = useT()
  return (
    <>
      <SwitchField
        row={row}
        label={t('online.friendsOnly')}
        hint={cfg.privacymode ? t('online.friendsOnlyForced') : undefined}
        info={t('online.friendsOnlyInfo')}
        checked={!!cfg.isfriendsonly || !!cfg.privacymode}
        disabled={disabled || !!cfg.privacymode}
        onValueChange={(v) => onEdit({ isfriendsonly: v })}
      />
      <SwitchField
        row={row}
        label={t('online.privacyMode')}
        info={t('online.privacyModeInfo')}
        checked={!!cfg.privacymode}
        disabled={disabled}
        onValueChange={(v) => onEdit({ privacymode: v })}
      />
    </>
  )
}
