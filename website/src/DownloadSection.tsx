// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { IconBrandWindows, IconDeviceGamepad2, IconExternalLink } from '@tabler/icons-react'
import { RELEASES } from './links'
import { useDownload, type DownloadState } from './useDownload'

function Files({ state }: { state: DownloadState }) {
  if (state.kind === 'loading') return <div className="files-wait" role="status">Looking for the latest release...</div>
  if (state.kind === 'none') {
    return (
      <div role="status">
        <p className="files-note"><strong>There is no public release yet.</strong> The first one will appear here.</p>
        {state.tests && <p className="files-tests"><a href={RELEASES}>Test versions</a> are for people helping to find problems.</p>}
      </div>
    )
  }
  if (state.kind === 'failed') {
    return (
      <div role="status">
        <p className="files-note">The latest release could not be loaded here. You can look for it on GitHub.</p>
        <a className="button primary" href={RELEASES}><IconExternalLink size={20} aria-hidden />Releases page</a>
      </div>
    )
  }
  const { version, page, windows, linux, sums } = state.download
  return (
    <div role="status">
      <div className="buttons">
        <a className="button primary" href={windows}><IconBrandWindows size={20} aria-hidden />Windows</a>
        {linux && <a className="button" href={linux}><IconDeviceGamepad2 size={20} aria-hidden />Linux and Steam Deck</a>}
      </div>
      <p className="files-note">
        Version {version}. <a href={page}>Release notes</a>{sums && <> and <a href={sums}>checksums</a></>}
      </p>
    </div>
  )
}

export default function DownloadSection() {
  const state = useDownload()
  return (
    <section id="download" className="download">
      <div className="wrap download-grid">
        <div>
          <h2>Download BlackOps3Patch</h2>
          <p className="lead">Free, with no account. You need the Steam version of the game, fully updated.</p>
          <Files state={state} />
        </div>
        <div className="download-help">
          <h3>Windows may warn you</h3>
          <p>The installer is not signed, so SmartScreen can say "Windows protected your PC". Check the file first, then choose <strong>More info</strong> and <strong>Run anyway</strong>.</p>
          <h3>Check the file</h3>
          <p>Run this in the download folder and compare the result with the checksums. If they differ, delete the file.</p>
          <code className="command">Get-FileHash BlackOps3Patch.exe</code>
          <p>With the <a href="https://cli.github.com">GitHub CLI</a>, you can also check that the file was built from this project's source.</p>
          <code className="command">gh attestation verify BlackOps3Patch.exe --repo SensitiveWebUser/blackops3patch</code>
        </div>
      </div>
    </section>
  )
}
