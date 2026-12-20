// Phase correction as one of Tune → Motion's tools: each motor's state, the on/off switch, Calibrate, Verify, Stop and
// Restore, the live progress of a running measurement, the reports in config/vo_phase_correction/, and How it works.
import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, Download, Lightbulb, Play, RotateCcw, ScanLine, Square, Trash2, Waves } from 'lucide-react'
import { Loading, Spinner, Toggle, confirm, Notice, confirmDelete } from '../../ui'
import { attempt } from '../../toast'
import { client, useObject } from '../../../state/printer'
import { useHomedAxes } from '../../control/common'
import { useFolder } from '../tune-dirs'
import { PathCache } from './results'
import { send } from '../../control/common'
import { confirmedMove, usePrinterFlags } from '../common'
import { fmtDateTime } from '../bed-soak-format'
import { ResultRow } from './ResultScreen'
import { MovesBody } from './Inspector'
import { areaWords, useCalibrationArea } from './area'
import { PhaseReportView } from '../PhaseReport'
import { HowItWorks } from '../PhaseHowItWorks'
import { fmtPct, fmtSpeed, fmtUm, seqColor } from '../PhaseCharts'
import { useTheme } from '../../../lib/theme'
import { TuneCamera } from '../TuneCamera'
import {
  PHASE_COMMANDS,
  STOP_METHOD,
  PHASE_FOLDER,
  PHASE_ROOT,
  PROFILE_PATH,
  PROGRESS_PATH,
  calibrateCommand,
  gridKey,
  hasTables,
  parseProfile,
  parseProgress,
  parseReport,
  phaseStatus,
  progressGrids,
  reportEntries,
  type PhaseReport,
  type PhaseStatus,
  type Profile,
  type Progress,
  type ProgressGrid,
  type ReportEntry,
  verifyCommand,
  waitsForHome,
} from '../phase-correction'
import { t, type MessageKey } from '../../../i18n'

/** profile.json and progress.json change in place, so they're always read afresh. */
async function readJson(path: string, cache: RequestCache = 'no-store'): Promise<unknown> {
  const r = await fetch(client.fileUrl(PHASE_ROOT, path), { cache })
  if (!r.ok) throw new Error(t('tune.phase.read_failed', { status: r.status }))
  return r.json()
}

// A report is named by its session and never rewritten, so a read is kept by its path, and the browser may keep the
// file too.
const reports = new PathCache<unknown>((path) => readJson(path, 'default'), 4)

const deleteReport = (path: string) => {
  reports.delete(path)
  return client.call('server.files.delete_file', { path: `${PHASE_ROOT}/${path}` })
}

/** progress.json is rewritten at each step of a run; the status's progress says when to read it, not the listing. */
const notListed = (name: string) => name === 'progress.json'

const NO_HARMONICS: number[] = []

/** A motor's reason for not being corrected, in the operator's language when it's one the module names. */
function whyMotor(why: string | null) {
  if (!why) return t('tune.phase.motor_why.off')
  const key = why.replace(/ /g, '_')
  return ['not_calibrated', 'setup_changed', 'no_angle', 'steps_lost', 'off'].includes(key) ? t(`tune.phase.motor_why.${key}` as MessageKey) : why
}

type Loaded = { path: string; report: PhaseReport | null; error: string | null }

/** A report read from its path, or null until it's read. */
function useReport(path: string | null): Loaded | null {
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  useEffect(() => {
    if (!path) return
    let live = true
    reports.get(path).then(
      (raw) => {
        if (!live) return
        const report = parseReport(raw)
        setLoaded({ path, report, error: report ? null : t('tune.phase.not_a_report') })
      },
      (e: Error) => live && setLoaded({ path, report: null, error: e.message }),
    )
    return () => {
      live = false
    }
  }, [path])
  return path && loaded?.path === path ? loaded : null
}

/**
 * Phase correction as one of Motion's tools, both its parts in Motion's grid: the main area shows a running
 * measurement, the opened report or the newest, or How it works; the inspector each motor's state, the switch,
 * Calibrate, Verify, Restore and the reports.
 */
