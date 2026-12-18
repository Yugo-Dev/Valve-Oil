// The calibration centre and area from [vo_phase_correction], which phase correction's and chopper tuning's strokes
// both stay inside, in the words their confirmations use.
import { usePrinter } from '../../../state/printer'
import { t } from '../../../i18n'

export type CalibrationArea = { center: number[] | null; area: number[] | null }

export function useCalibrationArea(): CalibrationArea {
  const s = (usePrinter((st) => st.settings.vo_phase_correction) ?? {}) as Record<string, unknown>
  const nums = (v: unknown) => (Array.isArray(v) ? v.map(Number) : typeof v === 'string' ? v.split(/[\s,]+/).filter(Boolean).map(Number) : []).filter(Number.isFinite)
  const center = nums(s.calibration_center)
  const area = nums(s.calibration_area)
  return { center: center.length >= 2 ? center : null, area: area.length >= 4 ? area : null }
}

/** Where the toolhead goes and the box it stays in, for a confirmation. */
export function areaWords(a: CalibrationArea): { center: string; where: string } {
  return {
    where: a.area ? t('tune.phase.moves_area', { x0: a.area[0], y0: a.area[1], x1: a.area[2], y1: a.area[3] }) : t('tune.phase.moves_no_area'),
    center: a.center ? t('tune.phase.moves_center', { x: a.center[0], y: a.center[1] }) : t('tune.phase.moves_center_bed'),
  }
}
