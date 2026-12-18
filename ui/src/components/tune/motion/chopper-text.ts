// Chopper tuning's words, shared by Motion's tool and rail and Full calibration, as the VO screen writes them.
import type { ChopperStage, ChopperStatus, MotorState } from '../chopper-tuning'
import { t, type MessageKey } from '../../../i18n'

export const stageText = (stage: ChopperStage | null) => (stage ? t(`tune.chopper.stage.${stage}` as MessageKey) : t('tune.chopper.measuring'))
export const stateText = (state: MotorState | null) => (state ? t(`tune.chopper.state.${state}` as MessageKey) : '—')

/** stepper_x as the rail's X. */
export const motorShort = (name: string) => name.replace(/^stepper_/, '').toUpperCase()

/** A running session's motor, stage and progress: "stepper_x · Searching · 48 / 260", the VO screen's words. */
export function progressLine(s: ChopperStatus, motor: string | null = s.motor): string {
  const stage = s.phase === 'analyzing' ? t('tune.chopper.analyzing') : stageText(s.stage)
  const parts = [motor, stage, s.progress ? t('tune.chopper.progress_count', { done: s.progress.done, total: s.progress.total }) : null]
  return parts.filter(Boolean).join(' · ')
}

/** The rail's value: the session's stage and runs while one runs, else each motor's state. */
export function chopperRailText(s: ChopperStatus): { text: string; running: boolean } {
  if (s.active) return { text: progressLine(s, s.motor ? motorShort(s.motor) : null), running: true }
  if (!s.available || !s.motors.length) return { text: '—', running: false }
  return { text: s.motors.map((m) => `${motorShort(m.name)} ${stateText(m.state)}`).join(' · '), running: false }
}

/** Minutes and seconds left, rounded up to a minute: "about 21 min left". */
export const etaText = (seconds: number | null) => (seconds != null && seconds > 0 ? t('tune.chopper.eta', { minutes: Math.max(1, Math.ceil(seconds / 60)) }) : '')