export default function PhaseTool() {
  const status = phaseStatus(useObject('vo_phase_correction'))
  const { busy } = usePrinterFlags()
  const [how, setHow] = useState(false)
  const [picked, setPicked] = useState<string | null>(null)
  const { files: listed } = useFolder(PHASE_ROOT, PHASE_FOLDER, notListed)
  const files = useMemo(() => listed ?? [], [listed])
  const entries = useMemo(() => reportEntries(files.map((f) => ({ filename: f.name, modified: f.modified }))), [files])
  useEffect(() => {
    if (listed) reports.keepOnly(PHASE_FOLDER, new Set(listed.map((f) => f.path)))
  }, [listed])
  const profileFile = files.find((f) => f.name === 'profile.json')
  const hasPrevious = files.some((f) => f.name === 'profile.prev.json')
  const profile = useProfile(profileFile?.modified ?? null)
  const progress = useProgress(status)

  const open = (path: string) => {
    setHow(false)
    setPicked(path)
  }

  // A measurement that ends with a new report shows it.
  const seen = useRef<string | null | undefined>(undefined)
  useEffect(() => {
    const last = status.lastReport
    if (seen.current === undefined) {
      seen.current = last
      return
    }
    if (last && last !== seen.current && !status.active) open(last)
    seen.current = last
  }, [status.lastReport, status.active])

  // The report picked from the list, or the newest.
  const shown = status.active || how ? null : (entries.find((e) => e.path === picked) ?? entries[0] ?? null)
  const loaded = useReport(shown?.path ?? null)

  return (
    <>
      <div className="motion-screen motion-result">
        <div className="motion-toolbar">
          <span className="motion-tag flex items-center gap-1.5">
            <Waves size={15} />
            {t('tune.phase.title')}
          </span>
          {status.present && status.available && <span className={`pill ${status.enabled ? 'tone-good' : 'tone-muted'}`}>{status.enabled ? t('tune.phase.on') : t('tune.phase.off')}</span>}
          {shown && <span className="motion-stat num">{`${fmtDateTime(shown.time / 1000)} · ${kind(shown)}`}</span>}
          {loaded?.report?.source === 'upstream' && <span className="pill tone-muted">{t('tune.phase.from_upstream')}</span>}
          <span className="flex-1" />
          {shown && <ReportActions entry={shown} onDeleted={() => setPicked(null)} />}
        </div>
        {!status.active && status.lastError && <Notice tone="warn" className="mt-3">{status.lastError}</Notice>}
        {status.active ? (
          <div className="pt-2">
            <Running status={status} progress={progress} harmonics={profile?.harmonics ?? NO_HARMONICS} />
          </div>
        ) : how && profile ? (
          <div className="grid gap-3 pt-2">
            <BackRow onBack={() => setHow(false)} title={t('tune.phase.how_title')} />
            <HowItWorks profile={profile} />
          </div>
        ) : !status.available ? (
          <Unavailable status={status} />
        ) : !shown ? (
          <div className="grid place-items-center px-4 py-16 text-center">
            <p className="m-0 max-w-[46ch] text-[14px] text-ink-2">{t('motion.empty.phase')}</p>
          </div>
        ) : !loaded ? (
          <Loading className="py-16" />
        ) : loaded.error || !loaded.report ? (
          <Notice tone="warn" className="mt-3">{loaded.error}</Notice>
        ) : (
          <div className="pt-2">
            <PhaseReportView report={loaded.report} profile={profile} />
          </div>
        )}
      </div>
      <div className="motion-insp">
        <TuneCamera />
        <h3 className="motion-head">{t('tune.phase.title')}</h3>
        <p className="m-0 text-[12.5px] text-ink-3">{t('tune.phase.about')}</p>
        {status.available && <Controls status={status} busy={busy || status.active} profile={profile} hasPrevious={hasPrevious} onHow={() => setHow(true)} />}
        <div className="sep" />
        <ReportList entries={entries} shown={shown?.path ?? null} onOpen={open} />
      </div>
    </>
  )
}

/** The profile, read again whenever its file changes. */
function useProfile(modified: number | null): Profile | null {
  const [profile, setProfile] = useState<Profile | null>(null)
  useEffect(() => {
    if (modified == null) return setProfile(null)
    let live = true
    readJson(PROFILE_PATH).then(
      (raw) => live && setProfile(parseProfile(raw)),
      () => live && setProfile(null),
    )
    return () => {
      live = false
    }
  }, [modified])
  return profile
}

