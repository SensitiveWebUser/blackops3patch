// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState, type ReactNode } from 'react'
import { Button, Tabs, VisuallyHidden, useMantineColorScheme } from '@mantine/core'
import { flushSync } from 'react-dom'
import { useDocumentTitle } from '@mantine/hooks'
import { IconAlertTriangle, IconFlask } from '@tabler/icons-react'
import * as ipc from '../lib/ipc'
import { setClipboardWriter } from '../lib/clipboard'
import { msg, useT, getLocale, setLocale } from '../i18n'
import {
  protectionOf,
  primaryActionOf,
  setupNeeded,
  fileNames,
  formLockOf,
  autoLaunchAllowed,
  launchOptionConfirmed,
  withLaunchConfirmation,
  withKnownGaps,
  statusOf,
} from '../domain/installState'
import { TAB_IDS, type TabId } from './tabs'
import { useActivityLog } from './useActivityLog'
import { useInstaller } from './useInstaller'
import { useSettings } from './useSettings'
import { usePrefs } from './usePrefs'
import { colorSchemeOf } from '../mantine/theme'
import { useUpdateCheck } from './useUpdateCheck'
import { useAutoLaunch } from './useAutoLaunch'
import BasicPane, { type Primary } from '../features/basic/BasicPane'
import AdvancedPane from '../features/advanced/AdvancedPane'
import LabsPane from '../features/labs/LabsPane'
import SetupStepper from '../features/setup/SetupStepper'
import UnreadSettings from '../features/shared/UnreadSettings'
import StatusLog from '../ui/StatusLog'
import ActivityNotifications, { refocus } from '../ui/ActivityNotifications'

setClipboardWriter({ writeText: ipc.clipboardWriteText })

