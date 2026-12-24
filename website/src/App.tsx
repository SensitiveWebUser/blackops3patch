// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { IconBrandGithub, IconChevronDown, IconDownload } from '@tabler/icons-react'
import appLight from './images/app-light.webp'
import appDark from './images/app-dark.webp'
import accessLight from './images/access-light.webp'
import accessDark from './images/access-dark.webp'
import setupLight from './images/setup-light.webp'
import setupDark from './images/setup-dark.webp'
import CopyCommand from './CopyCommand'
import DownloadSection from './DownloadSection'
import Themed from './Themed'
import { REPO, doc } from './links'

const ALLOW_RUN = 'chmod +x BlackOps3Patch'
const LAUNCH_OPTION = 'WINEDLLOVERRIDES="dsound=n,b" %command%'

const QUESTIONS: [string, string][] = [
  ['What happens when the game updates?', 'If the patch does not know the new version, it says so and stays off. The game still runs, but unprotected, until a new patch is out.'],
  ['Can I still use dedicated servers?', 'Yes, with the connect console command. Servers run the unpatched game, so the check between patched players does not apply there. This is still being tested.'],
  ['Why can I not hear other players?', 'Voice chat is off by default. Turn on Hear voice chat on the Advanced tab, then restart the game.'],
  ['Does it collect anything about me?', 'No. The patch uploads nothing. The installer goes online only to look for a newer version, and only if you ask it to.'],
  ['How do I remove it?', 'Open the installer, go to the Advanced tab and choose Uninstall. Your game files are left as they were. On Linux, also clear the Steam launch option.'],
]

function Header() {
  return (
    <header className="nav">
      <div className="wrap nav-row">
        <a className="brand" href="#top">BlackOps3Patch</a>
        <nav aria-label="Main">
          <a href="#blocks">What it does</a>
          <a href="#install">Install</a>
          <a href="#questions">Questions</a>
          <a className="nav-github" href={REPO}><IconBrandGithub size={20} aria-hidden /><span>GitHub</span></a>
        </nav>
      </div>
    </header>
  )
}

function Hero() {
  return (
    <section className="wrap hero">
      <div>
        <h1>Safer online play for Black Ops III</h1>
        <p className="lead">Blocks harmful data other players can send to your game, and fixes known crashes. Free and open source.</p>
        <div className="buttons">
          <a className="button primary" href="#download"><IconDownload size={20} aria-hidden />Download</a>
          <a className="button" href={REPO}><IconBrandGithub size={20} aria-hidden />GitHub</a>
        </div>
      </div>
      <Themed eager className="shot" light={appLight} dark={appDark} width={1280} height={940}
        alt="The installer's Basic tab. It says Protected, and shows the player name, network password and Friends only settings." />
    </section>
  )
}

function Blocks() {
  return (
    <section id="blocks" className="wrap">
      <h2>What it does for you</h2>
      <div className="cells">
        <article className="cell cell-wide cell-accent">
          <h3>Checks what other players send</h3>
          <p>Lobby messages are checked before the game acts on them. Broken and oversized ones are dropped.</p>
        </article>
        <article className="cell cell-tint">
          <h3>Catches known crashes</h3>
          <p>Several faults that used to close the game are caught, so you can keep playing.</p>
        </article>
        <article className="cell">
          <h3>Trims oversized map data</h3>
          <p>Map data too long for its memory is cut to fit. Maps and mods can still run programs on your PC, so only use ones you trust.</p>
        </article>
        <article className="cell cell-wide cell-shot">
          <div>
            <h3>Lets you choose who gets in</h3>
            <p>Only Steam friends can join you by default. Set a password to keep a lobby to your group.</p>
          </div>
          <Themed light={accessLight} dark={accessDark} width={1196} height={176} alt="The network password box, and the Friends only switch turned on." />
        </article>
      </div>
      <p className="more"><a href={doc('docs/PROTECTIONS.md')}>Read the full list of protections</a></p>
    </section>
  )
}

function Everyone() {
  return (
    <section className="everyone">
      <div className="wrap">
        <h2>Everyone you play with needs it</h2>
        <p>Players with and without the patch cannot join each other. Send your friends this page, and make sure you all use the same version.</p>
      </div>
    </section>
  )
}

function Install() {
  return (
    <section id="install" className="wrap install">
      <div>
        <h2>Set up in a few minutes</h2>
        <ol className="steps">
          <li><strong>Close the game and open the installer.</strong> It looks for your game folder by itself.</li>
          <li><strong>Pick your player name.</strong> Everything else can wait.</li>
          <li><strong>Choose Install.</strong> Then start the game from Steam as usual.</li>
        </ol>
      </div>
      <Themed className="shot" light={setupLight} dark={setupDark} width={1280} height={940}
        alt="The installer's last setup step, with the Install BlackOps3Patch button." />
      <div className="linux">
        <h3>On Linux and Steam Deck</h3>
        <p>Before you open the installer, allow it to run. In your file manager, open its Properties and tick the option to run it as a program, or use this command in the download folder. It needs WebKitGTK 2.44 or later.</p>
        <CopyCommand text={ALLOW_RUN} />
        <p>After installing, right-click the game in Steam, open Properties, and paste this into Launch options. Without it, the patch does not load.</p>
        <CopyCommand text={LAUNCH_OPTION} />
      </div>
    </section>
  )
}

function Questions() {
  return (
    <section id="questions" className="wrap questions">
      <h2>Questions</h2>
      {QUESTIONS.map(([question, answer]) => (
        <details key={question}>
          <summary>{question}<IconChevronDown size={20} aria-hidden /></summary>
          <p>{answer}</p>
        </details>
      ))}
    </section>
  )
}

function Footer() {
  return (
    <footer>
      <div className="wrap foot">
        <p>BlackOps3Patch is a volunteer project. It is not affiliated with or endorsed by Activision, Treyarch or Valve. Call of Duty and Black Ops are trademarks of Activision Publishing, Inc.</p>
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
  return (
    <div id="top">
      <a className="skip" href="#main">Skip to content</a>
      <Header />
      <main id="main">
        <Hero />
        <Blocks />
        <Everyone />
        <Install />
        <DownloadSection />
        <Questions />
      </main>
      <Footer />
    </div>
  )
}
