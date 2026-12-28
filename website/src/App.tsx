// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useRef, useState } from 'react'
import { IconArrowUpRight, IconBrandGithub, IconBrandOpenSource, IconChevronDown, IconCircleCheck, IconCircleX, IconEyeOff, IconShieldCheck, IconTrash } from '@tabler/icons-react'
import appLight from './images/app-light.webp'
import appDark from './images/app-dark.webp'
import { ShareLink } from './CopyCommand'
import DownloadSection, { SYSTEMS } from './DownloadSection'
import GroupSteps from './GroupSteps'
import Themed from './Themed'
import { RELEASES, REPO, doc } from './links'
import { canInstall, platformOf, type Platform } from './platform'
import { QUESTIONS } from './questions'
import { findDetails, type Details } from './releases'

const PAIRS = [
  ['Someone sends bad data and your game crashes or freezes.', 'Bad data is dropped, or cut to a safe size, before the game reads it.'],
  ['Another player ends your match, or fakes the host leaving.', 'Only the host can end the game.'],
  ['Someone pretends to be another player in your lobby.', 'Players with the patch prove who they are. Fakes are dropped.'],
  ['Strangers send invites, join your lobby or guess your password.', 'Only your Steam friends get in, and wrong guesses are locked out.'],
  ['A server runs commands on your PC, opens your browser or adds mods.', 'All three are blocked. Mods only download if you turn that on.'],
  ['A known crash closes your game in the middle of a match.', 'Known crashes are recovered and the game goes on.'],
]

const PLACES: { Icon: typeof IconCircleCheck; off?: boolean; state: string; name: string; text: string }[] = [
  { Icon: IconCircleCheck, state: 'Works', name: 'Solo, campaign and split-screen', text: 'Nothing changes. Just play.' },
  {
    Icon: IconShieldCheck,
    state: 'Not tested yet',
    name: 'Dedicated servers',
    text: "The patch is built to let you join one and still block known attacks. We haven't confirmed that it works.",
  },
  {
    Icon: IconShieldCheck,
    state: 'Safer than without the patch',
    name: 'Modded lobbies and custom maps',
    text: 'The patch blocks some of what a bad mod or map can do, but not everything. Only use ones you trust.',
  },
  { Icon: IconCircleX, off: true, state: "Doesn't work", name: 'Public matches, or friends without the patch', text: 'Both sides need the patch to connect to each other.' },
]

