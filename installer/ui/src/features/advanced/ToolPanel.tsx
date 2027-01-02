// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { NativeSelect } from '@mantine/core'
import type { SetPref, LoadedPrefs } from '../../app/usePrefs'
import type { AppInfo } from '../../lib/ipc'
import type { UpdateResult } from '../../app/useUpdateCheck'
import { useT, catalogues, availableLocales, resolveLocale, systemLocale } from '../../i18n'
import { THEMES } from '../../mantine/theme'
import ActionButton from '../../ui/ActionButton'
import { SwitchField } from '../../ui/Fields'
import { Panel, Row } from '../../ui/Panel'
import UpdateLine from '../shared/UpdateLine'

const selfName = (tag: string) => ((catalogues as Record<string, Record<string, unknown> | undefined>)[tag]?.['locale.name.' + tag] as string | undefined) ?? tag

interface ToolPanelProps {
  prefs: LoadedPrefs
  setPref: SetPref
  onCheckUpdate: () => void
  update: UpdateResult
  onOpenRelease: (() => void) | undefined
  info: AppInfo | null
}

export default function ToolPanel({ prefs, setPref, onCheckUpdate, update, onOpenRelease, info }: ToolPanelProps) {
  const t = useT()
  const canCheck = Boolean(info?.update_repo)
  const tags = availableLocales()
  const shownLocale = tags.find((tag) => tag.toLowerCase() === String(prefs.locale ?? '').toLowerCase()) ?? ''
  const systemName = selfName(resolveLocale(systemLocale(), tags))
  const pickTheme = (value: string) => {
    const theme = THEMES.find((v) => v === value)
    if (theme) setPref('theme', theme)
  }

  return (
    <Panel title={t('tool.title')}>
      <Row wide label={t('settings.language')}>
        {(id) => (
          <NativeSelect
            id={id}
            className="field-input"
            data-pref
            value={shownLocale}
            data={[{ value: '', label: t('settings.languageSystem', { name: systemName }) }, ...tags.map((tag) => ({ value: tag, label: selfName(tag) }))]}
            onChange={(e) => setPref('locale', e.currentTarget.value || null)}
          />
        )}
      </Row>

      <Row wide label={t('settings.theme')}>
        {(id) => (
          <NativeSelect
            id={id}
            className="field-input"
            data-pref
            value={prefs.theme ?? 'system'}
            data={THEMES.map((v) => ({ value: v, label: t(`theme.${v}`) }))}
            onChange={(e) => pickTheme(e.currentTarget.value)}
          />
        )}
      </Row>

      <SwitchField
        label={t('settings.checkOnLaunch')}
        hint={t('settings.onLaunch')}
        info={t('settings.checkOnLaunchInfo')}
        data-pref
        checked={prefs.checkupdatesonlaunch === true}
        onValueChange={(v) => setPref('checkupdatesonlaunch', v)}
      >
        {canCheck && (
          <ActionButton onClick={onCheckUpdate} loading={update.status === 'checking'}>
            {t('action.checkNow')}
          </ActionButton>
        )}
      </SwitchField>
      {canCheck && info && <UpdateLine update={update} version={info.version} onOpenRelease={onOpenRelease} />}
    </Panel>
  )
}
