// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { IconBrandUbuntu, IconBrandWindows, IconChevronDown, IconDeviceGamepad2, IconDownload } from '@tabler/icons-react'
import CopyCommand from './CopyCommand'
import { GAME_VERSION, LINUX_FILE, RELEASES, REPO, SUMS_FILE, WINDOWS_FILE } from './links'
import { startingWith, type Platform } from './platform'
import type { Details } from './releases'

export const SYSTEMS = {
  windows: { name: 'Windows', Icon: IconBrandWindows, href: WINDOWS_FILE, text: "For most PCs. If you're not sure, pick this one." },
  deck: { name: 'Steam Deck', Icon: IconDeviceGamepad2, href: LINUX_FILE, text: "Install it in Desktop Mode. If the installer won't open, copy the files in yourself." },
  linux: { name: 'Linux', Icon: IconBrandUbuntu, href: LINUX_FILE, text: 'For Ubuntu 24.04 or newer. Other systems need WebKitGTK 2.44 or newer.' },
} as const

export type Props = { detected: Platform; platform: Platform; choose: (platform: Platform) => void; details: Details | null }

export const sizeOf = (id: Platform, details: Details | null) => (id === 'windows' ? details?.windowsSize : details?.linuxSize)

export default function DownloadSection({ detected, platform, choose, details }: Props) {
  return (
    <section id="download" className="download">
      <div className="wrap">
        <h2>Download BlackOps3Patch</h2>
        <p className="lead">You need Black Ops III on Steam. We support the {GAME_VERSION}, which is the one Steam installs today.</p>
        <div className="systems">
          {startingWith(detected).map((id) => {
            const { name, Icon, href, text } = SYSTEMS[id]
            const size = sizeOf(id, details)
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
          {details && <>Version {details.version}. </>}
          <a href={`${RELEASES}/latest`}>See what's in this version</a>
        </p>
        <div className="extras">
          <details>
            <summary>
              Installer won't open?
              <IconChevronDown size={20} aria-hidden />
            </summary>
            <div>
              <p>
                You can copy the files in yourself. Download the <a href={details?.zip ?? `${RELEASES}/latest`}>zip with the two patch files</a>, close the game, then copy{' '}
                <code>blackops3patch.dll</code> and <code>dsound.dll</code> next to <code>BlackOps3.exe</code>. If there's already a <code>dsound.dll</code> there, save a copy of
                it first.
              </p>
              <p>On Steam Deck and Linux, you also need the Steam setting from the steps above.</p>
              <p>This can happen on a Steam Deck, because SteamOS may be missing a part the installer needs.</p>
            </div>
          </details>
          <details>
            <summary>
              Something went wrong?
              <IconChevronDown size={20} aria-hidden />
            </summary>
            <div>
              <p>
                Close the game, open the installer and click <strong>Repair</strong> on the Advanced tab. If that doesn't help, <a href={`${REPO}/issues`}>tell us on GitHub</a>.
              </p>
            </div>
          </details>
          <details>
            <summary>
              Want to check your download?
              <IconChevronDown size={20} aria-hidden />
            </summary>
            <div>
              <p>
                This is optional. {platform === 'windows' ? 'Open PowerShell' : 'Open a terminal'} in your downloads folder and run this. The result should match the one in the{' '}
                <a href={SUMS_FILE}>checksums file</a>. Capital letters don't matter. If it doesn't match, delete the download.
              </p>
              <CopyCommand text={platform === 'windows' ? 'Get-FileHash BlackOps3Patch.exe' : 'sha256sum BlackOps3Patch'} />
            </div>
          </details>
        </div>
      </div>
    </section>
  )
}
