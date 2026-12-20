import { useMemo, useState, type ReactNode } from 'react'
import { Maximize2, Terminal } from 'lucide-react'
import { href } from '../lib/router'
import { t } from '../i18n'
import { ConsoleOutput } from './console/ConsoleOutput'
import { CommandInput } from './console/CommandInput'
import { ConsoleTools } from './console/ConsoleTools'
import { useConsoleEntries, useConsoleSettings, useGcodeHelp } from './console/store'
import { useDebounced } from './visibility'
import './console/console.css'
import { FoldTitle, useFold } from './home-deck/fold'

/** Home's folding card of recent printer messages, with the Console screen's controls and its command line. */
export function MiniConsole({ timestamps = false, limit = 150, hideTitle = false }: { timestamps?: boolean; limit?: 50 | 100 | 150; hideTitle?: boolean }) {
  const [storedOpen, toggle] = useFold('vo-home-console-open')
  const open = hideTitle || storedOpen
  const title = hideTitle ? null : (
    <h3 className="card-title m-0!">
      <FoldTitle open={open} onToggle={toggle}>
        <Terminal size={14} /> {t('app.mini_console.title')}
      </FoldTitle>
    </h3>
  )
  // Folded, the card filters no lines and asks Klipper for no command help.
  if (!open) return <section className="card folded">{title}</section>
  return <OpenMiniConsole title={title} timestamps={timestamps} limit={limit} />
}

function OpenMiniConsole({ title, timestamps, limit }: { title: ReactNode; timestamps: boolean; limit: 50 | 100 | 150 }) {
  const [search, setSearch] = useState('')
  const filter = useDebounced(search)
  const { shown, loaded } = useConsoleEntries(filter)
  const { flip } = useConsoleSettings()
  const { known } = useGcodeHelp()
  const recent = useMemo(() => shown.slice(-limit), [shown, limit])
  const input = <CommandInput compact dropUp={!flip} />
  const full = (
    <a href={href('console')} className="iconbtn -my-1.5 h-7 w-7" title={t('app.mini_console.open')} aria-label={t('app.mini_console.open')}>
      <Maximize2 size={14} />
    </a>
  )
  return (
    <section className="card grow flex flex-col gap-2.5">
      {title && (
        <div className="flex items-center gap-2">
          {title}
          <span className="ml-auto">{full}</span>
        </div>
      )}
      <div className="@container flex flex-wrap items-center gap-1.5">
        <ConsoleTools shown={recent} search={search} onSearch={setSearch} iconOnly />
        {!title && <span className="ml-auto">{full}</span>}
      </div>
      {flip && input}
      <ConsoleOutput entries={recent} known={known} search={filter} flip={flip} showTime={timestamps} empty={!loaded ? t('common.loading') : filter ? t('console.no_match') : t('console.empty')} className="grow-body min-h-[160px] flex-1 max-md:h-[300px] max-md:flex-none md:h-0" />
      {!flip && input}
    </section>
  )
}