function Header() {
  return (
    <header className="nav">
      <div className="wrap nav-row">
        <a className="brand" href="#top">
          BlackOps3Patch
        </a>
        <nav aria-label="Main">
          <a href="#setup">How it works</a>
          <a href="#blocks">What it blocks</a>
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

function Hero({ platform, supported }: { platform: Platform; supported: boolean }) {
  const { name, Icon, href } = SYSTEMS[platform]
  const onDeck = platform === 'deck'
  return (
    <section className="hero">
      <div className="wrap hero-grid">
        <div className="hero-text">
          <h1>{'Safer Black Ops\u00a0III'}</h1>
          <p className="lead">A free patch that blocks known attacks on your game and your PC.</p>
          <div className="buttons">
            {supported ? (
              <a className="button big primary" href={onDeck ? '#setup' : href} onClick={onDeck ? undefined : () => document.getElementById('setup')?.scrollIntoView()}>
                <Icon size={22} aria-hidden />
                {onDeck ? 'Set up on Steam Deck' : `Download for ${name}`}
              </a>
            ) : (
              <a className="button big primary" href="#download">
                See the downloads
              </a>
            )}
            <ShareLink />
          </div>
          <p className="other">
            {supported ? (
              <a href="#download">{platform === 'windows' ? 'Also for Steam Deck and Linux' : 'Also for Windows'}</a>
            ) : (
              'You need a Windows, Steam Deck or Linux PC to install it.'
            )}
          </p>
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

const TRUST = [
  { Icon: IconBrandOpenSource, name: 'Open source', text: 'Anyone can read all of the code.' },
  { Icon: IconEyeOff, name: 'Sends us nothing', text: 'No account and no tracking.' },
  { Icon: IconTrash, name: 'Uninstalls cleanly', text: "It never changes the game's own files." },
]

function Facts() {
  return (
    <section className="facts" aria-label="Who it's for">
      <div className="wrap facts-grid">
        <p className="fit">For the Steam version, on Windows, Steam Deck and Linux.</p>
        <ul>
          {TRUST.map(({ Icon, name, text }) => (
            <li key={name}>
              <Icon size={24} aria-hidden />
              <div>
                <strong>{name}</strong>
                <p>{text}</p>
              </div>
            </li>
          ))}
        </ul>
      </div>
    </section>
  )
}

function Blocks() {
  return (
    <section id="blocks" className="wrap">
      <h2>What it protects you from</h2>
      <div className="alarm">
        <h3>The attacks are public</h3>
        <p>
          Black Ops III has security holes that let someone online crash your game or run commands on your PC. Using holes like these keeps getting easier, including with AI tools.
        </p>
      </div>
      <div className="pairs">
        <p className="pairs-head" aria-hidden>
          <span>Without the patch</span>
          <span>With the patch</span>
        </p>
        <ul>
          {PAIRS.map(([risk, answer]) => (
            <li key={risk}>
              <p className="risk">
                <span className="sr">Without the patch: </span>
                {risk}
              </p>
              <p className="answer">
                <IconShieldCheck size={22} aria-hidden />
                <span>
                  <span className="sr">With the patch: </span>
                  {answer}
                </span>
              </p>
            </li>
          ))}
        </ul>
      </div>
      <p className="more">
        More than 100 protections are always on. <a href={doc('docs/PROTECTIONS.md')}>See the full list of what it blocks</a>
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
            This is the safest way to play, because the patch can check everyone in the lobby. <a href="#setup">Set up your group</a>
          </p>
        </div>
        <ul className="places">
          {PLACES.map(({ Icon, off, state, name, text }) => (
            <li key={name} data-off={off || undefined}>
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

const SOURCE_LINKS = [
  { href: REPO, name: 'Read the code', text: 'The patch, the installer and this website.' },
  { href: doc('docs/PROTECTIONS.md'), name: 'See every protection', text: 'Each one has an ID that you can find in the code and in the logs.' },
  { href: RELEASES, name: 'See all releases', text: 'Each release comes with checksums, so you can check your download.' },
  { href: doc('SECURITY.md'), name: 'Report a security problem', text: 'This goes to the maintainers privately, so other players stay safe.' },
]

const LIMITS = [
  "It doesn't stop cheaters, such as aimbots and wallhacks.",
  "It's unofficial and Activision hasn't approved it, so use it at your own risk.",
  "Public matches don't work with it.",
  'Mods and maps can still run programs on your PC. Only use ones you trust.',
  "It's in active development, so you may run into bugs.",
]

function Source({ details }: { details: Details | null }) {
  return (
    <section id="source" className="wrap source">
      <div>
        <h2>Open source, so you don't have to trust us</h2>
        <p className="lead">All of the code is public. Anyone can read it and check what it does.</p>
        <p className="made">
          Written in Rust, under the AGPL-3.0 licence.
          {details && (
            <>
              {' '}
              The newest version is {details.version}
              {details.published && <>, released {details.published}</>}.
            </>
          )}
        </p>
        <aside className="limits">
          <h3>What it can't do</h3>
          <ul>
            {LIMITS.map((text) => (
              <li key={text}>{text}</li>
            ))}
          </ul>
          <a href={`${doc('docs/PROTECTIONS.md')}#known-limits`}>Read the known limits</a>
        </aside>
      </div>
      <ul className="repo">
        {SOURCE_LINKS.map(({ href, name, text }) => (
          <li key={name}>
            <a href={href}>
              <span>
                <strong>{name}</strong>
                <span>{text}</span>
              </span>
              <IconArrowUpRight size={22} aria-hidden />
            </a>
          </li>
        ))}
      </ul>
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
          <a href="./licences.txt">Third-party licences</a>
        </nav>
      </div>
    </footer>
  )
}

export default function App() {
  const [detected, setDetected] = useState<Platform>('windows')
  const [platform, choose] = useState<Platform>('windows')
  const [supported, setSupported] = useState(true)
  const [details, setDetails] = useState<Details | null>(null)
  useEffect(() => {
    const found = platformOf(navigator.userAgent)
    setSupported(canInstall(navigator.userAgent))
    if (found === 'windows') return
    setDetected(found)
    choose(found)
  }, [])
  const [fonts, setFonts] = useState(false)
  const moved = useRef(false)
  useEffect(() => {
    const stop = () => {
      moved.current = true
    }
    const inputs = ['wheel', 'touchmove', 'keydown', 'pointerdown'] as const
    for (const input of inputs) addEventListener(input, stop, { passive: true })
    document.fonts.ready.then(() => setFonts(true))
    return () => {
      for (const input of inputs) removeEventListener(input, stop)
    }
  }, [])
  useEffect(() => {
    if (!moved.current && location.hash) document.getElementById(location.hash.slice(1))?.scrollIntoView()
  }, [detected, details, fonts])
  useEffect(() => {
    let gone = false
    findDetails().then((found) => {
      if (!gone) setDetails(found)
    })
    return () => {
      gone = true
    }
  }, [])
  const shared = { detected, platform, choose, details }
  return (
    <div id="top">
      <a className="skip" href="#main">
        Skip to content
      </a>
      <Header />
      <main id="main">
        <Hero platform={platform} supported={supported} />
        <Facts />
        <GroupSteps {...shared} />
        <Blocks />
        <Play />
        <DownloadSection {...shared} />
        <Source details={details} />
        <Questions />
      </main>
      <Footer />
    </div>
  )
}
