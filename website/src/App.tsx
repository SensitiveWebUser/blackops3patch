// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useState } from 'react'
import {
  IconBrandGithub,
  IconBrandWindows,
  IconBug,
  IconChevronDown,
  IconCircleCheck,
  IconCircleX,
  IconDeviceGamepad2,
  IconLock,
  IconMailOff,
  IconMessageOff,
  IconPackageOff,
  IconShieldCheck,
  IconSnowflake,
  IconSpy,
  IconTerminal2,
  IconWorldOff,
} from '@tabler/icons-react'
import appLight from './images/app-light.webp'
import appDark from './images/app-dark.webp'
import accessLight from './images/access-light.webp'
import accessDark from './images/access-dark.webp'
import DownloadSection from './DownloadSection'
import Themed from './Themed'
import { LINUX_FILE, REPO, WINDOWS_FILE, doc } from './links'
import { platformOf, type Platform } from './platform'
import { QUESTIONS } from './questions'

const THREATS = [
  { Icon: IconBug, name: 'Crash attacks', text: 'Bad data sent to close your game.' },
  { Icon: IconSnowflake, name: 'Lobby freezes', text: 'Huge messages sent to freeze the host.' },
  { Icon: IconSpy, name: 'Fake players', text: 'Someone pretending to be another player in your lobby.' },
  { Icon: IconLock, name: 'Password guessing', text: 'Too many wrong tries and they get locked out.' },
  { Icon: IconMailOff, name: 'Random invites', text: 'Invites and joins from people who are not your friends.' },
  { Icon: IconMessageOff, name: 'Harmful chat messages', text: 'Lobby chat from outsiders, or built to break your game.' },
  { Icon: IconTerminal2, name: 'Remote commands', text: 'Servers running their own commands on your PC.' },
  { Icon: IconWorldOff, name: 'Unwanted web pages', text: 'Servers opening your browser.' },
  { Icon: IconPackageOff, name: 'Surprise mod downloads', text: 'Servers adding Workshop mods without asking you.' },
]

const PLACES = [
  { Icon: IconCircleCheck, state: 'Works', name: 'Solo, campaign and split-screen', text: 'Nothing changes. Just play.' },
  {
    Icon: IconShieldCheck,
    state: 'Safer than without the patch',
    name: 'Dedicated servers',
    text: "The patch still blocks known attacks here. It just can't check who the other players are, like it does with friends who have it.",
  },
  {
    Icon: IconShieldCheck,
    state: 'Safer than without the patch',
    name: 'Modded lobbies and custom maps',
    text: 'The patch blocks some of what a bad mod or map can do, but not everything. Stick to ones you trust, like you would without it.',
  },
  { Icon: IconCircleX, state: "Doesn't work", name: 'Public matches, or friends without the patch', text: 'Both sides need the patch to connect to each other.' },
]

function Header() {
  return (
    <header className="nav">
      <div className="wrap nav-row">
        <a className="brand" href="#top">
          BlackOps3Patch
        </a>
        <nav aria-label="Main">
          <a href="#blocks">What it does</a>
          <a href="#play">Who you can play with</a>
          <a href="#questions">Questions</a>
          <a href={REPO} aria-label="GitHub">
            <IconBrandGithub size={22} aria-hidden />
          </a>
          <a className="button primary" href="#download">
            Download
          </a>
        </nav>
      </div>
    </header>
  )
}

function Hero({ platform, choose }: { platform: Platform; choose: (platform: Platform) => void }) {
  const start = (chosen: Platform) => () => {
    choose(chosen)
    document.getElementById('setup')?.scrollIntoView()
  }
  const linuxFirst = platform !== 'windows'
  const windows = (
    <a key="windows" className={`button big${linuxFirst ? '' : ' primary'}`} href={WINDOWS_FILE} onClick={start('windows')}>
      <IconBrandWindows size={22} aria-hidden />
      {linuxFirst ? 'Windows' : 'Download for Windows'}
    </a>
  )
  const linux = (
    <a key="linux" className={`button big${linuxFirst ? ' primary' : ''}`} href={LINUX_FILE} onClick={start(platform === 'deck' ? 'deck' : 'linux')}>
      <IconDeviceGamepad2 size={22} aria-hidden />
      {linuxFirst ? 'Download for Linux' : 'Steam Deck and Linux'}
    </a>
  )
  return (
    <section className="hero">
      <div className="wrap hero-grid">
        <div>
          <h1>{'Safer Black\u00a0Ops\u00a0III with friends'}</h1>
          <p className="lead">A free patch for the Steam version. It blocks known attacks that can crash your game or take over your PC.</p>
          <div className="buttons">{linuxFirst ? [linux, windows] : [windows, linux]}</div>
        </div>
        <Themed
          eager
          className="shot"
          light={appLight}
          dark={appDark}
          width={1280}
          height={876}
          alt="The installer's Basic tab. It says Protected, and shows the player name, network password and Friends only settings."
        />
      </div>
    </section>
  )
}