/** progress.json, fetched again each time the status's progress.done changes while a measurement runs. */
function useProgress(status: PhaseStatus): Progress | null {
  const [progress, setProgress] = useState<Progress | null>(null)
  const done = status.progress?.done ?? null
  useEffect(() => {
    if (!status.active) return
    let live = true
    readJson(PROGRESS_PATH).then(
      (raw) => live && setProgress(parseProgress(raw)),
      () => undefined,
    )
    return () => {
      live = false
    }
  }, [status.active, done])
  if (!status.active && progress) setProgress(null)
  return progress
}

function Unavailable({ status }: { status: PhaseStatus }) {
  return (
    <Notice tone="tip" className="mt-3">
      {status.present ? (status.reason ?? t('tune.phase.unavailable')) : t('tune.phase.not_loaded')}
    </Notice>
  )
}

function Controls({ status, busy, profile, hasPrevious, onHow }: { status: PhaseStatus; busy: boolean; profile: Profile | null; hasPrevious: boolean; onHow: () => void }) {
  const { homed } = usePrinterFlags()
  const homedAxes = useHomedAxes()
  const { center, where } = areaWords(useCalibrationArea())
  const calibrated = status.motors.some((m) => m.why !== 'not calibrated') && !!profile?.motors.some((m) => hasTables(m.tables))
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
  const calibrate = () => run(t('tune.phase.calibrate_title'), t('tune.phase.calibrate_moves', { center, where }), t('tune.phase.calibrate_after'), t('tune.phase.calibrate'), calibrateCommand())
  const verify = () => run(t('tune.phase.verify_title'), t('tune.phase.verify_moves', { center, where }), t('tune.phase.verify_after'), t('tune.phase.verify'), verifyCommand())
  const restore = async () => {
    if (await confirm({ title: t('tune.phase.restore_title'), body: t('tune.phase.restore_body'), confirm: t('tune.phase.restore') })) send(PHASE_COMMANDS.restore)
  }
  return (
    <div className="grid gap-3">
      <div className="grid gap-2">
        {status.motors.map((m) =>
          waitsForHome(m, homedAxes) ? (
            <div key={m.name} className="tile flex! flex-row! items-center gap-3">
              <span className="min-w-0 flex-1 font-semibold">{m.name}</span>
              <span className="pill tone-muted">{t('tune.phase.on')}</span>
            </div>
          ) : (
            <div key={m.name} className="tile flex! flex-row! items-center gap-3">
              <span className="min-w-0 flex-1">
                <span className="block font-semibold">{m.name}</span>
                <span className="block text-[12px] text-ink-3">{m.corrected ? t('tune.phase.motor_corrected') : whyMotor(m.why)}</span>
              </span>
              <span className={`pill ${m.corrected ? 'tone-good' : m.why === 'setup changed' || m.why === 'steps lost' || m.why === 'no angle' ? 'tone-warn' : 'tone-muted'}`}>{m.corrected ? t('tune.phase.corrected') : t('tune.phase.not_corrected')}</span>
            </div>
          ),
        )}
      </div>
      {status.motors.some((m) => waitsForHome(m, homedAxes)) && <div className="text-[12.5px] text-ink-3">{t('tune.phase.homes_first_note')}</div>}
      {status.motors.some((m) => m.why === 'setup changed') && (
        <Notice tone="warn" className="text-[12.5px]">
          {t('tune.phase.setup_changed_hint')}
        </Notice>
      )}
      <label className="flex items-center gap-2.5 text-[13px] font-semibold">
        <Toggle checked={status.enabled} disabled={busy || !calibrated} label={t('tune.phase.switch')} onChange={(on) => send(on ? PHASE_COMMANDS.enable : PHASE_COMMANDS.disable)} />
        {t('tune.phase.switch')}
      </label>
      <button type="button" className="btn btn-primary btn-lg" disabled={busy} onClick={calibrate}>
        <Play size={16} /> {t('tune.phase.calibrate')}
      </button>
      <div className="text-[12.5px] text-ink-3">{t('tune.phase.empty_bed')}</div>
      <div className="motion-pair flex gap-2">
        <button type="button" className="btn" disabled={busy || !calibrated} onClick={verify} title={calibrated ? undefined : t('tune.phase.verify_needs')}>
          <ScanLine size={15} /> {t('tune.phase.verify')}
        </button>
        {hasPrevious && (
          <button type="button" className="btn" disabled={busy} onClick={restore}>
            <RotateCcw size={15} /> {t('tune.phase.restore')}
          </button>
        )}
      </div>
      {profile && profile.motors.some((m) => hasTables(m.tables)) && (
        <button type="button" className="btn btn-sm btn-ghost justify-self-start" onClick={onHow}>
          <Lightbulb size={14} /> {t('tune.phase.how_title')}
        </button>
      )}
    </div>
  )
}

