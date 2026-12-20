// Chopper tuning's charts, drawn from its report and progress JSON in the phase correction charts' style: the speed
// scan with its peak and checkpoints, the candidates' scores in measurement order, the back-to-back final rounds per
// direction, and verification's change per speed. Current registers are dashed with hollow markers and tuned ones solid
// and filled, so they differ without colour. Animations run once and are skipped under reduced motion.
import { useMemo, useState } from 'react'
import { useTheme } from '../../lib/theme'
import { AxisText, beside, pointerX } from '../chart'
import { ChartTip } from '../ui'
import { useWidth } from './common'
import { niceStep } from './chart'
import { AFTER, BEFORE, Caption, ChartHead, DASH, DOT, XYChart, divColor, fmtPct, fmtSpeed, type XYSeries } from './PhaseCharts'
import { useTween } from './phase-anim'
import { registersText, type Candidate, type Final, type ScanCurve, type VerifyPoint } from './chopper-tuning'
import { t, type MessageKey } from '../../i18n'

/** A vibration in mm/s², whole above 100. */
export const fmtAccel = (v: number) => (!Number.isFinite(v) ? '—' : Math.abs(v) >= 100 ? String(Math.round(v)) : String(Number(v.toFixed(1))))
const QUIET = 'var(--series-1)'
const AUDIBLE = 'var(--series-4)'
const accelUnit = 'mm/s²' // i18n-ignore: a unit

// ---------------------------------------------------------------- speed scan

/** Vibration against motor speed on the stock registers, the chosen peak and the checkpoints marked. */
export function ScanChart({ scan, height = 220 }: { scan: ScanCurve; height?: number }) {
  const [draw] = useTween(900)
  const series = useMemo<XYSeries[]>(() => {
    const out: XYSeries[] = [{ name: t('tune.chopper.scan_measured'), color: BEFORE, y: scan.magnitude, dash: DOT, width: 1.6, markers: scan.speeds.length <= 40 }]
    if (scan.smoothed.some(Number.isFinite)) out.push({ name: t('tune.chopper.scan_smoothed'), color: AFTER, y: scan.smoothed })
    return out
  }, [scan])
  const vlines = useMemo(
    () => [
      ...(scan.peak != null ? [{ x: scan.peak, label: t('tune.chopper.scan_peak', { speed: fmtSpeed(scan.peak) }), color: 'var(--ink-2)' }] : []),
      ...scan.checkpoints.map((x) => ({ x, label: t('tune.chopper.scan_check', { speed: fmtSpeed(x) }) })),
    ],
    [scan],
  )
  return (
    <>
      <ChartHead
        title={t('tune.chopper.scan_title')}
        legend={series.map((s) => ({ name: s.name, color: s.color, dash: s.dash }))}
      />
      <XYChart x={scan.speeds} series={series} vlines={vlines} xFmt={fmtSpeed} vFmt={fmtAccel} xTitle={t('tune.phase.axis_motor_speed')} yTitle={accelUnit} draw={draw} height={height} label={t('tune.chopper.scan_title')} />
      <Caption>{t('tune.chopper.scan_caption')}</Caption>
    </>
  )
}

// ---------------------------------------------------------------- candidates

const L = 46
const R = 12
const T = 18
const B = 30

/**
 * Each candidate's score in the order it was measured, joined within its descent start. Audible ones (an estimated
 * chopper frequency below 30 kHz) are hollow, and the lowest score is ringed and named.
 */
