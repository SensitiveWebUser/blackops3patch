// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { useTimeout } from '@mantine/hooks'
import * as ipc from '../lib/ipc'
import { t, msg } from '../i18n'
import { fileNames, patchDone, playGate, type FolderState } from '../domain/installState'
import { NO_STATE } from '../domain/confDefaults'
import { startsOtherCopy } from '../domain/paths'
import { logOncePerFailure } from './logOnce'
import { NO_MOD_ANSWERS, always, announceFolder, discoverAtStartup, isCurrent, probeFolder, saveAheadOfInstall, toModAnswers, type ModAnswers, type Resume } from './installerFlows'
import type { Descriptor, Log } from './useActivityLog'
import type { Config } from './useSettings'

export type Busy = 'browse' | 'choose' | 'install' | 'uninstall' | 'mods' | 'launch'
export type Protection = Parameters<typeof playGate>[0]
export const LAUNCH_HOLD_MS = 6000
type Options = { log: Log; onFirstProbe: (s: FolderState | null) => void; beforeUninstall?: () => unknown }

const isSteamsCopy = (dir: string) => ipc.steamStarts(dir).catch(() => false)

export function useInstaller({ log, onFirstProbe, beforeUninstall }: Options) {
  const [dir, setDir] = useState<string | null>(null)
  const [candidates, setCandidates] = useState<string[]>([])
  const [adoptions, setAdoptions] = useState(0)
  const [state, setState] = useState<FolderState>(NO_STATE)
  const [launchOption, setLaunchOption] = useState<string | null>(null)
  const [platformKnown, setPlatformKnown] = useState(false)
  const [busy, setBusy] = useState<Busy | null>(null)
  const acting = useRef(false)
  const [used, setUsed] = useState(false)
  const [starting, setStarting] = useState(false)
  const [info, setInfo] = useState<ipc.AppInfo | null>(null)
  const infoRef = useRef<ipc.AppInfo | null>(null)
  const [modAnswers, setModAnswers] = useState<ModAnswers>(NO_MOD_ANSWERS)
  const [lastSession, setLastSession] = useState<ipc.LastSessionReport | null>(null)
  const adopted = useRef<string | null>(null)
  const away = useRef(false)
  const gameFolder = useRef<string | null>(null)
  const stateAsks = useRef({ issued: 0, applied: 0 })
  const modAsks = useRef({ issued: 0, applied: 0 })
  const modsFailed = useRef<string | null>(null)
  const userPicked = useRef(false)
  const [probed, setProbed] = useState(false)
  const [resumeFor, setResumeFor] = useState<Resume | null>(null)
  const relaunched = useRef(false)
  const foreignWarned = useRef<string | null>(null)
  const [steamsCopy, setSteamsCopy] = useState<string | null>(null)
  const looksOther = startsOtherCopy(dir, candidates, { windows: info?.os === 'windows' })
  const firstProbe = useEffectEvent((s: FolderState | null) => onFirstProbe(s))

  const refresh = async (folder: string | null): Promise<FolderState> => {
    if (!folder) return NO_STATE
    const ticket = ++stateAsks.current.issued
    const { s: seen, report, error } = await probeFolder(folder)
    const updating = seen && !seen.is_game_dir && patchDone(seen) && folder === gameFolder.current
    const s: FolderState | null = updating ? { ...seen, updating } : seen
    const current = isCurrent(stateAsks.current, ticket, folder, adopted.current)
    if (!s) {
      log(msg('log.stateFailed'), { tone: 'error', error })
      if (current) setLastSession(null)
      return NO_STATE
    }
    if (!current) return s
    if (s.is_game_dir) gameFolder.current = folder
    if (!updating) setLastSession(report)
    setState(s)
    if (s.foreign_dsound && foreignWarned.current !== folder) log(msg('state.foreignDsound'))
    foreignWarned.current = s.foreign_dsound ? folder : null
    return s
  }

  const loadModAnswers = async (folder: string | null) => {
    if (!folder) return setModAnswers(NO_MOD_ANSWERS)
    const ticket = ++modAsks.current.issued
    const answers = await ipc.listModAnswers(folder).then(toModAnswers, (e) => {
      logOncePerFailure(modsFailed, e, () => log(msg('mods.loadFailed'), { tone: 'error', error: e }))
      return null
    })
    if (!answers || !isCurrent(modAsks.current, ticket, folder, adopted.current)) return
    modsFailed.current = null
    setModAnswers(answers)
  }

  const adopt = async (folder: string) => {
    if (folder !== adopted.current) setModAnswers(NO_MOD_ANSWERS)
    modsFailed.current = null
    adopted.current = folder
    setDir(folder)
    setAdoptions((n) => n + 1)
    loadModAnswers(folder)
    return refresh(folder)
  }

  useEffect(() => {
    let gone = false
    always(
      () => discoverAtStartup({ stop: () => gone || userPicked.current, isGone: () => gone, adopt, log, infoRef, firstProbe, relaunched, setResumeFor, setCandidates }),
      () => {
        if (!gone) setProbed(true)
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
  }, [adopt, log])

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

  // One action at a time: an uninstall's form lock must not end with some other action.
  const run = (name: Busy, fn: () => Promise<unknown>) => async () => {
    if (acting.current) return
    acting.current = true
    setUsed(true)
    setBusy(name)
    await always(fn, () => {
      acting.current = false
      setBusy(null)
    })
  }

  const lookAgain = useEffectEvent((focused: boolean) => {
    if (!focused) {
      away.current = true
      return
    }
    if (!away.current) return
    away.current = false
    setUsed(true)
    if (acting.current) return
    refresh(adopted.current)
    loadModAnswers(adopted.current)
  })
  useEffect(() => {
    const listening = ipc.onWindowFocus((focused) => lookAgain(focused))
    listening.catch((e: unknown) => console.warn('could not listen for the window focus', e))
    return () => {
      listening.then(
        (stop) => stop(),
        () => {},
      )
    }
  }, [])

  const pickAndAdopt = async (folder: string) => {
    userPicked.current = true
    const s = await adopt(folder)
    announceFolder(log, infoRef.current, msg('log.gameFolderSet', { folder }), s)
  }

  // `run` is called on click, never in render, or React Compiler assumes the ref reads run in render.
  const browse = () =>
    run('browse', async () => {
      const picked = await ipc.pickFolder(t('file.selectGameFolder')).catch((e) => {
        log(msg('log.pickFailed'), { tone: 'error', error: e })
        return null
      })
      if (picked) await pickAndAdopt(picked)
    })()

  const choose = (folder: string) => run('choose', () => pickAndAdopt(folder))()

  const withElevation = async (failed: Descriptor, resume: ipc.ResumeAction, action: () => Promise<void>) => {
    try {
      return await action()
    } catch (e) {
      log(failed, { tone: 'error', error: e })
      if (!dir || relaunched.current || !ipc.isSentinel(e, ipc.NEEDS_ELEVATION)) return
      try {
        if (await ipc.elevate(dir, resume)) return ipc.exitApp(0)
      } catch (err) {
        return log(msg('error.elevateFailedReason'), { tone: 'error', error: err })
      }
      log(msg('error.elevateFailed'), { tone: 'error' })
    }
  }

  // A folder with no conf gets the form written first. A denied write still goes on to install,
  // so its elevation offer is not hidden. `confirmFolder`: the elevated copy's folder came from the
  // command line, which any program can set, so the user confirms it before an admin writes there.
  const install = (cfg?: Config | null, { confirmFolder = false } = {}) =>
    run('install', async () => {
      if (!dir) return log(msg('install.noFolder'))
      if (confirmFolder) {
        const body = [t('install.confirmResumeBody', { folder: dir })]
        if (!state.conf_exists) body.push(t('install.confirmResumeUnsaved'))
        if (!(await ipc.confirmUser(body.join(' '), { title: t('install.confirmResumeTitle'), okLabel: t('action.install') }))) return
      }
      if (state.foreign_dsound) {
        const names = { file: fileNames(infoRef.current).proxy, backup: infoRef.current?.proxy_backup ?? '' }
        if (!(await ipc.confirmUser(t('install.confirmForeignBody', names), { title: t('install.confirmForeignTitle'), okLabel: t('action.install') }))) return
      }
      const saved = cfg && !state.conf_exists && state.is_game_dir ? await saveAheadOfInstall(dir, cfg) : { denied: null, error: null }
      if (saved.error) return log(msg('config.saveFailed'), { tone: 'error', error: saved.error })
      const deniedSave = saved.denied
      await always(
        () =>
          withElevation(msg('install.failed'), 'install', async () => {
            const r = await ipc.install(dir)
            if (r.displaced_dsound) log(msg('install.displacedDsound', { backup: r.displaced_dsound }))
            if (r.older_backup) log(msg('install.olderBackup', { backup: r.older_backup }))
            log(msg('install.exportsVerified', { count: r.exports_verified }), { tone: 'success' })
            if (deniedSave) log(msg('config.saveFailed'), { tone: 'error', error: deniedSave })
          }),
        () => refresh(dir),
      )
    })()

  const uninstall = ({ confirmFolder = false } = {}) =>
    run('uninstall', async () => {
      if (!dir) return log(msg('install.noFolder'))
      const ask: [string, { title: string; okLabel: string }] = confirmFolder
        ? [t('uninstall.confirmResumeBody', { folder: dir }), { title: t('uninstall.confirmResumeTitle'), okLabel: t('uninstall.confirmOk') }]
        : [t('uninstall.confirmBody', { folder: dir }), { title: t('uninstall.confirmTitle'), okLabel: t('uninstall.confirmOk') }]
      if (!(await ipc.confirmUser(...ask))) return
      await beforeUninstall?.()
      await always(
        () =>
          withElevation(msg('uninstall.failed'), 'uninstall', async () => {
            const r = await ipc.uninstall(dir)
            log(msg('uninstall.succeeded', { folder: dir }), { tone: 'success' })
            if (r?.restored_dsound) log(msg('uninstall.restoredDsound'))
            if (r?.foreign_dsound_left) log(msg('uninstall.foreignDsoundLeft'))
            if (r?.damaged_backup) log(msg('uninstall.damagedBackup', { backup: r.damaged_backup }))
          }),
        () => Promise.all([refresh(dir), loadModAnswers(dir)]),
      )
    })()

  const clearMods = (sha256: string | null) =>
    run('mods', async () => {
      if (!dir) return
      const name = modAnswers.entries.find((a) => a.sha256 === sha256)?.name || msg('mods.unnamed')
      const work =
        sha256 == null
          ? () => ipc.clearModAnswers(dir).then(() => msg('mods.clearedAll'))
          : () => ipc.clearModAnswer(dir, sha256).then((cleared) => cleared && msg('mods.cleared', { name }))
      await work().then(
        (done) => {
          if (done) log(done, { tone: 'success' })
        },
        (e) => log(msg('mods.clearFailed'), { tone: 'error', error: e }),
      )
      await loadModAnswers(dir)
    })()
  const clearModAnswer = (sha256: string) => clearMods(sha256)
  const clearModAnswers = () => clearMods(null)

  const launch = (prot: Protection) =>
    run('launch', async () => {
      if (!dir) return log(msg('install.noFolder'))
      if (infoRef.current?.elevated === true) return log(msg('log.launchFailed'), { tone: 'error', error: 'RUNS_ELEVATED' })
      if (startsOtherCopy(dir, candidates, { windows: infoRef.current?.os === 'windows' }) && !(await isSteamsCopy(dir))) {
        const body = t('play.otherCopyBody', { steam: candidates[0], dir })
        const ok = await ipc.confirmUser(body, { title: t('play.otherCopyTitle'), okLabel: t('play.launchAnyway') })
        if (!ok) return
      }
      if (playGate(prot) === 'confirm') {
        const ok = await ipc.confirmUser(t('play.confirmUnprotectedBody'), { title: t('play.confirmUnprotectedTitle'), okLabel: t('play.launchAnyway') })
        if (!ok) return
      }
      try {
        await ipc.launchGame(dir)
        log(msg('log.launching'))
        setStarting(true)
        hold.start()
      } catch (e) {
        log(msg('log.launchFailed'), { tone: 'error', error: e })
      }
      await refresh(dir)
    })()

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
    probed,
    used,
    busy,
    launching: busy === 'launch' || starting,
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
  }
}
