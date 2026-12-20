import { Tablet } from 'lucide-react'
import { useEffect } from 'react'
import { Card, Choices, confirm, Spinner, Notice } from '../ui'
import { Slider } from '../control/common'
import { toast } from '../toast'
import { errorText } from '../../lib/browser'
import { BRIGHTNESS_MIN, SCREENSAVERS, SLEEP_CHOICES, useVoScreenBrightness, useVoScreenCaselightSleep, useVoScreenRgbSleep, useVoScreenSaver, useVoScreenSleep, useVoScreenSleepDuringPrint } from '../../state/vo-screen-settings'
import { useBoxPresent } from '../../state/box'
import { usePrinter } from '../../state/printer'
import { useScreensaverImage } from '../../state/screensaver-image'
import { useScreensaverImagePicker } from './ScreensaverImage'
import { clearScreenError, retryScreen, screenRetryDisabled, screenRetrying, useValveOil, watchValveOil } from '../../state/valve-oil'
import { VO_SCREEN_RETRY_BLOCKERS, voSentence, type VoStatusBlocker } from '../../qidi/vo-status'
import { t, type MessageKey } from '../../i18n'
import { ProgramState, Row, ToggleRow, WaitingCard } from './common'

// The printer's touchscreen. The VO screen, Valve Oil's own app, is the only app on it while it's installed. When it
// keeps stopping, or can't draw on the panel, a fallback screen says so until the printer restarts, and Try again starts
// the VO screen again through the status service (POST api/screen), which runs the installer's screen mode as a job.
// QIDI's app shows only while the VO screen isn't installed, as partway through an install. Below that, the VO
// screen's brightness, sleep, and screensaver, which it reads from Moonraker's database and changes there too
// (state/vo-screen-settings.ts).

// A reason worded here, or else as the printer says it.
function blockedText(blockedBy: VoStatusBlocker[]) {
  if (blockedBy.length === 0) return t('settings.touchscreen.blocked.none')
  return blockedBy
    .map((b) =>
      VO_SCREEN_RETRY_BLOCKERS.includes(b.code)
        ? t(`settings.touchscreen.blocked.code.${b.code}` as MessageKey)
        : b.code === 'recovery_required'
          ? voSentence(b.message)
          : t('settings.touchscreen.blocked.other', { message: b.message }),
    )
    .join(' ')
}

async function tryAgain() {
  const ok = await confirm({
    title: t('settings.touchscreen.confirm.title'),
    body: t('settings.touchscreen.confirm.body'),
    confirm: t('common.try_again'),
  })
  if (ok) retryScreen()
}

/** Saves one of the VO screen's settings, and says so when the printer refuses it. */
async function saveDisplay<T>(save: (v: T) => Promise<void>, value: T) {
  try {
    await save(value)
  } catch (e) {
    toast(t('settings.touchscreen.display_failed', { error: errorText(e) }), 'error')
  }
}