export function CandidateChart({ candidates, best, height = 220 }: { candidates: Candidate[]; best: number; height?: number }) {
  const [wrap, width] = useWidth<HTMLDivElement>()
  const [hover, setHover] = useState<number | null>(null)
  const [shown] = useTween(900)
  const plotW = Math.max(80, width - L - R)
  const plotH = height - T - B
  const n = candidates.length
  let lo = Infinity
  let hi = -Infinity
  for (const c of candidates) (lo = Math.min(lo, c.score)), (hi = Math.max(hi, c.score))
  if (!(hi > lo)) (lo = (lo || 1) * 0.9), (hi = (hi || 1) * 1.1)
  const step = niceStep((hi - lo) / 4)
  lo = Math.floor(lo / step) * step
  hi = Math.ceil(hi / step) * step
  const sx = (i: number) => L + (n > 1 ? (i / (n - 1)) * plotW : plotW / 2)
  const sy = (v: number) => T + ((hi - v) / (hi - lo || 1)) * plotH
  const ticks: number[] = []
  for (let v = lo; v <= hi + step * 1e-6; v += step) ticks.push(Number(v.toPrecision(6)))
  const xStep = Math.max(1, Math.ceil(n / Math.max(2, Math.floor(plotW / 44))))
  const visible = Math.max(1, Math.round(n * shown))
  // Each descent start's candidates joined in order, so the search's path reads left to right.
  const byStart = new Map<number, string>()
  candidates.forEach((c, i) => {
    if (i >= visible) return
    const k = c.start ?? -1
    byStart.set(k, `${byStart.get(k) ?? ''}${byStart.has(k) ? 'L' : 'M'}${sx(i).toFixed(1)},${sy(c.score).toFixed(1)}`)
  })
  const paths = [...byStart.values()]
  const h = hover != null ? candidates[hover] : null
  return (
    <div ref={wrap} className="relative" style={{ height }}>
      <svg
        width={width}
        height={height}
        className="block touch-pan-y"
        role="img"
        aria-label={t('tune.chopper.candidates_title')}
        onPointerMove={(e) => {
          const px = pointerX(e)
          const i = n > 1 ? Math.round(((px - L) / plotW) * (n - 1)) : 0
          setHover(px >= L - 6 && px <= L + plotW + 6 && i >= 0 && i < n ? i : null)
        }}
        onPointerLeave={() => setHover(null)}
      >
        {ticks.map((v) => (
          <g key={v}>
            <line x1={L} x2={L + plotW} y1={sy(v)} y2={sy(v)} stroke="var(--line)" />
            <AxisText x={L - 6} y={sy(v) + 4} textAnchor="end">
              {fmtAccel(v)}
            </AxisText>
          </g>
        ))}
        <line x1={L} x2={L + plotW} y1={T + plotH} y2={T + plotH} stroke="var(--line-strong)" />
        {candidates.map((_, i) =>
          i % xStep === 0 ? (
            <AxisText key={i} x={sx(i)} y={T + plotH + 15} textAnchor="middle">
              {i + 1}
            </AxisText>
          ) : null,
        )}
        <AxisText x={L + plotW} y={height - 2} textAnchor="end">
          {t('tune.chopper.axis_order')}
        </AxisText>
        <AxisText x={4} y={11}>
          {t('tune.chopper.axis_score')}
        </AxisText>
        {paths.map((d, i) => (
          <path key={i} d={d} fill="none" stroke="var(--line-strong)" strokeWidth={1} />
        ))}
        {hover != null && <line x1={sx(hover)} x2={sx(hover)} y1={T} y2={T + plotH} stroke="var(--ink-2)" strokeOpacity={0.5} />}
        {candidates.map((c, i) =>
          i < visible ? (
            <circle
              key={i}
              cx={sx(i)}
              cy={sy(c.score)}
              r={i === best ? 6 : 4}
              fill={c.audible ? 'var(--surface)' : QUIET}
              stroke={c.audible ? AUDIBLE : 'var(--surface)'}
              strokeWidth={2}
            />
          ) : null,
        )}
        {best >= 0 && best < visible && (
          <g>
            <circle cx={sx(best)} cy={sy(candidates[best].score)} r={10} fill="none" stroke="var(--ink)" strokeWidth={1.5} />
            <text x={sx(best)} y={sy(candidates[best].score) + 24} textAnchor="middle" fontSize={10.5} fontWeight={600} fill="var(--ink-2)">
              {t('tune.chopper.lowest')}
            </text>
          </g>
        )}
      </svg>
      {h && hover != null && (
        <ChartTip className="whitespace-nowrap" style={{ ...beside(sx(hover), width), top: T }}>
          <div className="mb-0.5 text-ink-3">{t('tune.chopper.candidate_n', { n: hover + 1 })}</div>
          <div className="num">{registersText(h.registers)}</div>
          <div>
            <b className="num">{fmtAccel(h.score)}</b> <span className="text-ink-3">{t('tune.chopper.score')}</span> · <b className="num">{fmtAccel(h.mean)}</b> <span className="text-ink-3">{accelUnit}</span>
          </div>
          {h.chopKhz != null && <div className="text-ink-3">{t('tune.chopper.chop_khz', { khz: h.chopKhz.toFixed(1) })}</div>}
          {h.audible && <div className="text-ink-3">{t('tune.chopper.audible_note')}</div>}
          {h.clicks > 0 && <div className="text-ink-3">{t('tune.chopper.clicks', { count: h.clicks })}</div>}
        </ChartTip>
      )}
    </div>
  )
}

