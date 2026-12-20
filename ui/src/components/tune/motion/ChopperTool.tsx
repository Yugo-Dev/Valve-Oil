// Chopper tuning as one of Tune → Motion's tools: each motor's state and registers, Tune, Verify, Stop, Restore and
// Stock, the live progress of a running session, and the reports in config/vo_chopper_tuning/.
import { useEffect, useMemo, useRef, useState } from 'react'
import { Download, Play, RotateCcw, ScanLine, SlidersHorizontal, Square, Trash2, Undo2 } from 'lucide-react'
import { Loading, Spinner, confirm, Notice, confirmDelete } from '../../ui'
import { attempt } from '../../toast'
import { client, useObject } from '../../../state/printer'
import { send } from '../../control/common'
import { useFolder } from '../tune-dirs'
import { PathCache } from './results'
import { confirmedMove, usePrinterFlags } from '../common'
import { fmtDateTime } from '../bed-soak-format'
import { ResultRow } from './ResultScreen'
import { MovesBody } from './Inspector'
import { areaWords, useCalibrationArea } from './area'
import { ChopperReportView } from '../ChopperReport'
import { CandidatesPanelBody, ScanChart } from '../ChopperCharts'
import { Panel, fmtSpeed } from '../PhaseCharts'
import { TuneCamera } from '../TuneCamera'
import {
  CHOPPER_COMMANDS,
  CHOPPER_FOLDER,
  CHOPPER_PROGRESS_PATH,
  CHOPPER_ROOT,
  CHOPPER_STOP_METHOD,
  canRestore,
  canStock,
  canVerify,
  chopperReportEntries,
  chopperStatus,
  parseChopperProgress,
  parseChopperReport,
  registersText,
  tuneMinutes,
  verifyMinutes,
  winnerIndex,
  type ChopperProgress,
  type ChopperReport,
  type ChopperReportEntry,
  type ChopperStatus,
} from '../chopper-tuning'
import { etaText, progressLine, stateText } from './chopper-text'
import { t } from '../../../i18n'

async function readJson(path: string, cache: RequestCache = 'no-store'): Promise<unknown> {
  const r = await fetch(client.fileUrl(CHOPPER_ROOT, path), { cache })
  if (!r.ok) throw new Error(t('tune.phase.read_failed', { status: r.status }))
  return r.json()
}

// A report is named by its session and never rewritten, so a read is kept by its path.
const reports = new PathCache<unknown>((path) => readJson(path, 'default'), 4)

const deleteReport = (path: string) => {
  reports.delete(path)
  return client.call('server.files.delete_file', { path: `${CHOPPER_ROOT}/${path}` })
}

/** progress.json is rewritten after every run; the status's progress says when to read it, not the listing. */
const notListed = (name: string) => name === 'progress.json'

type Loaded = { path: string; report: ChopperReport | null; error: string | null }

function useReport(path: string | null): Loaded | null {
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  useEffect(() => {
    if (!path) return
    let live = true
    reports.get(path).then(
      (raw) => {
        if (!live) return
        const report = parseChopperReport(raw)
        setLoaded({ path, report, error: report ? null : t('tune.chopper.not_a_report') })
      },
      (e: Error) => live && setLoaded({ path, report: null, error: e.message }),
    )
    return () => {
      live = false
    }
  }, [path])
  return path && loaded?.path === path ? loaded : null
}

/** progress.json, fetched again each time the status's progress.done changes while a session runs. */
function useProgress(status: ChopperStatus): ChopperProgress | null {
  const [progress, setProgress] = useState<ChopperProgress | null>(null)
  const done = status.progress?.done ?? null
  useEffect(() => {
    if (!status.active) return
    let live = true
    readJson(CHOPPER_PROGRESS_PATH).then(
      (raw) => live && setProgress(parseChopperProgress(raw)),
      () => undefined,
    )
    return () => {
      live = false
    }
  }, [status.active, done])
  if (!status.active && progress) setProgress(null)
  return progress
}

