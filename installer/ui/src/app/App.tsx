// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Tabs, Text, VisuallyHidden, useMantineColorScheme } from '@mantine/core'
import { flushSync } from 'react-dom'
import { useDocumentTitle } from '@mantine/hooks'
import { IconFlask } from '@tabler/icons-react'
import * as ipc from '../lib/ipc'
import { setClipboardWriter } from '../lib/clipboard'
import { refocus } from '../lib/focus'
import { useWindowListener } from '../lib/useWindowListener'
import { msg, useT, getLocale } from '../i18n'
import { hasGame, protectionStatus, setupNeeded, fileNames, formLockOf, autoLaunchAllowed, launchOptionConfirmed, type SetupStep } from '../domain/installState'
import { TAB_IDS, type TabId } from './tabs'
import { useNotices } from './useNotices'
import { useInstaller } from './useInstaller'
import { useSettings, type WriteConf } from './useSettings'
import { usePrefs } from './usePrefs'
import { colorSchemeOf } from '../mantine/theme'
import { useUpdateCheck } from './useUpdateCheck'
import { useAutoLaunch } from './useAutoLaunch'
import BasicPane, { type Primary } from '../features/basic/BasicPane'
import AdvancedPane from '../features/advanced/AdvancedPane'
import LabsPane from '../features/labs/LabsPane'
import SetupStepper from '../features/setup/SetupStepper'
import type { SettingsForm } from '../features/shared/form'
import Notices from '../ui/Notices'
import PaneNote from '../ui/PaneNote'

setClipboardWriter({ writeText: ipc.clipboardWriteText })

