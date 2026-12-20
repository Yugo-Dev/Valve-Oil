import { useState } from 'react'
import { BookOpen } from 'lucide-react'
import { useMedia, useWide } from '../lib/browser'
import { ConsoleOutput } from '../components/console/ConsoleOutput'
import { CommandInput } from '../components/console/CommandInput'
import { CommandList } from '../components/console/CommandList'
import { ConsoleTools } from '../components/console/ConsoleTools'
import { useConsoleEntries, useConsoleSettings, useGcodeHelp } from '../components/console/store'
import { useDebounced } from '../components/visibility'
import { DashboardPage, regionPage, type GridDefinition } from '../dashboard'
import '../components/console/console.css'
import { t } from '../i18n'

export function consoleLayout(flip: boolean, wide: boolean): GridDefinition {
  return { mode: 'flow', columns: wide ? 2 : 1, gap: 14, placements: [
    { id: flip ? 'input' : 'output', x: 0, y: 0, width: 1, sizing: flip ? 'intrinsic' : 'fill' },
    { id: flip ? 'output' : 'input', x: 0, y: 1, width: 1, sizing: flip ? 'fill' : 'intrinsic' },
    ...(wide ? [{ id: 'commands', x: 1, y: 0, width: 1, sizing: 'fill' as const }] : []),
  ] }
}

/** Full scrollback, filters and command history, with one mounted input through Flip. */
export function ConsoleScreen() {
  const [search, setSearch] = useState('')
  const settings = useConsoleSettings()
  const filter = useDebounced(search)
  const { shown, loaded } = useConsoleEntries(filter)
  const { known } = useGcodeHelp()
  const desktop = useWide()
  const wide = useMedia('(min-width: 1280px)')
  const definition = regionPage({
    route: 'console',
    title: t('console.title'),
    actions: <ConsoleTools shown={shown} search={search} onSearch={setSearch} commands={!wide} />,
    regions: {
      input: () => <section className="card p-3!"><CommandInput autoFocus={desktop} dropUp={!settings.flip} /></section>,
      output: () => <section className="card flex min-h-0 flex-col p-3!"><ConsoleOutput className="flex-1" entries={shown} known={known} search={filter} flip={settings.flip} empty={!loaded ? t('common.loading') : filter ? t('console.no_match') : t('console.empty')} /></section>,
      commands: () => <section className="card flex min-h-0 flex-col"><h3 className="card-title"><BookOpen size={14} /> {t('console.commands')}</h3><CommandList className="flex-1" /></section>,
    },
    grid: consoleLayout(settings.flip, wide),
    phone: consoleLayout(settings.flip, false),
  })
  return <DashboardPage definition={definition} />
}
