// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useTimeout } from '@mantine/hooks'
import * as ipc from '../lib/ipc'
import { t, msg, type Message } from '../i18n'
import { fileNames, patchDone, playGate, type FolderState } from '../domain/installState'
import { NO_STATE } from '../domain/confDefaults'
import { startsOtherCopy } from '../domain/paths'
import { useWindowListener } from '../lib/useWindowListener'
import { NO_MOD_ANSWERS, NO_SESSION, always, discoverAtStartup, isCurrent, probeFolder, saveAheadOfInstall, type ModAnswers, type Resume, type Session } from './installerFlows'
import type { Notify, Tone } from './useNotices'
import { saveTopic } from './useSettings'

type Action = 'browse' | 'choose' | 'install' | 'uninstall' | 'mods' | 'launch'
export type Busy = Action | 'asking'
export type FailedAction = 'browse' | 'install' | 'repair' | 'save' | 'uninstall' | 'mods' | 'launch'
export type Failure = { action: FailedAction; error?: unknown; elevation?: 'refused' | 'failed' }
type Protection = Parameters<typeof playGate>[0]
export const LAUNCH_HOLD_MS = 6000
type Options = {
  notify: Notify
  saveSettings?: (folder: string) => Promise<unknown>
  leavesUnsaved?: (folder: string) => Promise<boolean>
  beforeUninstall?: () => unknown
  afterUninstall?: () => unknown
  onReturn?: () => unknown
}

const isSteamsCopy = (dir: string) => ipc.steamStarts(dir).catch(() => false)