export default function App({ setupAtStart = 'auto' }: { setupAtStart?: 'auto' | 'closed' }) {
  const t = useT()
  const { notices, notify, settled, dismiss } = useNotices()
  const [tab, setTab] = useState<TabId>(TAB_IDS[0])

  const {
    dir,
    candidates,
    otherCopy,
    adoptions,
    state,
    info,
    launchOption,
    platformKnown,
    probed,
    used,
    uninstalling,
    busy,
    failure,
    launching,
    modAnswers,
    resumeFor,
    lastSession,
    sessionUnread,
    refresh,
    browse,
    choose,
    install,
    uninstall,
    launch,
    readModAnswers,
    clearModAnswer,
    clearModAnswers,
    resumed,
  } = useInstaller({
    notify,
    saveSettings: (folder) => saveNow(folder),
    leavesUnsaved: (folder) => leavesUnsaved(folder),
    beforeUninstall: () => cancelPending(),
    afterUninstall: () => reload(),
    onReturn: () => {
      savedIn.current = null
      lookAgain()
      readLabsAgain()
    },
  })
  const savedIn = useRef<string | null>(null)
  const [labsReads, setLabsReads] = useState(0)
  const readLabsAgain = () => setLabsReads((n) => n + 1)
  const { prefs, ready: prefsReady, unread: prefsUnread, setPref, flushPrefs } = usePrefs({ notify, settled })
  const checking = dir !== null && !probed
  const lockDesc = checking ? msg('settings.loading') : formLockOf(dir, state, { uninstalling, asking: busy === 'asking' })
  const lock = lockDesc && t(lockDesc.key)
  const afterWrite = (folder: string) => {
    const ownerMayChange = info?.os !== 'windows' && savedIn.current !== folder
    savedIn.current = folder
    return folder === dir && (ownerMayChange || !state.conf_exists) ? refresh(folder) : undefined
  }
  const { cfg, edit, trimField, writeAlso, flushAll, saveNow, leavesUnsaved, cancelPending, loaded, unread, reload, lookAgain, unsaved, retrySave } = useSettings({
    dir,
    reloadKey: adoptions,
    locked: lockDesc !== null,
    notify,
    settled,
    onSaved: afterWrite,
    defaultPlayername: info?.default_playername,
  })
  const readAgain = () => {
    reload()
    readLabsAgain()
  }
  const gameless = ipc.isSentinel(unread?.error, ipc.NOT_A_GAME_DIR)
  const formNote = lock ? (
    <PaneNote key="lock">{lock}</PaneNote>
  ) : unread ? (
    <PaneNote key="unread" error={!gameless} action={t('action.retry')} onAction={readAgain}>
      {gameless ? t('settings.notGameFolder') : t('settings.unread', { reason: ipc.errorText(unread.error) })}
    </PaneNote>
  ) : unsaved ? (
    <PaneNote key="unsaved" error action={t('action.retry')} onAction={retrySave}>
      {t('settings.notSaved', { reason: ipc.errorText(unsaved.error) })}
    </PaneNote>
  ) : !loaded ? (
    <PaneNote key="loading">{t('settings.loading')}</PaneNote>
  ) : state.conf_hidden_from_owner ? (
    <PaneNote key="hidden">{t('state.confHidden')}</PaneNote>
  ) : null
  const form: SettingsForm = { cfg, edit, trimField, limits: info, off: lock !== null || !loaded, unsaved: unsaved !== null, note: formNote }
  const writeLabs: WriteConf = async (folder, work) => {
    await writeAlso(folder, work)
    await afterWrite(folder)
  }

  const names = fileNames(info)
  const confirmed = launchOptionConfirmed(lastSession)
  const isLinux = platformKnown ? launchOption !== null : info && info.os !== 'windows'
  const { prot, primary, status } = protectionStatus(dir, state, names, {
    isLinux,
    otherCopy,
    steam: candidates[0] ?? '',
    report: lastSession,
    sessionUnread: sessionUnread !== undefined,
    probed,
  })
  const onPrimary = (action: Primary) => {
    if (action === 'browse') return browse()
    if (action === 'install' || action === 'repair') return install()
    return launch(prot)
  }

  const elevated = info?.elevated === true
  const [resumeLatched, setResumeLatched] = useState<ipc.ResumeAction | null>(null)
  if (resumeFor !== null && resumeLatched === null) setResumeLatched(resumeFor.action)
  const resuming = resumeLatched ?? resumeFor?.action ?? null
  const resumeRun = resuming !== null

  const [setup, setSetup] = useState<'undecided' | 'closed' | SetupStep>(setupAtStart === 'closed' ? 'closed' : 'undecided')
  if (setup === 'undecided' && probed && prefsReady) {
    const step = resuming === 'install' || (failure?.action === 'install' && state.is_game_dir) ? 'install' : 'folder'
    setSetup(setupNeeded(state, prefs, { elevated: elevated || resumeRun }) ? step : 'closed')
  }
  const leaveSetup = () => {
    flushSync(() => {
      setSetup('closed')
      setTab('basic')
    })
    refocus()
  }
  const runSetup = () => {
    flushSync(() => setSetup('folder'))
    refocus()
  }
  const updates = useUpdateCheck({ info, prefs, paused: setup !== 'closed' })
  const [autoLaunchChosen, setAutoLaunchChosen] = useState(false)
  const setAutoLaunch = (on: boolean) => {
    if (on) setAutoLaunchChosen(true)
    setPref('autolaunchgame', on)
  }
  const autoLaunch = useAutoLaunch({
    enabled: prefs.autolaunchgame === true && !autoLaunchChosen,
    allowed:
      probed &&
      platformKnown &&
      !resumeRun &&
      busy === null &&
      !launching &&
      !elevated &&
      setup === 'closed' &&
      autoLaunchAllowed({ level: prot.level, isLinux: launchOption !== null, launchOptionConfirmed: confirmed, otherCopy }),
    late: used || prefsUnread,
    launch: () => launch(prot),
  })

  useEffect(() => {
    if (!resumeFor || !probed || busy !== null || dir !== resumeFor.dir || !(unread || loaded)) return
    resumed()
    if (resumeFor.action === 'uninstall') uninstall({ confirmFolder: true })
    else install({ confirmFolder: true, unsaved: resumeFor.unsaved })
  })

  const { setColorScheme } = useMantineColorScheme()
  useEffect(() => setColorScheme(colorSchemeOf(prefs.theme)), [prefs.theme, setColorScheme])

  useDocumentTitle(t('app.title'))
  useEffect(() => {
    document.documentElement.lang = getLocale()
    ipc.setWindowTitle(t('app.title')).catch((e: unknown) => console.warn('could not set the window title', e))
  }, [t])

  const finishSaves = () => Promise.all([flushAll(), flushPrefs()])
  useWindowListener(ipc.beforeWindowClose, finishSaves, 'the window closing')

  const selectTab = (id: string | null) => {
    const known = TAB_IDS.find((x) => x === id)
    if (known) setTab(known)
  }

  const openRelease = elevated ? undefined : updates.openRelease
  const panes: Record<TabId, ReactNode> = {
    basic: (
      <BasicPane
        status={status}
        hint={prot.hint}
        primary={primary}
        busy={busy}
        launching={launching}
        onPrimary={onPrimary}
        onBrowse={browse}
        build={state.game_build}
        elevated={elevated}
        countdown={autoLaunch.remaining}
        countdownCancelled={autoLaunch.cancelled}
        onCancelCountdown={autoLaunch.cancel}
        autoLaunch={prefs.autolaunchgame === true}
        onAutoLaunch={setAutoLaunch}
        autoLaunchNeedsConfirm={launchOption !== null && !confirmed}
        failure={failure}
        update={updates}
        version={info?.version}
        onCheckUpdate={info?.update_repo ? updates.check : undefined}
        onOpenRelease={openRelease}
        form={form}
      />
    ),
    advanced: (
      <AdvancedPane
        info={info}
        install={{
          dir,
          candidates,
          state,
          checking: !probed,
          launchOption,
          names,
          busy,
          failure,
          elevated,
          onBrowse: browse,
          onChoose: choose,
          onInstall: () => install(),
          onUninstall: () => uninstall(),
          onRunSetup: runSetup,
        }}
        debugging={{ dir, state, checking, lastSession, sessionUnread, form }}
        mods={{ answers: modAnswers.entries, error: modAnswers.error, onRetry: readModAnswers, failure, busy, onClear: clearModAnswer, onClearAll: clearModAnswers }}
        tool={{ prefs, setPref, onCheckUpdate: updates.check, update: updates, onOpenRelease: openRelease }}
      />
    ),
    labs: (
      <LabsPane
        dir={dir}
        lock={lock}
        reloadKey={`${adoptions}:${labsReads}`}
        writeConf={writeLabs}
        busy={busy}
        failure={failure}
        onBrowse={hasGame(state) || checking ? undefined : browse}
      />
    ),
  }
  const version = info?.version

  if (!prefsReady) return <div className="app" />
  const mayNeedSetup = setup === 'undecided' && typeof prefs.checkupdatesonlaunch !== 'boolean'

  return (
    <div className="app">
      <main className="app-main">
        {setup !== 'undecided' && setup !== 'closed' ? (
          <SetupStepper
            startAt={setup}
            dir={dir}
            candidates={candidates}
            state={state}
            checking={checking}
            prefs={prefs}
            form={form}
            launchOption={launchOption}
            launchConfirmed={confirmed}
            proxy={names.proxy}
            busy={busy}
            failure={failure}
            version={version}
            onBrowse={browse}
            onChoose={choose}
            onInstall={() => install()}
            onAnswerUpdates={(on: boolean) => setPref('checkupdatesonlaunch', on)}
            onDone={leaveSetup}
            onQuit={() => ipc.exitAppAfter(finishSaves)}
          />
        ) : mayNeedSetup ? (
          <Text className="first-check" role="status" m="auto" c="var(--text-2)">
            {t('status.checking')}
          </Text>
        ) : (
          <>
            <VisuallyHidden component="h1">{t('app.title')}</VisuallyHidden>
            <Tabs value={tab} onChange={selectTab} keepMountedMode="display-none" className="tabs-root">
              <div className="tabbar">
                <Tabs.List aria-label={t('tab.list')} className="tabs">
                  {TAB_IDS.map((id) => (
                    <Tabs.Tab key={id} value={id} {...(id === 'labs' && { ms: 'auto', leftSection: <IconFlask size={16} aria-hidden /> })}>
                      {t(`tab.${id}`)}
                    </Tabs.Tab>
                  ))}
                </Tabs.List>
                {version && <span className="app-version">{t('app.version', { version })}</span>}
              </div>
              {TAB_IDS.map((id) => (
                <Tabs.Panel key={id} value={id} className="scroll-frame tabpanel">
                  {panes[id]}
                </Tabs.Panel>
              ))}
            </Tabs>
          </>
        )}
      </main>

      <Notices notices={notices} onDismiss={dismiss} />
    </div>
  )
}
