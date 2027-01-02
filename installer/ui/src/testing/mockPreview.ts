// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import * as ipc from '../lib/ipc'
import { fakeBackend, fails, type DeepPartial, type FakeOptions, type Handler } from './fakeBackend'
import { ANSWERED, INFO, LAUNCH_OPTION, PREFS, STATES, checkedReport, crashEntry } from './fixtures'

export const MOCK_MARKER = 'BO3P_MOCK_PREVIEW'

const WRONG_FOLDER = '/not-the-game'
const LONG_FOLDER = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III'
const CONFIRMED_SESSION = (): ipc.LastSessionReport => {
  const now = Math.floor(Date.now() / 1000)
  return checkedReport({ counted: 115 }, { log_modified_secs: now - 3600, installed_secs: now - 7200, last_start: { outcome: 'active', secs: now - 5400 } })
}
const LOCKED_BETAS: ipc.BetaState[] = [
  { id: 'NET-042', mode: 'observe', locked: false, records_only: false },
  { id: 'STEAM-034', mode: 'enforce', locked: false, records_only: false },
  { id: 'STEAM-027', mode: 'off', locked: true, records_only: false },
]
const WRITING_COMMANDS = ['save_config', 'install', 'uninstall', 'save_prefs', 'clear_mod_answer', 'clear_mod_answers', 'set_beta_choice']

export function previewOptionsFromSearch(search: string) {
  const params = new URLSearchParams(search)
  const asked = params.get('fixture')
  const fixture = (asked !== null && Object.hasOwn(STATES, asked) ? asked : 'full') as keyof typeof STATES
  const opts: FakeOptions & { state: ipc.InstallState; lastSession: DeepPartial<ipc.LastSessionReport>; prefs: ipc.Prefs } = {
    state: STATES[fixture],
    launchOption: params.get('linux') === '1' ? LAUNCH_OPTION : null,
    located: params.get('located') === 'none' || fixture === 'noFolder' ? null : '/game',
    prefs: params.get('firstrun') === '1' ? { ...PREFS } : { ...ANSWERED },
    lastSession: CONFIRMED_SESSION(),
  }
  if (params.get('long') === '1') opts.located = LONG_FOLDER
  if (params.get('candidates') === '2') opts.candidates = ['/game', '/other/game']
  if (params.get('stale') === '1') opts.state = { ...opts.state, patch_matches_payload: false, dsound_matches_payload: false }
  if (params.get('hidden') === '1') opts.state = { ...opts.state, conf_hidden_from_owner: true }
  if (params.get('session') === 'none') opts.lastSession = { session: { kind: 'no_log' }, launch_option_confirmed: false, last_start: null }
  const start = params.get('start')
  if (start) opts.lastSession = { ...opts.lastSession, session: { kind: 'no_log' }, last_start: { outcome: start as ipc.StartOutcome, secs: Math.floor(Date.now() / 1000) - 600 } }
  if (params.get('autolaunch') === '1') opts.prefs = { ...opts.prefs, autolaunchgame: true }
  if (params.get('mods') === '1') {
    opts.modAnswers = [
      { sha256: 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad', answer: 'allow', name: 'T7Overcharged.dll' },
      { sha256: 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855', answer: 'deny', name: 'overlay64.dll' },
    ]
  }
  if (params.get('crashes') === '1') {
    const at = Math.floor(Date.now() / 1000)
    opts.crashLog = {
      more: false,
      entries: [
        crashEntry({ time_secs: at - 3600, version: '0.9.0', code: 'C0000005', exception: 'access violation', module: 'BlackOps3.exe+0x1234567', culprit: 'overlay64.dll+0x4a2c' }),
        crashEntry({ time_secs: at - 86400 * 2, version: '0.9.0', script: 'Client', script_message: 'Invalid opcode 0x12' }),
      ],
    }
  }
  if (params.get('linux') === '1') opts.info = { ...INFO, os: 'linux' }
  if (params.get('update') === '1') opts.info = { ...(opts.info ?? INFO), update_repo: 'example/preview' }
  const overrides: Record<string, Handler> = {}
  if (params.get('labs') === 'locked') overrides.beta_states = () => LOCKED_BETAS
  if (params.get('logtail') === '1') {
    overrides.read_log_tail = ({ target }) => Array.from({ length: 12 }, (_, i) => `[${target}] preview log line ${i + 1}`).join('\n') + '\n'
  }
  if (params.get('slow') === '1') overrides.install = () => new Promise(() => {})
  if (params.get('leftover') === '1') overrides.uninstall = () => ({ restored_dsound: false, foreign_dsound_left: true, damaged_backup: null })
  if (Object.keys(overrides).length) opts.overrides = overrides
  if (params.get('errors') === '1') {
    opts.overrides = { ...opts.overrides, ...Object.fromEntries(WRITING_COMMANDS.map((cmd) => [cmd, fails('ACCESS_DENIED')])) }
  }
  const update = params.get('gameupdate')
  const gameUpdate = update === 'unsupported' || update === 'unreadable' ? update : null
  return { fixture, opts, gameUpdate }
}

const SUCCESS_HANDLERS: Record<string, Handler> = {
  install: () => ({}),
  uninstall: () => ({}),
  launch_game: () => null,
  clear_mod_answers: () => null,
  clear_mod_answer: () => true,
  open_release_page: ({ tag }) => {
    console.info('preview: would open the release page of', tag)
    return null
  },
  open_target: ({ target }) => {
    console.info('preview: would open', target)
    return null
  },
  read_log_tail: ({ target }) => `preview log tail for ${target}\n`,
  elevate: () => false,
  licence_texts: () => ({
    license: 'Sample licence text for the preview.',
    notice: 'Sample notice text for the preview.',
    third_party: 'Sample third-party list for the preview.',
  }),
}

export function installMock(search: string) {
  const { opts, gameUpdate } = previewOptionsFromSearch(search)
  let state = opts.state
  const { uninstall, ...overrides } = { ...SUCCESS_HANDLERS, ...opts.overrides }
  fakeBackend({
    ...opts,
    plugins: true,
    overrides: {
      install_state: ({ dir }) => (dir === WRONG_FOLDER ? STATES.notGameDir : state),
      ...overrides,
      ...(gameUpdate && {
        launch_game: () => {
          state = STATES[gameUpdate]
          throw gameUpdate === 'unsupported' ? 'GAME_VERSION_UNSUPPORTED' : 'GAME_VERSION_UNREADABLE'
        },
      }),
      install: (args) => {
        const report = overrides.install?.(args)
        state = { ...STATES.full, patch_matches_payload: true, dsound_matches_payload: true }
        return report
      },
      uninstall: (args) => {
        const report = uninstall?.(args)
        state = STATES.notInstalled
        return report
      },
    },
  })
  ipc.setDialogApi({ confirm: async () => true, open: async () => (search.includes('picked=wrong') ? WRONG_FOLDER : '/game') } as ipc.DialogApi)
  Object.assign(globalThis, { __BO3P_PREVIEW__: MOCK_MARKER })
}
