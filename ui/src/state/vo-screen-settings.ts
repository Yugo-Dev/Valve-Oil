import { useCheckedItem } from './database'

// The VO screen's own settings, kept in Moonraker's database in Valve Oil UI's namespace so the VO screen and VO UI
// read and write the same values: `vo_screen.brightness`, the backlight in percent, `vo_screen.sleep_minutes`, how
// long without a touch before the VO screen shows its screensaver, 0 for never, `vo_screen.sleep_during_print`, whether
// it may sleep while a print is active, `vo_screen.screensaver`, which one, `vo_screen.caselight_sleep`, whether
// sleeping turns `output_pin caselight` off, and `vo_screen.rgb_sleep`, whether it turns the RGB light off. A value
// missing or out of range reads as its default.

export const BRIGHTNESS_KEY = 'vo_screen.brightness'
export const SLEEP_KEY = 'vo_screen.sleep_minutes'
export const SLEEP_DURING_PRINT_KEY = 'vo_screen.sleep_during_print'
export const SCREENSAVER_KEY = 'vo_screen.screensaver'
export const CASELIGHT_SLEEP_KEY = 'vo_screen.caselight_sleep'
export const RGB_SLEEP_KEY = 'vo_screen.rgb_sleep'
/** The lowest brightness offered, so a setting never leaves the touchscreen too dark to read. */
export const BRIGHTNESS_MIN = 50
export const BRIGHTNESS_DEFAULT = 100
/** Never, then the minutes offered. */
export const SLEEP_CHOICES = [0, 5, 10, 30] as const
export type SleepMinutes = (typeof SLEEP_CHOICES)[number]
export const SLEEP_DEFAULT: SleepMinutes = 10
export const SLEEP_DURING_PRINT_DEFAULT = false
export const CASELIGHT_SLEEP_DEFAULT = true
export const RGB_SLEEP_DEFAULT = false

/** What the VO screen shows once it sleeps: the backlight off, the clock, one of the moving ones, or the operator's picture. */
export const SCREENSAVERS = ['off', 'clock', 'logo', 'gallery', 'spools', 'stats', 'rain', 'image'] as const
export type Screensaver = (typeof SCREENSAVERS)[number]
export const SCREENSAVER_DEFAULT: Screensaver = 'clock'

/** A stored brightness as the VO screen uses it: a whole percent from BRIGHTNESS_MIN to 100. */
export function brightness(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return BRIGHTNESS_DEFAULT
  return Math.min(100, Math.max(BRIGHTNESS_MIN, Math.round(value)))
}

/** A stored sleep time as the VO screen uses it: one of SLEEP_CHOICES. */
export function sleepMinutes(value: unknown): SleepMinutes {
  return SLEEP_CHOICES.includes(value as SleepMinutes) ? (value as SleepMinutes) : SLEEP_DEFAULT
}

/** Whether the VO screen may sleep while a print is active. */
export function sleepDuringPrint(value: unknown): boolean {
  return typeof value === 'boolean' ? value : SLEEP_DURING_PRINT_DEFAULT
}

/** A stored screensaver as the VO screen uses it: one of SCREENSAVERS. */
export function screensaver(value: unknown): Screensaver {
  return SCREENSAVERS.includes(value as Screensaver) ? (value as Screensaver) : SCREENSAVER_DEFAULT
}

/** Whether sleeping turns `output_pin caselight` off (and restores it on wake). */
export function caselightSleep(value: unknown): boolean {
  return typeof value === 'boolean' ? value : CASELIGHT_SLEEP_DEFAULT
}

/** Whether sleeping turns the RGB light off (and back on in its last effect on wake). */
export function rgbSleep(value: unknown): boolean {
  return typeof value === 'boolean' ? value : RGB_SLEEP_DEFAULT
}

/** The VO screen's brightness and its setter. */
export const useVoScreenBrightness = () => useCheckedItem(BRIGHTNESS_KEY, brightness)

/** The VO screen's sleep time and its setter. */
export const useVoScreenSleep = () => useCheckedItem(SLEEP_KEY, sleepMinutes)

/** Whether the VO screen may sleep during prints and its setter. */
export const useVoScreenSleepDuringPrint = () => useCheckedItem(SLEEP_DURING_PRINT_KEY, sleepDuringPrint)

/** The VO screen's screensaver and its setter. */
export const useVoScreenSaver = () => useCheckedItem(SCREENSAVER_KEY, screensaver)

/** Whether sleeping turns `output_pin caselight` off and its setter. */
export const useVoScreenCaselightSleep = () => useCheckedItem(CASELIGHT_SLEEP_KEY, caselightSleep)

/** Whether sleeping turns the RGB light off and its setter. */
export const useVoScreenRgbSleep = () => useCheckedItem(RGB_SLEEP_KEY, rgbSleep)
