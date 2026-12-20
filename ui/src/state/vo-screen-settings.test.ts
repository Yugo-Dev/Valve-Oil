import { describe, expect, it, vi } from 'vitest'

vi.mock('./database', () => ({ VALVE_OIL_UI: 'valve_oil_ui' }))
import {
  BRIGHTNESS_DEFAULT,
  BRIGHTNESS_MIN,
  CASELIGHT_SLEEP_DEFAULT,
  RGB_SLEEP_DEFAULT,
  SCREENSAVER_DEFAULT,
  SLEEP_DEFAULT,
  SLEEP_DURING_PRINT_DEFAULT,
  brightness,
  caselightSleep,
  rgbSleep,
  screensaver,
  sleepDuringPrint,
  sleepMinutes,
} from './vo-screen-settings'

// The VO screen reads the same keys; a value it wrote, or one left by hand, never leaves the touchscreen dark or
// sleeping on a time VO UI can't show.
describe('the VO screen settings read from the database', () => {
  it('never reads a brightness below 50%', () => {
    expect(brightness(30)).toBe(50)
    expect(brightness(0)).toBe(BRIGHTNESS_MIN)
    expect(brightness(-20)).toBe(BRIGHTNESS_MIN)
    expect(brightness(140)).toBe(100)
    expect(brightness(62.4)).toBe(62)
    expect(brightness('50')).toBe(BRIGHTNESS_DEFAULT)
    expect(brightness(undefined)).toBe(BRIGHTNESS_DEFAULT)
  })

  it('reads only the sleep times both offer', () => {
    for (const minutes of [0, 5, 10, 30]) expect(sleepMinutes(minutes)).toBe(minutes)
    expect(sleepMinutes(15)).toBe(SLEEP_DEFAULT)
    expect(sleepMinutes(null)).toBe(SLEEP_DEFAULT)
  })

  it('reads sleep_during_print as boolean with default false', () => {
    expect(sleepDuringPrint(true)).toBe(true)
    expect(sleepDuringPrint(false)).toBe(false)
    expect(sleepDuringPrint(1)).toBe(SLEEP_DURING_PRINT_DEFAULT)
    expect(sleepDuringPrint(undefined)).toBe(SLEEP_DURING_PRINT_DEFAULT)
  })

  it('reads only the screensavers the VO screen has, else the clock', () => {
    for (const s of ['off', 'clock', 'logo', 'gallery', 'spools', 'stats', 'rain', 'image']) expect(screensaver(s)).toBe(s)
    expect(screensaver('lava')).toBe(SCREENSAVER_DEFAULT)
    expect(screensaver(undefined)).toBe('clock')
  })

  it('reads caselight_sleep as boolean with default true', () => {
    expect(caselightSleep(false)).toBe(false)
    expect(caselightSleep(true)).toBe(true)
    expect(caselightSleep('true')).toBe(CASELIGHT_SLEEP_DEFAULT)
    expect(caselightSleep(undefined)).toBe(CASELIGHT_SLEEP_DEFAULT)
  })

  it('reads rgb_sleep as boolean with default false', () => {
    expect(rgbSleep(true)).toBe(true)
    expect(rgbSleep(false)).toBe(false)
    expect(rgbSleep('true')).toBe(RGB_SLEEP_DEFAULT)
    expect(rgbSleep(undefined)).toBe(false)
  })
})
