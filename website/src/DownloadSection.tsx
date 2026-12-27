// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState, type ReactNode } from 'react'
import { IconBrandUbuntu, IconBrandWindows, IconDeviceGamepad2, IconDownload } from '@tabler/icons-react'
import setupLight from './images/setup-light.webp'
import setupDark from './images/setup-dark.webp'
import CopyCommand from './CopyCommand'
import Themed from './Themed'
import { GAME_VERSION, LINUX_FILE, RELEASES, SUMS_FILE, WINDOWS_FILE } from './links'
import type { Platform } from './platform'
import { findDetails, type Details } from './releases'

const LAUNCH_OPTION = 'WINEDLLOVERRIDES="dsound=n,b" %command%'

const SYSTEMS = [
  { id: 'windows', name: 'Windows', Icon: IconBrandWindows, href: WINDOWS_FILE, text: "For most PCs. If you're not sure, pick this one." },
  { id: 'deck', name: 'Steam Deck', Icon: IconDeviceGamepad2, href: LINUX_FILE, text: "Install it in Desktop Mode. If the installer won't open, copy the files in yourself." },
  { id: 'linux', name: 'Linux', Icon: IconBrandUbuntu, href: LINUX_FILE, text: 'For Ubuntu 24.04 or newer. Other systems need WebKitGTK 2.44 or newer.' },
] as const

type Step = [title: string, body: ReactNode]

const INSTALL: Step = ['Follow the setup', 'It looks for your game folder for you. Pick your player name, then click Install.']
const LAUNCH: Step = [
  'Add one Steam setting',
  <>
    In Steam, right-click the game, click Properties, and paste this into Launch options. The patch won't work without it.
    <CopyCommand text={LAUNCH_OPTION} />
  </>,
]

const STEPS: Record<Platform, Step[]> = {
  windows: [
    [
      'Close the game and open the file you downloaded',
      <>
        Windows may say "Windows protected your PC", because we haven't paid to have the installer signed. Click <strong>More info</strong>, then <strong>Run anyway</strong>.
      </>,
    ],
    INSTALL,
    ['Play', 'Start the game from Steam like you normally would. You only need to install it once.'],
  ],
  deck: [
    ['Switch to Desktop Mode', 'Close the game, hold the power button and pick Switch to Desktop. Then download the installer from there.'],
    ['Open the installer', 'First, right-click the file, click Properties, then Permissions, and tick the box that lets it run as a program. Then open it.'],
    INSTALL,
    LAUNCH,
  ],
  linux: [
    [
      'Open the installer',
      <>
        Close the game first. Then open the file's Properties and tick the box that lets it run as a program, or run this command in your downloads folder.
        <CopyCommand text="chmod +x BlackOps3Patch" />
      </>,
    ],
    INSTALL,
    LAUNCH,
  ],
}

type Props = { platform: Platform; choose: (platform: Platform) => void }

function Guide({ platform, choose }: Props) {
  return (
    <div id="setup" className="guide">
      <div>
        <h3>How to install it</h3>
        <div className="picker" role="group" aria-label="Show the steps for">
          {SYSTEMS.map(({ id, name }) => (
            <button key={id} type="button" aria-pressed={id === platform} onClick={() => choose(id)}>
              {name}
            </button>
          ))}
        </div>
        <ol key={platform} className="steps">
          {STEPS[platform].map(([title, body]) => (
            <li key={title}>
              <strong>{title}</strong>
              <div>{body}</div>
            </li>
          ))}
        </ol>
      </div>
      <Themed className="shot" light={setupLight} dark={setupDark} width={1280} height={700} alt="The installer's last setup step, with the Install BlackOps3Patch button." />
    </div>
  )
}

export default function DownloadSection({ platform, choose }: Props) {
  const [details, setDetails] = useState<Details | null>(null)
  useEffect(() => {
    let gone = false
    findDetails().then((found) => {
      if (!gone) setDetails(found)
    })
    return () => {
      gone = true
    }
  }, [])
  return (
    <section id="download" className="download">
      <div className="wrap">
        <h2>Download BlackOps3Patch</h2>
        <p className="lead">It's free and you don't need an account. You need Black Ops III on Steam. We support the {GAME_VERSION}, which is the one Steam installs today.</p>
        <div className="systems">
          {SYSTEMS.map(({ id, name, Icon, href, text }) => {
            const size = id === 'windows' ? details?.windowsSize : details?.linuxSize
            return (
              <article key={id} className="system" data-chosen={id === platform || undefined}>
                <Icon size={34} stroke={1.75} aria-hidden />
                <h3>{name}</h3>
                <p>{text}</p>
                <a className={`button${id === platform ? ' primary' : ''}`} href={href} onClick={() => choose(id)}>
                  <IconDownload size={20} aria-hidden />
                  <span>
                    Download<span className="sr"> for {name}</span>
                  </span>
                  {size && <span className="size">{size}</span>}
                </a>
              </article>
            )
          })}
        </div>
        <p className="release">
          {details && <>Version {details.version}. </>}It's in active development, so you may run into bugs. <a href={`${RELEASES}/latest`}>See what's in this version</a>
        </p>
        <Guide platform={platform} choose={choose} />
        <div className="extras">
          <details>
            <summary>Installer won't open?</summary>
            <div>
              <p>
                You can copy the files in yourself. Download the <a href={details?.zip ?? `${RELEASES}/latest`}>zip with the two patch files</a>, close the game, then copy{' '}
                <code>blackops3patch.dll</code> and <code>dsound.dll</code> next to <code>BlackOps3.exe</code>. If there's already a <code>dsound.dll</code> there, save a copy of
                it first.
              </p>
              <p>On Steam Deck and Linux, you also need the Steam setting from the steps above.</p>
              <p>This can happen on a Steam Deck, because SteamOS may not include WebKitGTK, which the installer needs.</p>
            </div>
          </details>
          <details>
            <summary>Want to check your download?</summary>
            <div>
              <p>
                This is optional. {platform === 'windows' ? 'Open PowerShell' : 'Open a terminal'} in your downloads folder and run this. The result should match the one in the{' '}
                <a href={SUMS_FILE}>checksums file</a>. If it doesn't, delete the download.
              </p>
              <CopyCommand text={platform === 'windows' ? 'Get-FileHash BlackOps3Patch.exe' : 'sha256sum BlackOps3Patch'} />
            </div>
          </details>
        </div>
      </div>
    </section>
  )
}