function Running({ status, progress, harmonics }: { status: PhaseStatus; progress: Progress | null; harmonics: number[] }) {
  const p = status.progress
  const frac = p ? Math.min(1, p.done / p.total) : 0
  const grids = useMemo(() => (progress ? progressGrids(progress, harmonics) : []), [progress, harmonics])
  const cur = progress?.current
  const mode = progress?.mode
  const [stopping, setStopping] = useState(false)
  const stop = async () => {
    setStopping(true)
    if (!(await attempt(() => client.call(STOP_METHOD)))) setStopping(false)
  }
  return (
    <div className="grid gap-3">
      <div className="grid gap-2 rounded-xl bg-accent-tint px-4 py-3.5">
        <div className="flex flex-wrap items-center gap-2.5">
          <Spinner size={18} />
          <span className="text-[16px] font-bold tracking-tight text-accent-ink">
            {mode === 'verify' ? t('tune.phase.verifying') : t('tune.phase.calibrating')} · {status.phase === 'analyzing' ? t('tune.phase.phase_analyzing') : t('tune.phase.phase_moving')}
          </span>
          <span className="flex-1" />
          <button className="btn btn-sm btn-danger" disabled={stopping} onClick={stop}>
            {stopping ? <Spinner size={12} /> : <Square size={12} />} {stopping ? t('tune.phase.stopping') : t('common.stop')}
          </button>
        </div>
        <div className="h-1.5 overflow-hidden rounded-full bg-surface" role="progressbar" aria-valuemin={0} aria-valuemax={p?.total ?? 0} aria-valuenow={p?.done ?? 0}>
          <div className="h-full rounded-full bg-accent transition-[width] duration-500" style={{ width: `${frac * 100}%` }} />
        </div>
        <div className="flex flex-wrap gap-x-4 gap-y-1 text-[12.5px] text-ink-2">
          {p && <span className="num">{t(mode === 'verify' ? 'tune.phase.progress_runs' : 'tune.phase.progress_points', { done: p.done, total: p.total })}</span>}
          {cur && (
            <span className="num">
              {t('tune.phase.current_run', { motor: cur.motor, speed: fmtSpeed(cur.speed), dir: cur.dir > 0 ? '+' : '−' })}
              {cur.arm ? ` · ${cur.arm === 'on' ? t('tune.phase.on') : t('tune.phase.off')}` : ''}
            </span>
          )}
          {status.message && <span>{status.message}</span>}
        </div>
      </div>
      {grids.map((g) => (
        <LiveGrid key={g.motor} grid={g} mode={progress!.mode} />
      ))}
    </div>
  )
}

