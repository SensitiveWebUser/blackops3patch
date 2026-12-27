// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { Button, Group, NativeSelect, Text } from '@mantine/core'
import type { ReactNode } from 'react'
import type { AppInfo, PatchConfig, Prefs } from '../../lib/ipc'
import type { UpdateResult } from '../../app/useUpdateCheck'
import { useT, catalogues, availableLocales, resolveLocale, systemLocale } from '../../i18n'
import { THEMES } from '../../mantine/theme'
import * as ipc from '../../lib/ipc'
import { Field, SwitchField } from '../../ui/Fields'
import { Panel } from '../../ui/Panel'

const NOTE = { className: 'panel-sub', c: 'var(--text-2)', fz: 'var(--fs-hint)' }

const selfName = (tag: string) => ((catalogues as Record<string, Record<string, unknown> | undefined>)[tag]?.['locale.name.' + tag] as string | undefined) ?? tag

function UpdateLine({ update, version, onOpenRelease }: { update: UpdateResult | null; version: string; onOpenRelease?: (() => void) | undefined }) {
  const t = useT()
  if (update?.status === 'available') {
    return (
      <Group gap="sm" {...NOTE}>
        <Text inherit>{t('update.available', { tag: update.tag })}</Text>
        <Button size="xs" onClick={onOpenRelease}>
          {t('update.openRelease')}
        </Button>
      </Group>
    )
  }
  if (update?.status === 'current') return <Text {...NOTE}>{t('update.upToDate', { version })}</Text>
  if (update?.status === 'error') return <Text {...NOTE}>{t('update.failed', { reason: ipc.errorText(update.error) })}</Text>
  return null
}

interface ToolPanelProps {
  prefs: Prefs
  setPref: <K extends keyof Prefs>(key: K, value: Required<Prefs>[K]) => void
  cfg: PatchConfig
  edit: (patch: PatchConfig) => void
  lock?: ReactNode
  onCheckUpdate?: () => void
  update?: UpdateResult | null
  onOpenRelease?: (() => void) | undefined
  info?: AppInfo | null
}

export default function ToolPanel({ prefs, setPref, cfg, edit, lock = null, onCheckUpdate, update = null, onOpenRelease, info = null }: ToolPanelProps) {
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
      <Field row label={t('settings.language')}>
        {(id) => (
          <NativeSelect
            id={id}
            data-pref
            value={shownLocale}
            data={[{ value: '', label: t('settings.languageSystem', { name: systemName }) }, ...tags.map((tag) => ({ value: tag, label: selfName(tag) }))]}
            onChange={(e) => setPref('locale', e.currentTarget.value || null)}
          />
        )}
      </Field>

      <Field row label={t('settings.theme')}>
        {(id) => (
          <NativeSelect
            id={id}
            data-pref
            value={prefs.theme ?? 'system'}
            data={THEMES.map((v) => ({ value: v, label: t(`theme.${v}`) }))}
            onChange={(e) => pickTheme(e.currentTarget.value)}
          />
        )}
      </Field>

      <SwitchField
        row
        label={t('settings.checkOnLaunch')}
        hint={t('settings.onLaunch')}
        info={t('settings.checkOnLaunchInfo')}
        data-pref
        checked={prefs.checkupdatesonlaunch === true}
        onValueChange={(v) => setPref('checkupdatesonlaunch', v)}
      >
        {canCheck && (
          <Button onClick={onCheckUpdate} loading={update?.status === 'checking'}>
            {t('action.checkNow')}
          </Button>
        )}
      </SwitchField>
      {canCheck && info && <UpdateLine update={update} version={info.version} onOpenRelease={onOpenRelease} />}

      <SwitchField
        row
        label={t('online.allowDedicated')}
        info={t('online.allowDedicatedInfo')}
        checked={cfg.allowdedicatedservers !== false}
        disabled={!!lock}
        onValueChange={(v) => edit({ allowdedicatedservers: v })}
      />

      <SwitchField
        row
        label={t('online.incomingVoice')}
        info={t('online.incomingVoiceInfo')}
        checked={cfg.allowincomingvoice === true}
        disabled={!!lock}
        onValueChange={(v) => edit({ allowincomingvoice: v })}
      />
    </Panel>
  )
}
