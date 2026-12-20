// @vitest-environment happy-dom
import { createElement } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { render } from '../../test/dom'

const data = vi.hoisted(() => ({ objects: [] as string[] }))
vi.mock('../../state/printer', () => ({ usePrinter: <T,>(select: (s: { objects: string[] }) => T) => select({ objects: data.objects }) }))
vi.mock('../../state/box', () => ({ useBoxPresent: () => false }))
vi.mock('../../state/database', () => ({
  VALVE_OIL_UI: 'valve_oil_ui',
  useCheckedItem: <T,>(_key: string, read: (v: unknown) => T) => [read(undefined), async () => {}, true],
}))
vi.mock('../../state/screensaver-image', () => ({ useScreensaverImage: () => null }))
vi.mock('./ScreensaverImage', () => ({ useScreensaverImagePicker: () => ({ choose: () => {}, element: null }) }))
vi.mock('../../state/valve-oil', () => ({
  useValveOil: () => ({ status: { screen: { running: 'vo', retry: { allowed: true, blocked_by: [] } } } }),
  watchValveOil: () => () => {},
  screenRetrying: () => false,
  screenRetryDisabled: () => false,
  clearScreenError: () => {},
  retryScreen: () => {},
}))

import { TouchscreenSettings } from './Touchscreen'

function page(objects: string[]) {
  data.objects = objects
  return render(createElement(TouchscreenSettings)).container
}

describe('Settings → Touchscreen', () => {
  it('offers turning the RGB light off on sleep only on a printer with the RGB light', () => {
    expect(page(['output_pin caselight', 'neopixel RGB']).textContent).toContain('Turn off RGB light on sleep')
    const q2 = page(['output_pin caselight']).textContent
    expect(q2).toContain('Turn off case light on sleep')
    expect(q2).not.toContain('Turn off RGB light on sleep')
  })
})