export default function App({ setupAtStart = 'auto' }: { setupAtStart?: 'auto' | 'closed' }) {
  const t = useT()
  const { entries, log, clear, copyAndLog, toasts, unreadErrors, dismiss, markSeen } = useActivityLog()
  const logRef = useRef<HTMLButtonElement>(null)
  const [logOpen, setLogOpen] = useState(false)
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
    busy,
    launching,
    modAnswers,
    resumeFor,
    lastSession,
    refresh,
    browse,
    choose,
    install,
    uninstall,
    launch,
    clearModAnswer,
    clearModAnswers,
    resumed,
  } = useInstaller({
    log,
    onFirstProbe: (s) => {
      if (!s || setupNeeded(s, prefs)) setTab('basic')
    },
    beforeUninstall: () => cancelPending(),
  })
  const { prefs, ready: prefsReady, setPref } = usePrefs({ log })
  const lockDesc = formLockOf(dir, state, busy)
  const lock = lockDesc && t(lockDesc.key)
  const { cfg, edit, trimField, flush, flushAll, cancelPending, loaded, loadFailed, retryLoad } = useSettings({
    dir,
    reloadKey: adoptions,
    locked: lockDesc !== null,
    log,
    onSaved: refresh,
    defaultPlayername: info?.default_playername,
  })
  const formLock = lock ?? (loadFailed ? <UnreadSettings onRetry={retryLoad} /> : loaded ? null : t('settings.loading'))
  const formValues = loaded ? cfg : null

  const copyPassword = (v: string) => copyAndLog(v, msg('log.passwordCopied'))
  const copyBuildReport = (v: string) => copyAndLog(v, msg('log.buildReportCopied'))
  const copyModHash = (v: string) => copyAndLog(v, msg('log.modHashCopied'))
  const installWithSettings = () => install(formValues)

  const names = fileNames(info)
  const confirmed = launchOptionConfirmed(lastSession)
  const fileProt = protectionOf(dir, state, names)
  const maybeLinux = platformKnown ? launchOption !== null : info?.os !== 'windows'
  const prot = withKnownGaps(withLaunchConfirmation(fileProt, { isLinux: maybeLinux, confirmed }), { otherCopy, steam: candidates[0] ?? '', report: lastSession })
  const primary = primaryActionOf(prot, probed)
  const status = statusOf(prot, { probed })
  const onPrimary = (action: Primary) => {
    if (action === 'browse') return browse()
    if (action === 'install' || action === 'repair') return installWithSettings()
    return launch(prot)
  }
  const launchChecked = () => launch(prot)

  const elevated = info?.elevated === true
  const [resumeLatched, setResumeLatched] = useState(false)
  if (resumeFor !== null && !resumeLatched) setResumeLatched(true)
  const resumeRun = resumeLatched || resumeFor !== null

  const [setup, setSetup] = useState<'undecided' | 'open' | 'closed'>(setupAtStart === 'closed' ? 'closed' : 'undecided')
  if (setup === 'undecided' && probed && prefsReady) {
    setSetup(setupNeeded(state, prefs, { elevated: elevated || resumeRun }) ? 'open' : 'closed')
  }
  const [leftSetup, setLeftSetup] = useState(false)
  const leaveSetup = () => {
    flushSync(() => {
      setSetup('closed')
      setTab('basic')
      setLeftSetup(true)
    })
    refocus()
  }
  const runSetup = () => {
    flushSync(() => setSetup('open'))
    refocus()
  }
  const updates = useUpdateCheck({ info, log, prefs, paused: setup !== 'closed', onSeen: (tag) => setPref('lastseentag', tag) })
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
    late: used,
    launch: launchChecked,
    log,
  })

  useEffect(() => {
    if (!resumeFor || !probed || busy !== null || dir !== resumeFor.dir || !(loadFailed || loaded)) return
    resumed()
    if (resumeFor.action === 'uninstall') uninstall({ confirmFolder: true })
    else install(formValues, { confirmFolder: true })
  })

  useEffect(() => {
    setLocale(prefs.locale ?? null)
  }, [prefs.locale])

  const { setColorScheme } = useMantineColorScheme()
  useEffect(() => setColorScheme(colorSchemeOf(prefs.theme)), [prefs.theme, setColorScheme])

  useDocumentTitle(t('app.title'))
  useEffect(() => {
    document.documentElement.lang = getLocale()
    ipc.setWindowTitle(t('app.title')).catch((e: unknown) => console.warn('could not set the window title', e))
  }, [t])

  const closing = useEffectEvent(() => flushAll())
  useEffect(() => {
    const listening = ipc.beforeWindowClose(() => closing())
    listening.catch((e: unknown) => console.warn('could not listen for the window closing', e))
    return () => {
      listening.then(
        (stop) => stop(),
        () => {},
      )
    }
  }, [])

  useEffect(() => {
    if (logOpen && unreadErrors > 0) markSeen()
  }, [logOpen, unreadErrors, markSeen])

  const showLog = () => {
    setLogOpen(true)
    logRef.current?.focus()
  }

  const selectTab = (id: string | null) => {
    const known = TAB_IDS.find((x) => x === id)
    if (known) setTab(known)
  }

  const panes: Record<TabId, ReactNode> = {
    basic: (
      <BasicPane
        prot={prot}
        status={status}
        primary={primary}
        busy={busy !== null || launching}
        launching={launching}
        onPrimary={onPrimary}
        dir={dir}
        build={state.game_build}
        elevated={elevated}
        autoLaunchRemaining={autoLaunch.remaining}
        onCancelAutoLaunch={autoLaunch.cancel}
        autoLaunch={prefs.autolaunchgame === true}
        onAutoLaunch={setAutoLaunch}
        autoLaunchNeedsConfirm={launchOption !== null && !confirmed}
        celebrate={leftSetup}
        onCopyBuildReport={copyBuildReport}
        cfg={cfg}
        edit={edit}
        trimField={trimField}
        onCopyPassword={copyPassword}
        lock={formLock}
        limits={info}
      />
    ),
    advanced: (
      <AdvancedPane
        install={{
          dir,
          candidates,
          state,
          launchOption,
          names,
          busy,
          elevated,
          onBrowse: browse,
          onChoose: choose,
          onInstall: installWithSettings,
          onUninstall: () => uninstall(),
          onRunSetup: runSetup,
        }}
        debugging={{ info, dir, state, lastSession, cfg, edit, lock: formLock }}
        mods={{
          answers: modAnswers.entries,
          modifiedMs: modAnswers.modifiedMs,
          busy,
          onClear: clearModAnswer,
          onClearAll: clearModAnswers,
          onCopyHash: copyModHash,
          confirm: (text: string) => ipc.confirmUser(text),
        }}
        tool={{
          prefs,
          setPref,
          cfg,
          edit,
          lock: formLock,
          info,
          onCheckUpdate: updates.check,
          update: updates,
          onOpenRelease: updates.openRelease,
        }}
      />
    ),
    labs: <LabsPane dir={dir} lock={lock} reloadKey={adoptions} lastSession={lastSession} beforeWrite={flush} log={log} />,
  }

  if (!prefsReady) return <div className="app" />

  return (
    <div className="app">
      <main className="app-main">
        {setup === 'open' ? (
          <SetupStepper
            dir={dir}
            candidates={candidates}
            state={state}
            prefs={prefs}
            cfg={cfg}
            edit={edit}
            trimField={trimField}
            limits={info}
            lock={formLock}
            launchOption={launchOption}
            proxy={names.proxy}
            busy={busy}
            onBrowse={browse}
            onChoose={choose}
            onInstall={installWithSettings}
            onAnswerUpdates={(on: boolean) => setPref('checkupdatesonlaunch', on)}
            onCopyPassword={copyPassword}
            onCopyBuildReport={copyBuildReport}
            onDone={leaveSetup}
            onQuit={() => ipc.exitAppAfter(flushAll)}
          />
        ) : (
          <>
            <VisuallyHidden component="h1">{t('app.title')}</VisuallyHidden>
            <Tabs value={tab} onChange={selectTab} keepMountedMode="display-none" className="tabs-root">
              <Tabs.List aria-label={t('tab.list')} className="tabs">
                {TAB_IDS.map((id) => (
                  <Tabs.Tab key={id} value={id} {...(id === 'labs' && { ms: 'auto', leftSection: <IconFlask size={16} aria-hidden /> })}>
                    {t(`tab.${id}`)}
                  </Tabs.Tab>
                ))}
              </Tabs.List>
              {TAB_IDS.map((id) => (
                <Tabs.Panel key={id} value={id} className="tabpanel">
                  {panes[id]}
                </Tabs.Panel>
              ))}
            </Tabs>
          </>
        )}
      </main>

      <footer className="footbar">
        <span className="foot-status" data-tone={status.tone}>
          {status.fix ? <IconAlertTriangle className="foot-icon" size={14} aria-hidden /> : <span className="foot-dot" aria-hidden="true" />}
          {t.say(status.word)}
        </span>
        {status.fix === 'chooseFolder' && (
          <Button className="foot-fix" variant="default" size="compact-xs" loading={busy === 'browse'} disabled={busy !== null && busy !== 'browse'} onClick={browse}>
            {t('action.chooseFolder')}
          </Button>
        )}
        <StatusLog ref={logRef} open={logOpen} entries={entries} unread={unreadErrors} onOpenChange={setLogOpen} onClear={clear} />
        {info && <span className="foot-version">{t('app.version', { version: info.version })}</span>}
      </footer>

      <ActivityNotifications toasts={toasts} onDismiss={dismiss} onShowLog={showLog} />
    </div>
  )
}
