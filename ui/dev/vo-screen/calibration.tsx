import { SettingsFrame } from './system'

// A Plus 5, which has chopper tuning and phase correction. A printer without them (Max 4, Smart 5) leaves their rows
// out and keeps 50 px rows.
const steps = ['Input shaper', 'Chopper tuning', 'Phase correction', 'Full bed mesh', 'Print Z offset']
const examples = {
  shaper: [0, ['Not calibrated', 'Not tuned', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], 'Shakes the toolhead along X and then Y, measures how the printer resonates, and saves the input shaper that cancels it. Takes about 5 minutes.', 'Calibrate input shaper'],
  running: [0, ['Measuring resonance…', 'Not tuned', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], 'Shakes the toolhead along X and then Y, measures how the printer resonates, and saves the input shaper that cancels it. Takes about 5 minutes.', null],
  chopper: [1, ['Done', 'Not tuned', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], "Runs each X and Y motor across a range of speeds, then tries the driver's chopper settings at its loudest speed and saves settings only when they measure quieter. Takes up to about 25 minutes a motor.", 'Run chopper tuning'],
  'chopper-running': [1, ['Done', 'stepper_x · Searching · 48 / 260', 'Not calibrated', 'Not run here', 'Run full bed mesh first.'], "Runs each X and Y motor across a range of speeds, then tries the driver's chopper settings at its loudest speed and saves settings only when they measure quieter. Takes up to about 25 minutes a motor.", null],
  bed: [3, ['Done', 'Done', 'Done', 'Not run here', 'Run full bed mesh first.'], 'Levels the bed with Z tilt. Takes a full bed mesh and saves it as a bed profile named "default". Takes about 7 minutes. Run input shaper, chopper tuning and phase correction first.', 'Run full bed mesh'],
  interrupted: [3, ['Done', 'Done', 'Done', 'Not confirmed', 'Run full bed mesh first.'], 'Connection was lost. Check the saved mesh in Valve Oil UI before confirming the bed result.', 'I checked the saved mesh'],
  print: [4, ['Done', 'Done', 'Done', 'Done', 'Adjust in Print → Tune during a print'], "Start a print and watch the first layer. If it's too high or too low, adjust Z offset in Print → Tune while it prints. The printer keeps the new offset when the print ends.", null],
} as const

export function Calibration({ step }: { step: keyof typeof examples }) {
  const [current, statuses, detail, action] = examples[step]
  return (
    <SettingsFrame pane="calibration">
      <div className="grid gap-1">
        {steps.map((title, index) => (
          <div key={title} className="card flex h-[46px] flex-col justify-center px-3.5!">
            <div className="text-[16px] leading-tight font-bold">{index + 1}. {title}</div>
            <div className={`text-[13px] leading-tight ${statuses[index] === 'Done' ? 'text-good' : index === current ? 'text-accent-ink' : 'text-ink-2'}`}>{statuses[index]}</div>
          </div>
        ))}
      </div>
      <div className="text-[13px] leading-snug text-ink-2">{detail}</div>
      {action && <button className="btn btn-primary mt-auto ml-auto h-12 w-[260px] text-[15px]!">{action}</button>}
    </SettingsFrame>
  )
}