/** The live grid: a cell per speed and harmonic and direction, before over after, filling in as points finish. */
function LiveGrid({ grid, mode }: { grid: ProgressGrid; mode: 'calibrate' | 'verify' }) {
  const [theme] = useTheme()
  let max = 0
  for (const c of grid.cells.values()) max = Math.max(max, c.before ?? 0, c.after ?? 0)
  const lo = max / 300
  const f = (v: number | null) => (v != null && v > lo ? Math.log(v / lo) / Math.log(max / lo) : 0)
  const rowLabel = (r: string) => (mode === 'calibrate' ? `H${r.slice(0, -1)} ${r.endsWith('+') ? '+' : '−'}` : r === '+' ? '+' : '−')
  return (
    <div className="grid gap-1.5">
      <div className="flex flex-wrap items-baseline gap-x-3">
        <span className="text-[13px] font-semibold">{grid.motor}</span>
        <span className="text-[12px] text-ink-3">{mode === 'calibrate' ? t('tune.phase.grid_legend_cal') : t('tune.phase.grid_legend_verify')}</span>
      </div>
      <div className="-mx-1 overflow-x-auto px-1 pb-1">
        <div className="grid gap-[3px]" style={{ gridTemplateColumns: `44px repeat(${Math.max(1, grid.speeds.length)}, minmax(30px, 1fr))` }}>
          {grid.rows.map((r) => (
            <div key={r} className="contents">
              <span className="num self-center pr-1 text-right text-[11px] text-ink-3">{rowLabel(r)}</span>
              {grid.speeds.map((s) => {
                const c = grid.cells.get(gridKey(r, s))
                const current = grid.current && grid.current.speed === s && r.endsWith(grid.current.dir)
                const change = c && c.before && c.after != null ? c.after / c.before - 1 : null
                return (
                  <div
                    key={s}
                    className={`pc-cell relative grid h-9 overflow-hidden rounded-[5px] ${c ? 'pc-cell-in' : ''}`}
                    style={{ background: 'var(--inset)', boxShadow: current ? 'inset 0 0 0 2px var(--accent)' : undefined }}
                    // i18n-ignore: numbers and units
                    title={c ? `${rowLabel(r)} · ${fmtSpeed(s)} mm/s · ${fmtUm(c.before ?? NaN)} → ${fmtUm(c.after ?? NaN)} µm` : undefined}
                  >
                    {c && (
                      <>
                        <span style={{ background: seqColor(theme, f(c.before)) }} />
                        <span style={{ background: seqColor(theme, f(c.after)) }} />
                        {!c.ok ? (
                          <span className="absolute inset-0 grid place-items-center" title={t('tune.phase.grid_none')}>
                            <i className="h-1.5 w-1.5 rounded-full" style={{ background: f(c.before) > 0.55 ? '#fff' : 'var(--ink-2)' }} />
                          </span>
                        ) : change != null && (
                          <span className="num absolute inset-0 grid place-items-center text-[10px] font-bold whitespace-nowrap" style={{ color: f(c.before) > 0.55 ? '#fff' : 'var(--ink)', textShadow: f(c.before) > 0.55 ? '0 0 3px rgb(0 0 0 / 0.5)' : undefined }}>
                            {fmtPct(change).replace(' ', '')}
                          </span>
                        )}
                      </>
                    )}
                  </div>
                )
              })}
            </div>
          ))}
          <span />
          {grid.speeds.map((s) => (
            <span key={s} className="num text-center text-[10.5px] text-ink-3">
              {fmtSpeed(s)}
            </span>
          ))}
        </div>
      </div>
    </div>
  )
}

const kind = (e: ReportEntry) => (e.kind === 'calibration' ? t('tune.phase.kind_calibration') : t('tune.phase.kind_verify'))

function ReportList({ entries, shown, onOpen }: { entries: ReportEntry[]; shown: string | null; onOpen: (path: string) => void }) {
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

function ReportActions({ entry, onDeleted }: { entry: ReportEntry; onDeleted: () => void }) {
  const remove = async () => {
    if (await confirmDelete(t('tune.phase.delete_title'), t('tune.phase.delete_body', { name: entry.filename }))) {
      if (await attempt(async () => (await deleteReport(entry.path), true))) onDeleted()
    }
  }
  return (
    <span className="flex items-center gap-1">
      <a className="iconbtn" href={client.fileUrl(PHASE_ROOT, entry.path)} download={entry.filename} title={t('common.download')} aria-label={t('tune.phase.download_named', { name: entry.filename })}>
        <Download size={16} />
      </a>
      <button type="button" className="iconbtn" title={t('common.delete')} aria-label={t('common.delete_named', { name: entry.filename })} onClick={remove}>
        <Trash2 size={16} />
      </button>
    </span>
  )
}

function BackRow({ onBack, title }: { onBack: () => void; title: string }) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <button type="button" className="btn btn-sm btn-ghost" onClick={onBack}>
        <ArrowLeft size={14} /> {t('tune.phase.back')}
      </button>
      <span className="font-semibold">{title}</span>
    </div>
  )
}
