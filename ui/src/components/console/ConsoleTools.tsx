import { useState } from 'react'
import { ArrowDownUp, BookOpen, Copy, Eraser } from 'lucide-react'
import { Dialog, SearchField } from '../ui'
import { toast } from '../toast'
import { CommandList } from './CommandList'
import { FilterMenu, FiltersDialog } from './Filters'
import { useConsoleSettings } from './store'
import type { ConsoleEntry } from './model'
import { copyText } from './clipboard'
import { locale, t } from '../../i18n'

/**
 * The console's controls, the same on the Console screen and Home's Console card (#814): search, filters, Flip, Copy
 * of the lines shown, Clear, and the command list. `commands` is false where the list already shows beside the lines.
 * `iconOnly` drops the button labels, for a Home card, whose row is an `@container` so a narrow card puts search on
 * its own line.
 */
export function ConsoleTools({ shown, search, onSearch, commands = true, iconOnly = false }: { shown: ConsoleEntry[]; search: string; onSearch: (v: string) => void; commands?: boolean; iconOnly?: boolean }) {
  const [manage, setManage] = useState(false)
  const [list, setList] = useState(false)
  const settings = useConsoleSettings()
  const label = iconOnly ? 'sr-only' : 'max-sm:hidden'
  return (
    <>
      <SearchField className={iconOnly ? 'w-full @[22rem]:w-auto @[22rem]:min-w-[120px] @[22rem]:flex-1' : 'min-w-[140px] flex-1 sm:max-w-[240px] sm:flex-none'} inputClassName="py-1.5!" placeholder={t('console.search')} value={search} onChange={onSearch} aria-label={t('console.search')} spellCheck={false} clearLabel={t('console.clear_search')} />
      <FilterMenu onManage={() => setManage(true)} iconOnly={iconOnly} />
      <button type="button" className={`btn btn-sm ${settings.flip ? 'text-accent-ink' : ''}`} onClick={() => settings.setFlip(!settings.flip).catch(() => {})} title={t('console.flip_hint')} aria-pressed={settings.flip}>
        <ArrowDownUp size={14} />
        <span className={label}>{t('console.flip')}</span>
      </button>
      {shown.length > 0 && (
        <button type="button" className="btn btn-sm" onClick={() => copyLines(shown)} title={t('console.copy_hint')}>
          <Copy size={14} />
          <span className={label}>{t('console.copy')}</span>
        </button>
      )}
      <button type="button" className="btn btn-sm" onClick={() => settings.clear().catch(() => {})} title={t('console.clear_hint')}>
        <Eraser size={14} />
        <span className={label}>{t('console.clear')}</span>
      </button>
      {commands && (
        <button type="button" className="btn btn-sm" onClick={() => setList(true)} title={t('console.commands')}>
          <BookOpen size={14} />
          <span className={iconOnly ? 'sr-only' : ''}>{t('console.commands')}</span>
        </button>
      )}
      <FiltersDialog open={manage} onClose={() => setManage(false)} />
      <Dialog open={list && commands} onClose={() => setList(false)} title={t('console.commands')} size="wide">
        <CommandList className="h-[min(70dvh,640px)]" onPick={() => setList(false)} />
      </Dialog>
    </>
  )
}

function copyLines(entries: ConsoleEntry[]) {
  const text = entries.map((e) => `${e.time ? new Date(e.time * 1000).toLocaleTimeString(locale()) + ' ' : ''}${e.type === 'command' ? '$ ' : ''}${e.message}`).join('\n')
  copyText(text).then(
    () => toast(t('console.copied', { count: entries.length })),
    () => toast(t('console.copy_failed'), 'error'),
  )
}