const kind = (e: ChopperReportEntry) => (e.kind === 'tune' ? t('tune.chopper.kind_tune') : t('tune.chopper.kind_verify'))

export default function ChopperTool() {
  const status = chopperStatus(useObject('vo_chopper_tuning'))
  const { busy, printing } = usePrinterFlags()
  const [picked, setPicked] = useState<string | null>(null)
  const { files: listed } = useFolder(CHOPPER_ROOT, CHOPPER_FOLDER, notListed)
  const entries = useMemo(() => chopperReportEntries((listed ?? []).map((f) => ({ filename: f.name, modified: f.modified }))), [listed])
  useEffect(() => {
    if (listed) reports.keepOnly(CHOPPER_FOLDER, new Set(listed.map((f) => f.path)))
  }, [listed])
  const progress = useProgress(status)

  // A session that ends with a new report shows it.
  const seen = useRef<string | null | undefined>(undefined)
  useEffect(() => {
    const last = status.lastReport
    if (seen.current === undefined) {
      seen.current = last
      return
    }
    if (last && last !== seen.current && !status.active) setPicked(last)
    seen.current = last
  }, [status.lastReport, status.active])

  const shown = status.active ? null : (entries.find((e) => e.path === picked) ?? entries[0] ?? null)
  const loaded = useReport(shown?.path ?? null)
  const block = printing ? t('motion.block.printing') : status.active ? t('motion.block.running') : busy ? t('motion.block.busy') : null

  return (
    <>
      <div className="motion-screen motion-result">
        <div className="motion-toolbar">
          <span className="motion-tag flex items-center gap-1.5">
            <SlidersHorizontal size={15} />
            {t('tune.chopper.title')}
          </span>
          {shown && <span className="motion-stat num">{`${fmtDateTime(shown.time / 1000)} · ${kind(shown)}`}</span>}
          <span className="flex-1" />
          {shown && <ReportActions entry={shown} onDeleted={() => setPicked(null)} />}
        </div>
        {!status.active && status.lastError && <Notice tone="warn" className="mt-3">{status.lastError}</Notice>}
        {status.active ? (
          <div className="pt-2">
            <Running status={status} progress={progress} />
          </div>
        ) : !status.available ? (
          <Notice tone="tip" className="mt-3">
            {status.present ? (status.reason ?? t('tune.chopper.unavailable')) : t('tune.chopper.not_loaded')}
          </Notice>
        ) : !shown ? (
          <div className="grid place-items-center px-4 py-16 text-center">
            <p className="m-0 max-w-[46ch] text-[14px] text-ink-2">{t('motion.empty.chopper')}</p>
          </div>
        ) : !loaded ? (
          <Loading className="py-16" />
        ) : loaded.error || !loaded.report ? (
          <Notice tone="warn" className="mt-3">{loaded.error}</Notice>
        ) : (
          <div className="pt-2">
            <ChopperReportView report={loaded.report} />
          </div>
        )}
      </div>
      <div className="motion-insp">
        <TuneCamera />
        <h3 className="motion-head">{t('tune.chopper.title')}</h3>
        <p className="m-0 text-[12.5px] text-ink-3">{t('tune.chopper.about')}</p>
        <p className="m-0 text-[12.5px] text-ink-3">{t('tune.chopper.use')}</p>
        {status.available && <ChopperControls status={status} block={block} />}
        <div className="sep" />
        <ReportList entries={entries} shown={shown?.path ?? null} onOpen={setPicked} />
      </div>
    </>
  )
}

const STATE_TONE = { tuned: 'tone-good', kept: 'tone-muted', stock: 'tone-muted', changed: 'tone-warn' } as const

