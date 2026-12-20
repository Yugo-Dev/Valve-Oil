import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it, vi } from 'vitest'

const data = vi.hoisted(() => ({ open: true, entries: Array.from({ length: 180 }, (_, id) => ({ id, message: String(id), type: 'response', time: 1 })) }))
vi.mock('./home-deck/fold', () => ({ useFold: () => [data.open, () => {}], FoldTitle: ({ children }: { children: React.ReactNode }) => createElement('button', null, children) }))
vi.mock('./console/store', () => ({
  useConsoleEntries: () => ({ shown: data.entries, loaded: true }),
  useConsoleSettings: () => ({ flip: false }),
  useGcodeHelp: () => ({ known: new Set<string>() }),
}))
vi.mock('./console/ConsoleOutput', () => ({ ConsoleOutput: ({ entries, showTime }: { entries: unknown[]; showTime: boolean }) => createElement('div', { 'data-lines': entries.length, 'data-time': showTime }) }))
vi.mock('./console/ConsoleTools', () => ({ ConsoleTools: ({ shown, iconOnly, commands }: { shown: unknown[]; iconOnly?: boolean; commands?: boolean }) => createElement('div', { 'data-tools': shown.length, 'data-icon-only': iconOnly, 'data-commands': commands ?? true }) }))
vi.mock('./visibility', () => ({ useDebounced: <T,>(v: T) => v }))
vi.mock('./console/CommandInput', () => ({ CommandInput: () => createElement('input') }))
vi.mock('../lib/router', () => ({ href: () => '#/console' }))
vi.mock('../i18n', () => ({ t: (key: string) => key }))

import { MiniConsole } from './MiniConsole'

const render = (props: { timestamps?: boolean; limit?: 50 | 100 | 150; hideTitle?: boolean } = {}) => renderToStaticMarkup(createElement(MiniConsole, props))

describe('Home mini console', () => {
  it('uses the requested visible limit and timestamps, leaving the full store untouched', () => {
    data.open = true
    expect(render()).toContain('data-lines="150" data-time="false"')
    expect(render({ limit: 50, timestamps: true })).toContain('data-lines="50" data-time="true"')
    expect(data.entries).toHaveLength(180)
  })

  it("offers the Console screen's controls, acting on the lines the card shows", () => {
    data.open = true
    expect(render({ limit: 50 })).toContain('data-tools="50" data-icon-only="true" data-commands="true"')
    data.open = false
    expect(render()).not.toContain('data-tools=')
    expect(render({ hideTitle: true })).toContain('data-tools="150"')
    data.open = true
  })

  it('keeps the existing fold preference when ungrouped and shows grouped content without a second title', () => {
    data.open = false
    expect(render()).not.toContain('data-lines=')
    const grouped = render({ hideTitle: true, limit: 100 })
    expect(grouped).toContain('data-lines="100"')
    expect(grouped).not.toContain('app.mini_console.title')
    expect(grouped).toContain('app.mini_console.open')
    data.open = true
  })
})
