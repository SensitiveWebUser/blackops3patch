// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { ReactNode } from 'react'
import { GAME_VERSION, REPO, doc } from './links'

export const QUESTIONS: { topic: string; items: [question: string, answer: ReactNode][] }[] = [
  {
    topic: 'Playing with others',
    items: [
      [
        'Can I play with my friends?',
        'Yes. You all need the same version of the patch and the same version of the game. After that, invite each other on Steam like you normally would.',
      ],
      ["What if my friend doesn't have the patch?", "You won't be able to join each other until they install it. It's free and only takes a few minutes."],
      [
        'Can I play public matches?',
        "No. Most people in public matches don't have the patch, so your game won't connect to them. You'd have to uninstall it to play them, and then you're not protected.",
      ],
      [
        'Can I join a dedicated server?',
        "Yes, if you know the server's address. Open the game console and type connect, then a space, then the address. You're safer than you would be without the patch, because it still blocks known attacks. Playing with friends who have it is safer still, because then it can also check who everyone is. Tell us if something breaks.",
      ],
      [
        "Why can't my friend join me?",
        "Make sure you both have the same version of the patch and the game, and that you're friends on Steam. If you use a network password, it has to be exactly the same for both of you, including capital letters. If you don't use one, you should both leave it empty.",
      ],
      [
        "Why can't I hear anyone?",
        'The patch turns voice chat off. To turn it back on, open the installer, go to the Advanced tab and switch on Hear voice chat. Then restart the game.',
      ],
      [
        'Can I use mods and custom maps?',
        "Yes. The patch blocks some of what a bad mod or map can do, so you're safer than without it. But mods can run programs on your PC, with or without the patch, so stick to ones you trust. Mods that change how lobbies work may not work with it, and mods built on T7Overcharged, such as All-around Enhancement, won't load.",
      ],
    ],
  },
  {
    topic: 'About the patch',
    items: [
      ['Does it stop cheaters?', "No. It won't stop someone using an aimbot or wallhacks. It protects your game and your PC from being attacked."],
      [
        'Can I get banned for using it?',
        "We don't know, so we can't promise you won't. It's an unofficial patch that changes the game while it's running, and Activision hasn't approved it.",
      ],
      [
        'Is it finished?',
        <>
          Not yet. It's in active development, so you may run into bugs. If you do, please <a href={`${REPO}/issues`}>tell us on GitHub</a>.
        </>,
      ],
      [
        'Which versions of the game does it work with?',
        `The ${GAME_VERSION}, which is what you get from Steam today. The installer checks your copy and tells you. We don't support older ones. When a new version comes out, we'll add it once we've checked every protection against it.`,
      ],
      ['What happens when the game updates?', "The patch turns itself off and tells you. You can still play, but you won't be protected until we release a new version."],
      ['Does it collect my data?', "No. The patch doesn't send us anything. The installer only goes online to check for updates, and only if you ask it to."],
      [
        'How do I uninstall it?',
        "Close the game, open the installer, go to the Advanced tab and click Uninstall. It doesn't change the game's own files. On Steam Deck and Linux, also remove the launch option you added in Steam.",
      ],
      [
        'Can I see the code?',
        <>
          Yes, all of it is <a href={REPO}>on GitHub</a>. There's also a <a href={doc('docs/PROTECTIONS.md')}>full list of what it blocks</a>.
        </>,
      ],
    ],
  },
]