/** Each motor's state and registers, Tune, and the actions that apply now. `block` disables them while it says why. */
export function ChopperControls({ status, block }: { status: ChopperStatus; block: string | null }) {
  const { homed } = usePrinterFlags()
  const { center, where } = areaWords(useCalibrationArea())
  const disabled = !!block
  const homesFirst = (text: string) => (homed ? text : t('tune.phase.homes_first', { moves: text }))
  const run = async (title: string, moves: string, after: string, label: string, command: string) => {
    const script = await confirmedMove(
      confirm({
        title,
        body: (
          <MovesBody>
            <p className="m-0">{homesFirst(moves)}</p>
            <p className="m-0">{after}</p>
          </MovesBody>
        ),
        confirm: label,
      }),
      command,
    )
    if (script) send(script)
  }
  const tune = () => run(t('tune.chopper.tune_title'), t('tune.chopper.tune_moves', { center, where, minutes: tuneMinutes(status) }), t('tune.chopper.tune_after'), t('tune.chopper.tune'), CHOPPER_COMMANDS.calibrate)
  const verify = () => run(t('tune.chopper.verify_title'), t('tune.chopper.verify_moves', { center, where, minutes: verifyMinutes(status) }), t('tune.chopper.verify_after'), t('tune.chopper.verify'), CHOPPER_COMMANDS.verify)
  const restore = async (stock: boolean) => {
    const ok = await confirm({
      title: stock ? t('tune.chopper.stock_title') : t('tune.chopper.restore_title'),
      body: stock ? t('tune.chopper.stock_body') : t('tune.chopper.restore_body'),
      confirm: stock ? t('tune.chopper.stock') : t('tune.chopper.restore'),
    })
    if (ok) send(stock ? CHOPPER_COMMANDS.stock : CHOPPER_COMMANDS.restore)
  }
  return (
    <div className="grid gap-3">
      <div className="grid gap-2">
        {status.motors.map((m) => (
          <div key={m.name} className="tile flex! flex-row! items-center gap-3">
            <span className="min-w-0 flex-1">
              <span className="block font-semibold">{m.name}</span>
              <span className="num block text-[12px] text-ink-3">{registersText(m.registers)}</span>
            </span>
            {m.state && <span className={`pill ${STATE_TONE[m.state]}`}>{stateText(m.state)}</span>}
          </div>
        ))}
      </div>
      {status.motors.some((m) => m.state === 'changed') && (
        <Notice tone="warn" className="text-[12.5px]">
          {t('tune.chopper.changed_hint')}
        </Notice>
      )}
      <button type="button" className="btn btn-primary btn-lg" disabled={disabled} onClick={tune}>
        <Play size={16} /> {t('tune.chopper.tune')}
      </button>
      <div className="text-[12.5px] text-ink-3">{block ?? t('tune.phase.empty_bed')}</div>
      {(canVerify(status) || canRestore(status) || canStock(status)) && (
        <div className="motion-pair flex flex-wrap gap-2">
          {canVerify(status) && (
            <button type="button" className="btn" disabled={disabled} onClick={verify}>
              <ScanLine size={15} /> {t('tune.chopper.verify')}
            </button>
          )}
          {canRestore(status) && (
            <button type="button" className="btn" disabled={disabled} onClick={() => restore(false)}>
              <RotateCcw size={15} /> {t('tune.chopper.restore')}
            </button>
          )}
          {canStock(status) && (
            <button type="button" className="btn" disabled={disabled} onClick={() => restore(true)}>
              <Undo2 size={15} /> {t('tune.chopper.stock')}
            </button>
          )}
        </div>
      )}
    </div>
  )
}