/** The candidates' chart with its head and caption. */
export function CandidatesPanelBody({ candidates, best }: { candidates: Candidate[]; best: number }) {
  return (
    <>
      <ChartHead
        title={t('tune.chopper.candidates_title')}
        legend={[
          { name: t('tune.chopper.quiet'), color: QUIET, swatch: 'box' },
          { name: t('tune.chopper.audible'), color: AUDIBLE, dash: '2 2' },
        ]}
      />
      {candidates.length ? <CandidateChart candidates={candidates} best={best} /> : <p className="m-0 py-10 text-center text-[12.5px] text-ink-3">{t('tune.chopper.no_candidates')}</p>}
      <Caption>{t('tune.chopper.candidates_caption')}</Caption>
    </>
  )
}

// ---------------------------------------------------------------- final rounds

const roundFmt = (v: number) => (Number.isInteger(v) ? String(v) : '')

/** Each back-to-back round's vibration with the current and the tuned registers, one chart per direction. */
export function RoundsCharts({ final }: { final: Final }) {
  const [draw] = useTween(700)
  const x = final.rounds.map((r) => r.round)
  const dirs = [
    { key: 'fwd' as const, title: t('tune.chopper.dir_fwd') },
    { key: 'rev' as const, title: t('tune.chopper.dir_rev') },
  ]
  return (
    <>
      <ChartHead
        title={t('tune.chopper.rounds_title')}
        legend={[
          { name: t('tune.chopper.current'), color: BEFORE, dash: DASH },
          { name: t('tune.chopper.tuned'), color: AFTER },
        ]}
        aside={final.ratio != null ? <span className="pill tone-muted num">{t('tune.chopper.ratio', { ratio: final.ratio.toFixed(2) })}</span> : undefined}
      />
      <div className="grid gap-3 sm:grid-cols-2">
        {dirs.map((d) => (
          <div key={d.key} className="min-w-0">
            <div className="flex items-baseline gap-2 text-[12.5px]">
              <span className="font-semibold">{d.title}</span>
              <span className="text-ink-3">{t('tune.chopper.lower_rounds', { lower: final.lower[d.key], total: final.rounds.length })}</span>
            </div>
            <XYChart
              x={x}
              series={[
                { name: t('tune.chopper.current'), color: BEFORE, y: final.rounds.map((r) => r.current[d.key]), dash: DASH, markers: true },
                { name: t('tune.chopper.tuned'), color: AFTER, y: final.rounds.map((r) => r.tuned[d.key]), markers: true },
              ]}
              gap={{ upper: 0, lower: 1, color: AFTER }}
              xFmt={roundFmt}
              vFmt={fmtAccel}
              xTitle={t('tune.chopper.axis_round')}
              yTitle={accelUnit}
              draw={draw}
              height={190}
              label={t('tune.chopper.rounds_dir_label', { dir: d.title })}
            />
          </div>
        ))}
      </div>
      <Caption>{t('tune.chopper.rounds_caption')}</Caption>
    </>
  )
}

