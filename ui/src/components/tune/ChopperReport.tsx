// One chopper tuning report drawn: per motor, its outcome and registers, the speed scan, the candidates' scores, the
// back-to-back final rounds, and verification; or a verification report's per-speed change.
import { useState } from 'react'
import { Notice, Segmented } from '../ui'
import { ConsoleSummary } from './ShakeTuneResults'
import { Panel, fmtSpeed } from './PhaseCharts'
import { CandidatesPanelBody, RoundsCharts, ScanChart, VerifyTable, fmtAccel } from './ChopperCharts'
import { registersText, winnerIndex, type ChopperReport, type TuneMotor, type TuneReport, type VerifyMotor } from './chopper-tuning'
import { t, type MessageKey } from '../../i18n'

export function ChopperReportView({ report }: { report: ChopperReport }) {
  const [motor, setMotor] = useState(report.motors[0]?.name ?? '')
  const m = report.motors.find((x) => x.name === motor) ?? report.motors[0]
  if (!m) return <p className="m-0 text-[12.5px] text-ink-3">{t('tune.phase.no_motors')}</p>
  return (
    <div className="grid gap-3.5">
      {report.motors.length > 1 && (
        <div className="-mx-1 overflow-x-auto px-1">
          <Segmented value={m.name} onChange={setMotor} label={t('tune.phase.motor')} options={report.motors.map((x) => ({ value: x.name, label: x.name }))} />
        </div>
      )}
      {report.kind === 'tune' ? <TuneView key={m.name} report={report} m={m as TuneMotor} /> : <VerifyView key={m.name} m={m as VerifyMotor} />}
      {report.warnings.length > 0 && (
        <Notice tone="warn" icon={false} className="text-[12.5px]">
          {report.warnings.map((w, i) => (
            <div key={i} className="mt-1 first:mt-0">
              {w}
            </div>
          ))}
        </Notice>
      )}
      {report.summary.length > 0 && <ConsoleSummary lines={report.summary} />}
    </div>
  )
}

const OUTCOME_TONE = { saved: 'tone-good', kept: 'tone-muted', no_peak: 'tone-warn' } as const

function TuneView({ report, m }: { report: TuneReport; m: TuneMotor }) {
  const best = winnerIndex(m.candidates)
  return (
    <>
      <div className="grid gap-2 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-center">
        {m.outcome && <span className={`pill justify-self-start ${OUTCOME_TONE[m.outcome]}`}>{t(`tune.chopper.outcome.${m.outcome}` as MessageKey)}</span>}
        <span className="num text-[13px]">
          {m.outcome === 'saved' ? t('tune.chopper.before_after', { before: registersText(m.before), after: registersText(m.after) }) : registersText(m.after ?? m.before)}
        </span>
      </div>
      {m.why && <Notice tone={m.outcome === 'no_peak' ? 'warn' : 'tip'} icon={false} className="text-[12.5px]">{m.why}</Notice>}
      {m.outcome === 'saved' && <Notice tone="tip" className="text-[12.5px]">{t('tune.chopper.phase_after')}</Notice>}
      <div className="grid gap-3.5 xl:grid-cols-2">
        {m.scan && (
          <Panel>
            <ScanChart scan={m.scan} />
            {m.scan.skipped.length > 0 && <p className="m-0 mt-1 text-[12px] text-ink-3">{t('tune.phase.skipped', { speeds: m.scan.skipped.map((s) => fmtSpeed(s.speed)).join(', ') })}</p>}
          </Panel>
        )}
        {m.outcome !== 'no_peak' && (
          <Panel>
            <CandidatesPanelBody candidates={m.candidates} best={best} />
          </Panel>
        )}
        {m.final && m.final.rounds.length > 0 && (
          <Panel className="xl:col-span-2">
            <RoundsCharts final={m.final} />
          </Panel>
        )}
        {m.verify && m.verify.points.length > 0 && (
          <Panel className="xl:col-span-2">
            <VerifyTable points={m.verify.points} />
          </Panel>
        )}
      </div>
      {report.rest && <p className="m-0 text-[12px] text-ink-3">{t('tune.chopper.rest', { median: fmtAccel(report.rest.median), p95: fmtAccel(report.rest.p95) })}</p>}
    </>
  )
}

function VerifyView({ m }: { m: VerifyMotor }) {
  return (
    <>
      <div className="grid gap-2 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-center">
        {m.verdict && <span className={`pill justify-self-start ${m.verdict === 'lower' ? 'tone-good' : m.verdict === 'higher' ? 'tone-warn' : 'tone-muted'}`}>{t(`tune.chopper.verdict.${m.verdict}` as MessageKey)}</span>}
        <span className="num text-[13px]">{t('tune.chopper.saved_previous', { saved: registersText(m.registers), previous: registersText(m.previous) })}</span>
      </div>
      <Panel>
        {m.points.length ? <VerifyTable points={m.points} /> : <p className="m-0 py-6 text-center text-[12.5px] text-ink-3">{t('tune.chopper.no_points')}</p>}
      </Panel>
    </>
  )
}