function Blocks() {
  return (
    <section id="blocks" className="wrap">
      <h2>Why you need it</h2>
      <p className="lead">
        Black Ops III has security holes. Someone online can use them to crash your game, or even run programs on your PC. This patch blocks the ones we know about.
      </p>
      <div className="cells">
        <article className="cell cell-wide cell-accent">
          <h3>Blocks attacks from other players</h3>
          <p>The patch checks what other players send to your game and blocks anything fake or harmful.</p>
        </article>
        <article className="cell cell-tint">
          <h3>Fewer crashes</h3>
          <p>Some known crashes no longer close your game, including one on the Zombies map Zetsubou No Shima.</p>
        </article>
        <article className="cell">
          <h3>No one else can end your match</h3>
          <p>Only the host can end the game. Other players can't force it to close or fake the host leaving.</p>
        </article>
        <article className="cell cell-wide cell-shot">
          <div>
            <h3>You choose who can join</h3>
            <p>By default, only your Steam friends can join your lobby. You can also set a password and share it with your group.</p>
          </div>
          <Themed light={accessLight} dark={accessDark} width={1196} height={176} alt="The network password box, and the Friends only switch turned on." />
        </article>
      </div>
      <h3 className="threats-title">What it blocks</h3>
      <ul className="threats">
        {THREATS.map(({ Icon, name, text }) => (
          <li key={name}>
            <Icon size={24} aria-hidden />
            <div>
              <h4>{name}</h4>
              <p>{text}</p>
            </div>
          </li>
        ))}
      </ul>
      <p className="more">
        It doesn't stop cheaters, and you should still only use mods you trust. <a href={doc('docs/PROTECTIONS.md')}>See the full list of what it blocks</a>
      </p>
    </section>
  )
}

function Play() {
  return (
    <section id="play" className="play">
      <div className="wrap play-grid">
        <div className="best">
          <h2>Who can I play with?</h2>
          <h3>
            <IconCircleCheck size={26} aria-hidden />
            Friends with the patch
          </h3>
          <p>
            This is the safest way to play, because the patch can check everyone in the lobby. Send your friends this page, make sure you all install the same version, then invite
            each other on Steam like you normally would.
          </p>
        </div>
        <ul className="places">
          {PLACES.map(({ Icon, state, name, text }) => (
            <li key={name}>
              <Icon size={26} aria-hidden />
              <div>
                <h3>{name}</h3>
                <p>
                  <strong>{state}.</strong> {text}
                </p>
              </div>
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

function Questions() {
  return (
    <section id="questions" className="wrap questions">
      <h2>Common questions</h2>
      <div className="topics">
        {QUESTIONS.map(({ topic, items }) => (
          <div key={topic}>
            <h3>{topic}</h3>
            {items.map(([question, answer]) => (
              <details key={question}>
                <summary>
                  {question}
                  <IconChevronDown size={20} aria-hidden />
                </summary>
                <p>{answer}</p>
              </details>
            ))}
          </div>
        ))}
      </div>
    </section>
  )
}

function Footer() {
  return (
    <footer>
      <div className="wrap foot">
        <p>
          BlackOps3Patch is made by volunteers. It is not affiliated with or endorsed by Activision, Treyarch or Valve. Call of Duty and Black Ops are trademarks of Activision
          Publishing, Inc.
        </p>
        <nav aria-label="Footer">
          <a href={REPO}>GitHub</a>
          <a href={doc('SECURITY.md')}>Report a security problem</a>
          <a href={doc('LICENSE')}>AGPL-3.0 licence</a>
          <a href="./licences.md">Third-party licences</a>
        </nav>
      </div>
    </footer>
  )
}

export default function App() {
  const [platform, choose] = useState<Platform>(() => platformOf(navigator.userAgent))
  return (
    <div id="top">
      <a className="skip" href="#main">
        Skip to content
      </a>
      <Header />
      <main id="main">
        <Hero platform={platform} choose={choose} />
        <Blocks />
        <Play />
        <DownloadSection platform={platform} choose={choose} />
        <Questions />
      </main>
      <Footer />
    </div>
  )
}
