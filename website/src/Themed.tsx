// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
type Props = { light: string, dark: string, alt: string, width: number, height: number, className?: string, eager?: boolean }

export default function Themed({ light, dark, alt, width, height, className, eager = false }: Props) {
  return (
    <picture>
      <source srcSet={dark} media="(prefers-color-scheme: dark)" />
      <img className={className} src={light} alt={alt} width={width} height={height} loading={eager ? 'eager' : 'lazy'} fetchPriority={eager ? 'high' : 'auto'} />
    </picture>
  )
}