function Running({ status, progress }: { status: ChopperStatus; progress: ChopperProgress | null }) {
  const p = status.progress
  const frac = p ? Math.min(1, p.done / p.total) : 0
  const cur = progress?.current
  const verifying = (progress?.mode ?? (status.stage === 'verify' ? 'verify' : 'tune')) === 'verify'
  const [stopping, setStopping] = useState(false)
  const stop = async () => {
    setStopping(true)
    if (!(await attempt(() => client.call(CHOPPER_STOP_METHOD)))) setStopping(false)
  }
  // The motor measured now first, then the others measured so far.
  const motors = useMemo(() => {
    const list = progress?.motors ?? []
    return [...list].sort((a, b) => (a.name === cur?.motor ? -1 : b.name === cur?.motor ? 1 : a.name.localeCompare(b.name)))
  }, [progress, cur?.motor])
  return (
    <div className="grid gap-3">
      <div className="grid gap-2 rounded-xl bg-accent-tint px-4 py-3.5">
        <div className="flex flex-wrap items-center gap-2.5">
          <Spinner size={18} />
          <span className="text-[16px] font-bold tracking-tight text-accent-ink">
            {verifying ? t('tune.chopper.verifying') : t('tune.chopper.tuning')} · {progressLine(status, cur?.motor ?? status.motor)}
          </span>
          <span className="flex-1" />
          <button className="btn btn-sm btn-danger" disabled={stopping} onClick={stop}>
            {stopping ? <Spinner size={12} /> : <Square size={12} />} {stopping ? t('tune.phase.stopping') : t('common.stop')}
          </button>
        </div>
        <div className="h-1.5 overflow-hidden rounded-full bg-surface" role="progressbar" aria-valuemin={0} aria-valuemax={p?.total ?? 0} aria-valuenow={p?.done ?? 0}>
          <div className="h-full rounded-full bg-accent transition-[width] duration-500 motion-reduce:transition-none" style={{ width: `${frac * 100}%` }} />
        </div>
        <div className="flex flex-wrap gap-x-4 gap-y-1 text-[12.5px] text-ink-2">
          {p?.etaS != null && <span className="num">{etaText(p.etaS)}</span>}
          {cur && cur.speed != null && (
            <span className="num">
              {t('tune.chopper.current_run', { speed: fmtSpeed(cur.speed), dir: cur.dir === -1 ? '−' : '+' })}
              {cur.registers ? ` · ${registersText(cur.registers)}` : ''}
            </span>
          )}
          {status.message && <span>{status.message}</span>}
        </div>
      </div>
      {motors.map((m) => (
        <div key={m.name} className="grid gap-3.5 xl:grid-cols-2">
          {m.scan && (
            <Panel>
              <div className="mb-1 text-[12px] font-semibold text-ink-3">{m.name}</div>
              <ScanChart scan={m.scan} height={200} />
            </Panel>
          )}
          {m.candidates.length > 0 && (
            <Panel>
              <div className="mb-1 text-[12px] font-semibold text-ink-3">{m.name}</div>
              <CandidatesPanelBody candidates={m.candidates} best={winnerIndex(m.candidates)} />
            </Panel>
          )}
        </div>
      ))}
    </div>
  )
}

function ReportList({ entries, shown, onOpen }: { entries: ChopperReportEntry[]; shown: string | null; onOpen: (path: string) => void }) {
  return (
    <>
      <div className="section-label">{t('tune.phase.reports')}</div>
      {entries.length ? (
        <div className="grid gap-1">
          {entries.map((e) => (
            <ResultRow key={e.path} on={shown === e.path} time={e.time} note={kind(e)} label={t('tune.phase.open_named', { name: e.filename })} onClick={() => onOpen(e.path)} />
          ))}
        </div>
      ) : (
        <div className="text-[12.5px] text-ink-3">{t('tune.phase.no_reports')}</div>
      )}
    </>
  )
}

function ReportActions({ entry, onDeleted }: { entry: ChopperReportEntry; onDeleted: () => void }) {
  const remove = async () => {
    if (await confirmDelete(t('tune.phase.delete_title'), t('tune.chopper.delete_body', { name: entry.filename }))) {
      if (await attempt(async () => (await deleteReport(entry.path), true))) onDeleted()
    }
  }
  return (
    <span className="flex items-center gap-1">
      <a className="iconbtn" href={client.fileUrl(CHOPPER_ROOT, entry.path)} download={entry.filename} title={t('common.download')} aria-label={t('tune.phase.download_named', { name: entry.filename })}>
        <Download size={16} />
      </a>
      <button type="button" className="iconbtn" title={t('common.delete')} aria-label={t('common.delete_named', { name: entry.filename })} onClick={remove}>
        <Trash2 size={16} />
      </button>
    </span>
  )
}
