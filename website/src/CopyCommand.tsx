// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState } from 'react'
import { IconCheck, IconCopy } from '@tabler/icons-react'

export default function CopyCommand({ text }: { text: string }) {
  const [said, setSaid] = useState<'copied' | 'failed' | null>(null)
  useEffect(() => {
    if (!said) return
    const timer = setTimeout(() => setSaid(null), 2500)
    return () => clearTimeout(timer)
  }, [said])
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text)
      setSaid('copied')
    } catch {
      setSaid('failed')
    }
  }
  return (
    <div className="copy">
      <code className="command">{text}</code>
      <button type="button" className="button" onClick={copy}>
        {said === 'copied' ? <IconCheck size={18} aria-hidden /> : <IconCopy size={18} aria-hidden />}
        <span aria-live="polite">{said === 'copied' ? 'Copied' : said === 'failed' ? 'Select and copy' : 'Copy'}</span>
      </button>
    </div>
  )
}
