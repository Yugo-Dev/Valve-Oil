import { SettingsFrame } from './system'

// A Plus 5, which has chopper tuning and phase correction. A printer without them (Max 4, Smart 5) leaves their rows
// out and keeps 50 px rows. Chopper tuning is optional: it is never the step the page offers next, so its row keeps
// its own button, and a save it makes asks for phase correction again.
const steps = ['Input shaper', 'Chopper tuning · Optional', 'Phase correction', 'Full bed mesh', 'Print Z offset']
type Example = readonly [number, readonly string[], string, string | null, Readonly<Record<number, string>>]
const examples = {
  shaper: [0, ['Not calibrated', 'Not tuned', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], 'Shakes the toolhead along X and then Y, measures how the printer resonates, and saves the input shaper that cancels it. Takes about 5 minutes.', 'Calibrate input shaper', {}],
  running: [0, ['Measuring resonance…', 'Not tuned', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], 'Shakes the toolhead along X and then Y, measures how the printer resonates, and saves the input shaper that cancels it. Takes about 5 minutes.', null, {}],
  chopper: [2, ['Done', 'Not tuned', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], "Moves the toolhead along each X and Y motor's diagonal at a range of speeds, measures each motor's ripple, and saves a correction that cancels it. Takes about 12 minutes.", 'Calibrate phase correction', { 0: 'Calibrate again', 1: 'Run chopper tuning' }],
  'chopper-running': [1, ['Done', 'stepper_x · Searching · 48 / 260', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], "Runs each X and Y motor across a range of speeds, then tries the driver's chopper settings at its loudest speed and saves settings only when they measure quieter. Takes up to about 25 minutes a motor.", null, {}],
  'phase-again': [2, ['Done', 'Done', 'Calibrate again', 'Not run here', 'Run full bed mesh first.'], 'Chopper tuning changed the motor settings, so calibrate phase correction again.', 'Calibrate phase correction', { 0: 'Calibrate again', 1: 'Tune again' }],
  bed: [3, ['Done', 'Not tuned', 'Done', 'Not run here', 'Run full bed mesh first.'], 'Levels the bed with Z tilt. Takes a full bed mesh and saves it as a bed profile named "default". Takes about 7 minutes. Run input shaper and phase correction first.', 'Run full bed mesh', { 0: 'Calibrate again', 1: 'Run chopper tuning', 2: 'Calibrate again' }],
  interrupted: [3, ['Done', 'Done', 'Done', 'Not confirmed', 'Run full bed mesh first.'], 'Connection was lost. Check the saved mesh in Valve Oil UI before confirming the bed result.', 'I checked the saved mesh', {}],
  print: [4, ['Done', 'Done', 'Done', 'Done', 'Adjust in Print → Tune during a print'], "Start a print and watch the first layer. If it's too high or too low, adjust Z offset in Print → Tune while it prints. The printer keeps the new offset when the print ends.", null, {}],
} as const satisfies Record<string, Example>

export function Calibration({ step }: { step: keyof typeof examples }) {
  const [current, statuses, detail, action, rowButtons]: Example = examples[step]
  return (
    <SettingsFrame pane="calibration">
      <div className="grid gap-1">
        {steps.map((title, index) => (
          <div key={title} className="card flex h-[46px] items-center justify-between gap-2 px-3.5!">
            <div className="flex flex-col justify-center">
              <div className="text-[16px] leading-tight font-bold">{index + 1}. {title}</div>
              <div className={`text-[13px] leading-tight ${statuses[index] === 'Done' ? 'text-good' : index === current ? 'text-accent-ink' : 'text-ink-2'}`}>{statuses[index]}</div>
            </div>
            {rowButtons[index] && <button className="btn h-11 w-[210px] text-[14px]!">{rowButtons[index]}</button>}
          </div>
        ))}
      </div>
      <div className="text-[13px] leading-snug text-ink-2">{detail}</div>
      {action && <button className="btn btn-primary mt-auto ml-auto h-12 w-[260px] text-[15px]!">{action}</button>}
    </SettingsFrame>
  )
}