export function useInstaller({ notify, saveSettings, leavesUnsaved, beforeUninstall, afterUninstall, onReturn }: Options) {
  const [dir, setDir] = useState<string | null>(null)
  const [candidates, setCandidates] = useState<string[]>([])
  const [adoptions, setAdoptions] = useState(0)
  const [state, setState] = useState<FolderState>(NO_STATE)
  const [launchOption, setLaunchOption] = useState<string | null>(null)
  const [platformKnown, setPlatformKnown] = useState(false)
  const [action, setAction] = useState<Action | null>(null)
  const [asking, setAsking] = useState(false)
  const busy: Busy | null = asking ? 'asking' : action
  const [failure, setFailure] = useState<Failure | null>(null)
  const acting = useRef(false)
  const [used, setUsed] = useState(false)
  const [starting, setStarting] = useState(false)
  const [info, setInfo] = useState<ipc.AppInfo | null>(null)
  const infoRef = useRef<ipc.AppInfo | null>(null)
  const [modAnswers, setModAnswers] = useState<ModAnswers>(NO_MOD_ANSWERS)
  const [session, setSession] = useState<Session>(NO_SESSION)
  const adopted = useRef<string | null>(null)
  const away = useRef(false)
  const missedReturn = useRef(false)
  const gameFolder = useRef<string | null>(null)
  const stateAsks = useRef({ issued: 0, applied: 0 })
  const modAsks = useRef({ issued: 0, applied: 0 })
  const userPicked = useRef(false)
  const [discovered, setDiscovered] = useState(false)
  const [checked, setChecked] = useState<string | null>(null)
  const [resumeFor, setResumeFor] = useState<Resume | null>(null)
  const relaunched = useRef(false)
  const [steamsCopy, setSteamsCopy] = useState<string | null>(null)
  const looksOther = startsOtherCopy(dir, candidates, { windows: info?.os === 'windows' })

  const refresh = async (folder: string | null) => {
    if (!folder) return
    const ticket = ++stateAsks.current.issued
    const { s: seen, session: read, error } = await probeFolder(folder)
    if (!isCurrent(stateAsks.current, ticket, folder, adopted.current)) return
    setChecked(folder)
    if (!seen) {
      setState({ ...NO_STATE, unread: msg('state.unread', { reason: ipc.errorText(error) }) })
      setSession(NO_SESSION)
      return
    }
    const updating = !seen.is_game_dir && patchDone(seen) && folder === gameFolder.current
    if (seen.is_game_dir) gameFolder.current = folder
    if (!updating) setSession(read)
    setState(updating ? { ...seen, updating } : seen)
  }

  const loadModAnswers = async (folder: string | null) => {
    if (!folder) return setModAnswers(NO_MOD_ANSWERS)
    const ticket = ++modAsks.current.issued
    const next = await ipc.listModAnswers(folder).then(
      (entries) => ({ entries }),
      (error: unknown) => (ipc.isSentinel(error, ipc.NOT_A_GAME_DIR) ? null : { error }),
    )
    if (next && isCurrent(modAsks.current, ticket, folder, adopted.current)) setModAnswers((last) => ('entries' in next ? next : { ...last, ...next }))
  }

  const adopt = async (folder: string) => {
    if (folder !== adopted.current) {
      setModAnswers(NO_MOD_ANSWERS)
      setState(NO_STATE)
      setSession(NO_SESSION)
      setChecked(null)
    }
    missedReturn.current = false
    adopted.current = folder
    setDir(folder)
    setAdoptions((n) => n + 1)
    loadModAnswers(folder)
    return refresh(folder)
  }

  const adoptFound = useEffectEvent((folder: string) => adopt(folder))
  const say = useEffectEvent<Notify>((...notice) => notify(...notice))

  useEffect(() => {
    let gone = false
    always(
      () =>
        discoverAtStartup({
          stop: () => gone || userPicked.current,
          isGone: () => gone,
          adopt: adoptFound,
          notify: say,
          relaunched,
          setResumeFor,
          onRefused: (action, error) => setFailure({ action, error }),
          setCandidates,
        }),
      () => {
        if (!gone) setDiscovered(true)
      },
    )
    ipc
      .linuxLaunchOption()
      .then((v) => {
        if (!gone) {
          setLaunchOption(v)
          setPlatformKnown(true)
        }
      })
      .catch(() => {})
    ipc
      .appInfo()
      .then((v) => {
        if (gone) return
        infoRef.current = v
        setInfo(v)
      })
      .catch(() => {})
    return () => {
      gone = true
    }
  }, [])

  useEffect(() => {
    if (!dir || !looksOther) return
    let stale = false
    isSteamsCopy(dir).then((same) => {
      if (same && !stale) setSteamsCopy(dir)
    })
    return () => {
      stale = true
    }
  }, [dir, looksOther])

  const hold = useTimeout(() => setStarting(false), LAUNCH_HOLD_MS)

  const readAgain = () => {
    missedReturn.current = false
    refresh(adopted.current)
    loadModAnswers(adopted.current)
    onReturn?.()
  }

  // Does nothing while another action runs.
  const run = (name: Action, fn: () => Promise<unknown>) => async () => {
    if (acting.current) return
    acting.current = true
    setUsed(true)
    setAction(name)
    await always(fn, () => {
      acting.current = false
      setAction(null)
      if (missedReturn.current) readAgain()
    })
  }

  const ask = (...question: Parameters<typeof ipc.confirmUser>) => {
    setAsking(true)
    return always(
      () => ipc.confirmUser(...question),
      () => setAsking(false),
    )
  }

  const lookAgain = (focused: boolean) => {
    if (!focused) {
      away.current = true
      return
    }
    if (!away.current) return
    away.current = false
    setUsed(true)
    if (acting.current) missedReturn.current = true
    else readAgain()
  }
  useWindowListener(ipc.onWindowFocus, lookAgain, 'the window focus')

  const pickAndAdopt = async (folder: string) => {
    userPicked.current = true
    setFailure(null)
    await adopt(folder)
  }

  const browse = () =>
    run('browse', async () => {
      setFailure((f) => (f?.action === 'browse' ? null : f))
      const picked = await ipc.pickFolder(t('file.selectGameFolder')).catch((e) => {
        setFailure({ action: 'browse', error: e })
        return null
      })
      if (picked) await pickAndAdopt(picked)
    })()

  const choose = (folder: string) => run('choose', () => pickAndAdopt(folder))()

  const result = (tone: Tone, ...text: Message[]) => notify(tone, text, { topic: 'install' })

  const withElevation = async (folder: string, action: FailedAction, resume: ipc.ResumeAction, work: () => Promise<void>) => {
    try {
      return await work()
    } catch (e) {
      if (relaunched.current || !ipc.isSentinel(e, ipc.NEEDS_ELEVATION)) return setFailure({ action, error: e })
      const unsaved = resume === 'install' && (await leavesUnsaved?.(folder)) === true
      try {
        if (await ipc.elevate(folder, resume, unsaved)) return ipc.exitApp()
      } catch (error) {
        return setFailure({ action, error, elevation: 'failed' })
      }
      setFailure({ action, elevation: 'refused' })
    }
  }

  // `confirmFolder`: the folder came from the command line; the user must confirm it. A refused conf
  // write still goes on to install.
  const install = ({ confirmFolder = false, unsaved = false } = {}) =>
    run('install', async () => {
      if (!dir) return
      if (confirmFolder) {
        const body = [t('install.confirmResumeBody', { folder: dir })]
        if (unsaved || !state.conf_exists) body.push(t('install.confirmResumeUnsaved'))
        if (!(await ask(body.join(' '), { title: t('install.confirmResumeTitle'), okLabel: t('action.install') }))) return
      }
      if (state.foreign_dsound) {
        const names = { file: fileNames(infoRef.current).proxy, backup: infoRef.current?.proxy_backup ?? '' }
        if (!(await ask(t('install.confirmForeignBody', names), { title: t('install.confirmForeignTitle'), okLabel: t('action.install') }))) return
      }
      setFailure(null)
      const saved = saveSettings && !state.conf_exists && state.is_game_dir ? await saveAheadOfInstall(() => saveSettings(dir)) : { denied: null, error: null }
      if (saved.error) return setFailure({ action: 'save', error: saved.error })
      const deniedSave = saved.denied
      const action = state.patch_installed || state.dsound_installed ? 'repair' : 'install'
      await always(
        () =>
          withElevation(dir, action, 'install', async () => {
            const r = await ipc.install(dir)
            const moved = [
              ...(r.displaced_dsound ? [msg('install.displacedDsound', { backup: r.displaced_dsound })] : []),
              ...(r.older_backup ? [msg('install.olderBackup', { backup: r.older_backup })] : []),
            ]
            result(moved.length ? 'warn' : 'success', msg('install.succeeded'), ...moved)
            if (deniedSave) notify('error', msg('config.saveFailed', { folder: dir }), { topic: saveTopic(dir), error: deniedSave })
          }),
        () => refresh(dir),
      )
    })()

  const uninstall = ({ confirmFolder = false } = {}) =>
    run('uninstall', async () => {
      if (!dir) return
      const question: [string, { title: string; okLabel: string }] = confirmFolder
        ? [t('uninstall.confirmResumeBody', { folder: dir }), { title: t('uninstall.confirmResumeTitle'), okLabel: t('install.uninstall') }]
        : [t('uninstall.confirmBody', { folder: dir }), { title: t('uninstall.confirmTitle'), okLabel: t('install.uninstall') }]
      if (!(await ask(...question))) return
      setFailure(null)
      await beforeUninstall?.()
      await always(
        () =>
          withElevation(dir, 'uninstall', 'uninstall', async () => {
            const r = await ipc.uninstall(dir)
            const warnings = [
              ...(r.foreign_dsound_left ? [msg('uninstall.foreignDsoundLeft')] : []),
              ...(r.damaged_backup ? [msg('uninstall.damagedBackup', { backup: r.damaged_backup })] : []),
            ]
            const restored = r.restored_dsound ? [msg('uninstall.restoredDsound')] : []
            result(warnings.length ? 'warn' : 'success', msg('uninstall.succeeded', { folder: dir }), ...restored, ...warnings)
          }),
        async () => {
          missedReturn.current = false
          await Promise.all([refresh(dir), loadModAnswers(dir)])
          afterUninstall?.()
        },
      )
    })()

  const clearMods = (sha256: string | null) =>
    run('mods', async () => {
      if (!dir) return
      if (sha256 === null) {
        const count = modAnswers.entries.length
        if (!(await ask(t('mods.clearAllConfirm', { count }), { title: t('mods.clearAllTitle'), okLabel: t('mods.clearAll') }))) return
      }
      setFailure(null)
      const name = modAnswers.entries.find((a) => a.sha256 === sha256)?.name || msg('mods.unnamed')
      const work =
        sha256 == null
          ? () => ipc.clearModAnswers(dir).then(() => msg('mods.clearedAll'))
          : () => ipc.clearModAnswer(dir, sha256).then((cleared) => cleared && msg('mods.cleared', { name }))
      await work().then(
        (done) => {
          if (done) notify('success', done, { topic: 'mods' })
        },
        (error: unknown) => setFailure({ action: 'mods', error }),
      )
      await loadModAnswers(dir)
    })()
  const clearModAnswer = (sha256: string) => clearMods(sha256)
  const clearModAnswers = () => clearMods(null)

  const launch = (prot: Protection) =>
    run('launch', async () => {
      if (!dir) return
      if (infoRef.current?.elevated === true) return setFailure({ action: 'launch', error: 'RUNS_ELEVATED' })
      if (looksOther && !(await isSteamsCopy(dir))) {
        const body = t('play.otherCopyBody', { steam: candidates[0], dir })
        const ok = await ask(body, { title: t('play.otherCopyTitle'), okLabel: t('play.launchAnyway') })
        if (!ok) return
      }
      if (playGate(prot) === 'confirm') {
        const ok = await ask(t('play.confirmUnprotectedBody'), { title: t('play.confirmUnprotectedTitle'), okLabel: t('play.launchAnyway') })
        if (!ok) return
      }
      setFailure(null)
      try {
        await ipc.launchGame(dir)
        setStarting(true)
        hold.start()
      } catch (e) {
        setFailure({ action: 'launch', error: e })
      }
      await refresh(dir)
    })()

  const readModAnswers = () => loadModAnswers(dir)
  const resumed = () => setResumeFor(null)

  return {
    dir,
    candidates,
    otherCopy: looksOther && steamsCopy !== dir,
    adoptions,
    state,
    info,
    launchOption,
    platformKnown,
    probed: discovered && (dir === null || checked === dir),
    used,
    uninstalling: action === 'uninstall',
    busy,
    failure,
    launching: busy === 'launch' || starting,
    modAnswers,
    resumeFor,
    lastSession: session.report,
    sessionUnread: session.unread,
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
  }
}
