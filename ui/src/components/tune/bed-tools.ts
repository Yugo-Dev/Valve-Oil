// What the printer has for the Bed tab, apart from the tab's cards so Tune can choose its tabs before loading them.
import { useHasCommand, usePrinter } from '../../state/printer'

/** The leveling tools the printer has: Z tilt and SCREWS_TILT_CALCULATE. */
export function useLeveling() {
  const settings = usePrinter((s) => s.settings)
  const zTilt = useHasCommand('Z_TILT_ADJUST') && !!settings.z_tilt
  const screws = useHasCommand('SCREWS_TILT_CALCULATE') && !!settings.screws_tilt_adjust
  return { zTilt, screws, any: zTilt || screws }
}

/** Whether the printer has anything for the Bed tab: a bed mesh, the bed soak test, or leveling. */
export function useHasBed() {
  const mesh = usePrinter((s) => 'bed_mesh' in s.status)
  const soak = usePrinter((s) => 'vo_bed_soak' in s.status)
  const leveling = useLeveling().any
  return mesh || soak || leveling
}