function DisplaySettings() {
  const [level, setLevel, levelLoaded] = useVoScreenBrightness()
  const [sleep, setSleep, sleepLoaded] = useVoScreenSleep()
  const [sleepDuringPrint, setSleepDuringPrint, sleepDuringPrintLoaded] = useVoScreenSleepDuringPrint()
  const [saver, setSaver, saverLoaded] = useVoScreenSaver()
  const [caselightSleep, setCaselightSleep, caselightSleepLoaded] = useVoScreenCaselightSleep()
  const [rgbSleep, setRgbSleep, rgbSleepLoaded] = useVoScreenRgbSleep()
  const rgb = usePrinter((s) => s.objects.includes('neopixel RGB'))
  // Spools shows the Box's spools, so it's offered only with a Box, as the VO screen offers it.
  const boxes = useBoxPresent()
  // Custom image is offered here even before there's a picture, since this is where the picture is chosen. Choosing it
  // without one asks for one first, and saving the picture chooses it.
  const image = useScreensaverImage()
  const picker = useScreensaverImagePicker(() => {
    if (saver !== 'image') void saveDisplay(setSaver, 'image')
  })
  return (
    <div className="grid divide-y divide-line border-t border-line pt-3">
      <Row title={t('settings.touchscreen.brightness')} wide>
        <Slider
          value={level}
          min={BRIGHTNESS_MIN}
          max={100}
          step={5}
          disabled={!levelLoaded}
          label={t('settings.touchscreen.brightness')}
          format={(v) => `${v}%`}
          onCommit={(v) => void saveDisplay(setLevel, v)}
        />
      </Row>
      <Row title={t('settings.touchscreen.sleep')}>
        <Choices
          value={sleepLoaded ? sleep : null}
          disabled={!sleepLoaded}
          options={SLEEP_CHOICES.map((minutes) => ({
            value: minutes,
            label: minutes === 0 ? t('common.never') : t('settings.touchscreen.sleep_minutes', { minutes }),
          }))}
          onChange={(v) => void saveDisplay(setSleep, v)}
        />
      </Row>
      <ToggleRow
        title={t('settings.touchscreen.sleep_during_print')}
        checked={sleepDuringPrint}
        disabled={!sleepDuringPrintLoaded}
        onChange={(v) => void saveDisplay(setSleepDuringPrint, v)}
      />
      <Row title={t('settings.touchscreen.screensaver')} sub={t('settings.touchscreen.screensaver_sub')}>
        <Choices
          value={saverLoaded ? saver : null}
          disabled={!saverLoaded}
          options={SCREENSAVERS.filter((s) => s !== 'spools' || boxes || saver === 'spools').map((s) => ({
            value: s,
            label: t(`settings.touchscreen.screensaver_name.${s}` as MessageKey),
          }))}
          onChange={(v) => (v === 'image' && image === null ? picker.choose() : void saveDisplay(setSaver, v))}
        />
      </Row>
      {saverLoaded && saver === 'image' && (
        <Row title={t('settings.touchscreen.image')}>
          {image && <img src={image} alt="" className="h-12 w-20 rounded-md bg-black object-cover" />}
          <button className="btn btn-sm" disabled={image === undefined} onClick={picker.choose}>
            {image ? t('settings.touchscreen.image_replace') : t('settings.touchscreen.image_choose')}
          </button>
        </Row>
      )}
      {picker.element}
      <ToggleRow
        title={t('settings.touchscreen.caselight_sleep')}
        sub={t('settings.touchscreen.caselight_sleep_sub')}
        checked={caselightSleep}
        disabled={!caselightSleepLoaded}
        onChange={(v) => void saveDisplay(setCaselightSleep, v)}
      />
      {rgb && (
        <ToggleRow
          title={t('settings.touchscreen.rgb_sleep')}
          checked={rgbSleep}
          disabled={!rgbSleepLoaded}
          onChange={(v) => void saveDisplay(setRgbSleep, v)}
        />
      )}
    </div>
  )
}

export function TouchscreenSettings() {
  useEffect(() => watchValveOil('switches'), [])
  const s = useValveOil()
  const screen = s.status?.screen
  if (!screen)
    return (
      <WaitingCard title={t('settings.touchscreen.title')} icon={<Tablet size={14} />} waiting={!s.status && !s.unavailable}>
        {s.status ? t('settings.touchscreen.not_reported') : s.unavailable ? t('settings.touchscreen.unavailable') : t('settings.touchscreen.loading')}
      </WaitingCard>
    )

  const retrying = screenRetrying(s) || s.screenRequest
  const job = s.status?.job?.kind === 'screen' ? s.status.job : null
  const failed = job?.state === 'failed' ? job.message : ''
  const state = retrying ? 'retrying' : screen.running ?? 'none'

  return (
    <Card title={t('settings.touchscreen.title')} icon={<Tablet size={14} />}>
      <div className="grid gap-3">
        <ProgramState busy={retrying}>{t(`settings.touchscreen.state.${state}` as MessageKey)}</ProgramState>

        {screen.fallback && (
          <Notice tone="warn">
            <div>{t(`settings.touchscreen.fallback.${screen.fallback.reason}` as MessageKey)}</div>
            {screen.fallback.error && <div className="mt-1 font-mono text-[12px] break-words">{screen.fallback.error}</div>}
            <button className="btn btn-sm mt-2" disabled={screenRetryDisabled(s) || !screen.retry.allowed} onClick={tryAgain}>
              {s.screenRequest && <Spinner size={12} />}
              {t('common.try_again')}
            </button>
            {!screen.retry.allowed && !retrying && <div className="mt-1 text-[12.5px] text-ink-3">{blockedText(screen.retry.blocked_by)}</div>}
          </Notice>
        )}

        {failed && !retrying && <Notice tone="bad">{t('settings.touchscreen.retry_failed', { error: voSentence(failed) })}</Notice>}
        {s.screenError && (
          <Notice tone="bad" onClose={clearScreenError}>
            {s.screenBlockedBy.length ? blockedText(s.screenBlockedBy) : t('settings.touchscreen.retry_failed', { error: voSentence(s.screenError) })}
          </Notice>
        )}

        <DisplaySettings />
      </div>
    </Card>
  )
}
