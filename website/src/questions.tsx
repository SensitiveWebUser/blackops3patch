// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { ReactNode } from 'react'
import { GAME_BUILD, GAME_VERSION } from './links'

export const QUESTIONS: { topic: string; items: [question: string, answer: ReactNode][] }[] = [
  {
    topic: 'Playing with others',
    items: [
      [
        "Why can't my friend join me?",
        "You both need the newest patch, the same game version, and to be friends on Steam. If you use a network password, it must match exactly. If you don't, both leave it empty.",
      ],
      ['Can I play public matches?', "No. Most players there don't have the patch, so your game won't connect to them."],
      ['Can I join a dedicated server?', "We haven't tested it yet. The patch is built to allow it with the connect command. If you try it, tell us what happens."],
      ["Why can't I hear anyone?", 'Hearing other players starts switched off. Open the installer, go to the Advanced tab, switch on Hear voice chat and restart the game.'],
      [
        'Can I use mods and custom maps?',
        "Yes, and you're safer than without the patch. Mods can still run programs on your PC, so only use ones you trust. Mods built on T7Overcharged, such as All-around Enhancement, won't load.",
      ],
    ],
  },
  {
    topic: 'About the patch',
    items: [
      ['Can I get banned for using it?', "The patch is built to protect you, not to cheat. It's still unofficial and Activision hasn't approved it, so use it at your own risk."],
      [
        'Which game versions does it work with?',
        `The ${GAME_VERSION} (${GAME_BUILD}), which is what Steam installs today. If the game updates, the patch turns itself off and tells you until we release a new version.`,
      ],
      ['Does it collect my data?', 'No. The patch sends us nothing. The installer only goes online to check for updates, and only when you ask.'],
      [
        'How do I uninstall it?',
        "Close the game, open the installer, go to the Advanced tab and click Uninstall. The game's own files are never changed. On Steam Deck and Linux, also remove the Steam launch option.",
      ],
    ],
  },
]
