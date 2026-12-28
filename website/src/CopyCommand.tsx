// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
import { useEffect, useState } from 'react'
import { IconCheck, IconCopy } from '@tabler/icons-react'
import { SITE } from './links'

function copyWithSelection(text: string) {
  const field = document.createElement('textarea')
  field.value = text
  field.setAttribute('readonly', '')
  field.className = 'sr'
  document.body.append(field)
  field.select()
  let done = false
  try {
    done = document.execCommand('copy')
  } catch {
    done = false
  }
  field.remove()
  return done
}

function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }) {
  const [said, setSaid] = useState<'copied' | 'failed' | null>(null)
  const [clicks, setClicks] = useState(0)
  useEffect(() => {
    if (!said) return
    const timer = setTimeout(() => setSaid(null), 2500)
    return () => clearTimeout(timer)
  }, [said, clicks])
  const copy = async () => {
    setClicks((count) => count + 1)
    try {
      await navigator.clipboard.writeText(text)
      setSaid('copied')
    } catch {
      setSaid(copyWithSelection(text) ? 'copied' : 'failed')
    }
  }
  return (
    <button type="button" className="button" data-said={said ?? undefined} onClick={copy}>
      {said === 'copied' ? <IconCheck size={18} aria-hidden /> : <IconCopy size={18} aria-hidden />}
      <span aria-live="polite">{said === 'copied' ? 'Copied' : said === 'failed' ? "Couldn't copy" : label}</span>
    </button>
  )
}

export function ShareLink() {
  return <CopyButton text={SITE} label="Copy link for your friends" />
}

export default function CopyCommand({ text }: { text: string }) {
  return (
    <div className="copy">
      <code className="command">{text}</code>
      <CopyButton text={text} />
    </div>
  )
}
