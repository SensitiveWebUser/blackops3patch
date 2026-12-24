// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import InstallationPanel from './InstallationPanel'
import DebuggingPanel from './DebuggingPanel'
import ModAnswersPanel from './ModAnswersPanel'
import ToolPanel from './ToolPanel'
import AboutPanel from './AboutPanel'
import * as ipc from '../../lib/ipc'
import type { ComponentProps } from 'react'

interface Props {
  install: ComponentProps<typeof InstallationPanel>
  debugging: Omit<ComponentProps<typeof DebuggingPanel>, 'info'> & { info: ComponentProps<typeof DebuggingPanel>['info'] | null }
  mods: ComponentProps<typeof ModAnswersPanel>
  tool: ComponentProps<typeof ToolPanel>
}

export default function AdvancedPane({ install, debugging, mods, tool }: Props) {
  const info = tool.info
  return (
    <>
      <InstallationPanel {...install} />
      {debugging.info && <DebuggingPanel {...debugging} info={debugging.info} />}
      <ModAnswersPanel {...mods} />
      <ToolPanel {...tool} />
      {info && <AboutPanel license={info.license} sourceUrl={info.source_url} loadTexts={ipc.licenceTexts} />}
    </>
  )
}