// ---------------------------------------------------------------- verification

/** The bar's half-width in percent: the largest change or round, at least 20 %. */
const span = (points: VerifyPoint[]) => Math.max(20, ...points.flatMap((p) => [Math.abs(p.changePct), ...p.rounds.map(Math.abs)]))

/**
 * Verification per speed and direction: the previous and saved registers' vibration, the change as a bar from zero
 * (quieter to the left, blue) with a tick for each round, and the trend in words. It doubles as the table view.
 */
export function VerifyTable({ points }: { points: VerifyPoint[] }) {
  const [theme] = useTheme()
  const [grow] = useTween(700)
  const max = span(points)
  const pos = (v: number) => 50 + (Math.max(-max, Math.min(max, v)) / max) * 50
  return (
    <>
      <ChartHead
        title={t('tune.chopper.verify_chart_title')}
        legend={[
          { name: t('tune.chopper.quieter'), color: divColor(theme, -max, max), swatch: 'box' },
          { name: t('tune.chopper.louder'), color: divColor(theme, max, max), swatch: 'box' },
          { name: t('tune.chopper.round_tick'), color: 'var(--ink-2)' },
        ]}
      />
      <div className="-mx-1 overflow-x-auto px-1">
        <table className="table w-full text-[12.5px]">
          <thead>
            <tr>
              <th>{t('tune.chopper.col_speed')}</th>
              <th>{t('tune.chopper.col_dir')}</th>
              <th className="text-right">{t('tune.chopper.col_previous')}</th>
              <th className="text-right">{t('tune.chopper.col_saved')}</th>
              <th className="w-[38%] min-w-[140px]">{t('tune.chopper.col_change')}</th>
              <th>{t('tune.chopper.col_trend')}</th>
            </tr>
          </thead>
          <tbody>
            {points.map((p, i) => (
              <tr key={i}>
                <td className="num">
                  {fmtSpeed(p.speed)} {t('tune.phase.unit_mms')}
                </td>
                <td>{p.dir > 0 ? t('tune.chopper.dir_fwd') : t('tune.chopper.dir_rev')}</td>
                <td className="num text-right">{fmtAccel(p.previous)}</td>
                <td className="num text-right">{fmtAccel(p.registers)}</td>
                <td>
                  <div className="flex items-center gap-2">
                    <svg className="min-w-0 flex-1" height={16} viewBox="0 0 100 16" preserveAspectRatio="none" role="img" aria-label={fmtPct(p.changePct / 100, 1)}>
                      <line x1={50} x2={50} y1={0} y2={16} stroke="var(--line-strong)" vectorEffect="non-scaling-stroke" />
                      <rect
                        x={Math.min(50, 50 + (pos(p.changePct) - 50) * grow)}
                        width={Math.abs(pos(p.changePct) - 50) * grow}
                        y={4}
                        height={8}
                        rx={1.5}
                        fill={divColor(theme, p.changePct, max)}
                        opacity={p.trend === 'lower' || p.trend === 'higher' ? 1 : 0.4}
                      />
                      {p.rounds.map((r, j) => (
                        <line key={j} x1={pos(r)} x2={pos(r)} y1={1} y2={15} stroke="var(--ink-2)" strokeWidth={1.2} vectorEffect="non-scaling-stroke" />
                      ))}
                    </svg>
                    <span className="num w-14 text-right">{fmtPct(p.changePct / 100, 1)}</span>
                  </div>
                </td>
                <td>{t(`tune.chopper.trend.${p.trend}` as MessageKey)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <Caption>{t('tune.chopper.verify_caption')}</Caption>
    </>
  )
}
