// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import type { ReactNode } from 'react'
import { IconDeviceGamepad2, IconDownload, IconSend } from '@tabler/icons-react'
import setupLight from './images/setup-light.webp'
import setupDark from './images/setup-dark.webp'
import CopyCommand, { ShareLink } from './CopyCommand'
import { SYSTEMS, sizeOf, type Props } from './DownloadSection'
import Themed from './Themed'
import { startingWith, type Platform } from './platform'
import type { Details } from './releases'

const LAUNCH_OPTION = 'WINEDLLOVERRIDES="dsound=n,b" %command%'

type Step = [title: string, body: ReactNode]

const INSTALL: Step = ['Follow the setup', 'It looks for your game folder for you. Pick your player name, click Install BlackOps3Patch, then Done.']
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
        Windows may say "Windows protected your PC", because the installer isn't signed. Click <strong>More info</strong>, then <strong>Run anyway</strong>.
      </>,
    ],
    INSTALL,
  ],
  deck: [
    ['Switch to Desktop Mode', 'Close the game, hold the power button and pick Switch to Desktop. Open this page again there.'],
    [
      'Open the installer',
      `First, right-click the file, click Properties, then Permissions, and tick the box that lets it run as a program. Then open it. If it won't open, see "Installer won't open?" further down.`,
    ],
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

const stepsFor = (platform: Platform, details: Details | null): Step[] => {
  const { name, href } = SYSTEMS[platform]
  const size = sizeOf(platform, details)
  const download: Step = [
    'Download the installer',
    <a className="button" href={href}>
      <IconDownload size={20} aria-hidden />
      <span>Download for {name}</span>
      {size && <span className="size">{size}</span>}
    </a>,
  ]
  const at = platform === 'deck' ? 1 : 0
  return [...STEPS[platform].slice(0, at), download, ...STEPS[platform].slice(at)]
}

function Steps({ platform, details }: { platform: Platform; details: Details | null }) {
  return (
    <ol className="steps">
      {stepsFor(platform, details).map(([title, body]) => (
        <li key={title}>
          <strong>{title}</strong>
          <div>{body}</div>
        </li>
      ))}
    </ol>
  )
}

export default function GroupSteps({ detected, platform, choose, details }: Props) {
  return (
    <section id="setup" className="flow">
      <div className="wrap">
        <h2>You're only 3 steps away</h2>
        <p className="lead">Everyone you play with needs the patch. It takes a few minutes.</p>
        <ol className="path">
          <li className="stage">
            <span className="rail" aria-hidden />
            <span className="node" aria-hidden>
              <IconDownload size={26} />
            </span>
            <div className="stage-split">
              <div>
                <h3>Get the patch</h3>
                <div className="picker" role="group" aria-label="Show the steps for">
                  {startingWith(detected).map((id) => (
                    <button key={id} type="button" aria-pressed={id === platform} onClick={() => choose(id)}>
                      {SYSTEMS[id].name}
                    </button>
                  ))}
                </div>
                <noscript>
                  <h4 className="system-name">{SYSTEMS.windows.name}</h4>
                </noscript>
                <Steps key={platform} platform={platform} details={details} />
                <noscript>
                  {(['deck', 'linux'] as const).map((id) => (
                    <div key={id}>
                      <h4 className="system-name">{SYSTEMS[id].name}</h4>
                      <Steps platform={id} details={null} />
                    </div>
                  ))}
                </noscript>
              </div>
              <Themed
                className="shot"
                light={setupLight}
                dark={setupDark}
                width={1280}
                height={700}
                alt="The installer's last setup step, with the Install BlackOps3Patch button."
              />
            </div>
          </li>
          <li className="stage">
            <span className="rail" aria-hidden />
            <span className="node" aria-hidden>
              <IconSend size={26} />
            </span>
            <div className="stage-split">
              <div>
                <h3>Send it to your friends</h3>
                <p>Paste the link in your group chat. Everyone should use the newest version{details && <> ({details.version})</>}, or you may not be able to join each other.</p>
                <ShareLink />
              </div>
              <p className="tip">
                <strong>Want only your group in?</strong> Everyone sets the same network password in the installer. It can make one for you.
              </p>
            </div>
          </li>
          <li className="stage">
            <span className="node" aria-hidden>
              <IconDeviceGamepad2 size={26} />
            </span>
            <div>
              <h3>Play together</h3>
              <p>Start the game from Steam and invite each other like you normally would. Friends only is on by default. Set a network password to choose exactly who can join.</p>
              <p className="note">You won't hear other players at first. You can change that in the installer's Advanced tab.</p>
            </div>
          </li>
        </ol>
      </div>
    </section>
  )
}
