// Bed screws on the VO screen: Settings → Calibration → Bed screws, a page of its own with the bed from above.
// VO_CORNER_BED_SCREW_CHECK (Klipper's SCREWS_TILT_CALCULATE after homing and Z tilt) as Valve Oil UI's Tune → Bed →
// Bed leveling runs it, and Klipper's by-hand BED_SCREWS_ADJUST when it starts from the console.
import type { ReactNode } from 'react'
import { Anchor, Check, ChevronRight, CircleAlert, Hand, Scale, X } from 'lucide-react'
import { Frame } from './main'
import { SettingsFrame } from './system'
import { Back } from './flow'

type Corner = 'fl' | 'fr' | 'rr' | 'rl'

function Page({ children, side, overlay }: { children: ReactNode; side: ReactNode; overlay?: ReactNode }) {
  return (
    <Frame tab="settings" title={<Back>Bed screws</Back>}>
      <div className="grid h-full grid-cols-[1fr_272px] gap-3">
        {children}
        <div className="flex min-h-0 flex-col gap-3">{side}</div>
      </div>
      {overlay}
    </Frame>
  )
}

// ---- the dial: how far and which way to turn, as a clock face --------------------------------------------------------

type Tone = 'good' | 'warn' | 'muted' | 'accent'
const STROKE: Record<Tone, string> = { good: 'var(--green)', warn: 'var(--orange)', muted: 'var(--ink-3)', accent: 'var(--accent)' }

/** A screw head from above: the arc runs from 12 o'clock as far as the screw turns, its arrow the way it turns. */
function Dial({ minutes, sign, tone, size = 64, children }: { minutes?: number; sign?: 'CW' | 'CCW'; tone: Tone; size?: number; children?: ReactNode }) {
  const r = size / 2 - 6
  const c = size / 2
  const turns = minutes != null ? Math.floor(minutes / 60) : 0
  const f = minutes != null ? (minutes % 60) / 60 : 0
  const dir = sign === 'CCW' ? -1 : 1
  const end = -Math.PI / 2 + dir * f * 2 * Math.PI
  const ex = c + r * Math.cos(end)
  const ey = c + r * Math.sin(end)
  const arc = f > 0 ? `M ${c} ${c - r} A ${r} ${r} 0 ${f > 0.5 ? 1 : 0} ${dir > 0 ? 1 : 0} ${ex} ${ey}` : ''
  // The arrowhead points along the arc's tangent at its end.
  const tx = -Math.sin(end) * dir
  const ty = Math.cos(end) * dir
  const nx = Math.cos(end)
  const ny = Math.sin(end)
  const head = `${ex + tx * 7},${ey + ty * 7} ${ex - tx * 3 + nx * 6},${ey - ty * 3 + ny * 6} ${ex - tx * 3 - nx * 6},${ey - ty * 3 - ny * 6}`
  return (
    <div className="relative grid flex-none place-items-center" style={{ width: size, height: size }}>
      <svg width={size} height={size} className="absolute inset-0">
        <circle cx={c} cy={c} r={r} fill="var(--surface)" stroke={turns ? STROKE[tone] : 'var(--line-strong)'} strokeWidth={6} opacity={turns ? 0.45 : 1} />
        {[0, 1, 2, 3].map((q) => (
          <line key={q} x1={c} y1={c - r - 3} x2={c} y2={c - r + 3} stroke="var(--ink-3)" strokeWidth={1.5} transform={`rotate(${q * 90} ${c} ${c})`} />
        ))}
        {arc && <path d={arc} fill="none" stroke={STROKE[tone]} strokeWidth={6} strokeLinecap="round" />}
        {arc && <polygon points={head} fill={STROKE[tone]} />}
      </svg>
      <div className="relative grid place-items-center">{children}</div>
    </div>
  )
}

// ---- the bed from above ----------------------------------------------------------------------------------------------

type ScrewState =
  | { kind: 'idle' }
  | { kind: 'waiting' }
  | { kind: 'probing' }
  | { kind: 'probed' }
  | { kind: 'base'; z: string }
  | { kind: 'turn'; minutes: number; sign: 'CW' | 'CCW'; z: string }
  | { kind: 'here' }
  | { kind: 'accepted' }

function ScrewCell({ name, state, corner }: { name: string; state: ScrewState; corner: Corner }) {
  const right = corner === 'fr' || corner === 'rr'
  const level = state.kind === 'turn' && state.minutes < 6
  let dial: ReactNode
  let line1: ReactNode = null
  let line2: ReactNode = null
  switch (state.kind) {
    case 'idle':
      dial = <Dial tone="muted"><span className="h-2.5 w-2.5 rounded-full bg-ink-3" /></Dial>
      break
    case 'waiting':
      dial = <Dial tone="muted"><span className="h-2.5 w-2.5 rounded-full bg-ink-3" /></Dial>
      line1 = <span className="text-[13px] text-ink-3">Waiting</span>
      break
    case 'probing':
      dial = (
        <div className="rounded-full shadow-[0_0_0_3px_var(--accent),0_0_0_9px_var(--accent-tint)]">
          <Dial tone="accent"><span className="h-3 w-3 rounded-full bg-accent" /></Dial>
        </div>
      )
      line1 = <span className="text-[13px] font-semibold text-accent-ink">Probing…</span>
      break
    case 'probed':
      dial = <Dial tone="muted"><Check size={22} className="text-ink-2" /></Dial>
      line1 = <span className="text-[13px] text-ink-3">Probed</span>
      break
    case 'base':
      dial = <Dial tone="muted"><Anchor size={22} className="text-ink-2" /></Dial>
      line1 = <span className="text-[20px] leading-tight font-bold text-ink-2">Base</span>
      line2 = <span className="text-[13px] text-ink-3">Don't turn</span>
      break
    case 'turn':
      dial = level ? (
        <Dial tone="good"><Check size={26} className="text-good" /></Dial>
      ) : (
        <Dial tone="warn" minutes={state.minutes} sign={state.sign} />
      )
      line1 = (
        <span className={`num text-[26px] leading-tight font-bold ${level ? 'text-good' : ''}`}>
          {`${String(Math.floor(state.minutes / 60)).padStart(2, '0')}:${String(state.minutes % 60).padStart(2, '0')}`}
        </span>
      )
      line2 = (
        <span className="text-[13px] leading-tight text-ink-2">
          {level ? 'Level' : state.sign === 'CW' ? 'Clockwise' : 'Counterclockwise'}
          <span className="num block text-ink-3">{state.z}</span>
        </span>
      )
      break
    case 'here':
      dial = (
        <div className="rounded-full shadow-[0_0_0_3px_var(--accent),0_0_0_9px_var(--accent-tint)]">
          <Dial tone="accent"><Hand size={22} className="text-accent-ink" /></Dial>
        </div>
      )
      line1 = <span className="text-[13px] font-semibold text-accent-ink">Nozzle here</span>
      break
    case 'accepted':
      dial = <Dial tone="good"><Check size={26} className="text-good" /></Dial>
      line1 = <span className="text-[13px] font-semibold text-good">Accepted</span>
      break
  }
  return (
    <div className={`flex items-center gap-3 ${right ? 'flex-row-reverse text-right' : ''}`}>
      {dial}
      <div className="flex min-w-0 flex-col">
        <span className="text-[14px] leading-tight font-semibold text-ink-2">{name}</span>
        {line1}
        {line2}
      </div>
    </div>
  )
}

/** The bed from above, front at the bottom, a screw in each corner. */
function BedMap({ states, names }: { states: Record<Corner, ScrewState>; names?: Partial<Record<Corner, string>> }) {
  return (
    <div className="relative flex h-full flex-col">
      <div className="relative min-h-0 flex-1 rounded-xl border border-line-strong bg-inset">
        {/* Faint grid, as a bed plate. */}
        <div className="absolute inset-0 rounded-xl opacity-40" style={{ backgroundImage: 'linear-gradient(var(--line) 1px, transparent 1px), linear-gradient(90deg, var(--line) 1px, transparent 1px)', backgroundSize: '40px 40px' }} />
        <div className="absolute inset-0 grid grid-cols-2 grid-rows-2 p-4">
          <div className="self-start justify-self-start"><ScrewCell corner="rl" name={names?.rl ?? 'Rear left'} state={states.rl} /></div>
          <div className="self-start justify-self-end"><ScrewCell corner="rr" name={names?.rr ?? 'Rear right'} state={states.rr} /></div>
          <div className="self-end justify-self-start"><ScrewCell corner="fl" name={names?.fl ?? 'Front left'} state={states.fl} /></div>
          <div className="self-end justify-self-end"><ScrewCell corner="fr" name={names?.fr ?? 'Front right'} state={states.fr} /></div>
        </div>
      </div>
      <div className="pt-1 text-center text-[11px] font-semibold tracking-wider text-ink-3 uppercase">Front</div>
    </div>
  )
}

const all = (s: ScrewState): Record<Corner, ScrewState> => ({ fl: s, fr: s, rr: s, rl: s })

function Pill({ tone, children }: { tone: 'good' | 'warn' | 'bad' | 'muted'; children: ReactNode }) {
  return <span className={`pill tone-${tone} self-start text-[13px]!`}>{children}</span>
}

// ---- the pages -------------------------------------------------------------------------------------------------------

/** Settings → Calibration with the way in: Bed screws beside the guided steps' button. */
function Entry() {
  const steps: [string, string, string][] = [
    ['Input shaper', 'Done', 'text-good'],
    ['Phase correction', 'Done', 'text-good'],
    ['Full bed mesh', 'Not run here', 'text-accent-ink'],
    ['Print Z offset', 'Run full bed mesh first.', 'text-ink-2'],
  ]
  return (
    <SettingsFrame pane="calibration">
      {steps.map(([title, status, tone], i) => (
        <div key={title} className="card flex h-[50px] flex-col justify-center px-3.5!">
          <div className="text-[16px] font-bold">{i + 1}. {title}</div>
          <div className={`text-[13px] ${tone}`}>{status}</div>
        </div>
      ))}
      <div className="text-[13px] leading-snug text-ink-2">Levels the bed with Z tilt. Takes a full bed mesh and saves it as a bed profile named "default". Takes about 7 minutes.</div>
      <div className="mt-auto flex items-center gap-3">
        <button className="btn h-12 px-4! text-[15px]!"><Scale size={18} /> Bed screws <ChevronRight size={18} className="text-ink-3" /></button>
        <button className="btn btn-primary ml-auto h-12 w-[260px] text-[15px]!">Run full bed mesh</button>
      </div>
    </SettingsFrame>
  )
}

function Ready({ ask }: { ask?: boolean }) {
  return (
    <Page
      side={
        <>
          <div className="card flex flex-col gap-1.5 p-3.5!">
            <div className="text-[17px] font-bold">Not checked yet</div>
            <div className="text-[13px] leading-snug text-ink-2">Homes, runs Z tilt adjust, then probes beside each screw and shows how far to turn it.</div>
          </div>
          <div className="mt-auto flex flex-col gap-2.5">
            <button className="btn btn-primary h-[56px] text-[16px]!">Check bed screws</button>
          </div>
        </>
      }
      overlay={ask && <Ask />}
    >
      <BedMap states={all({ kind: 'idle' })} />
    </Page>
  )
}

function Ask() {
  return (
    <div className="absolute inset-0 grid place-items-center bg-[rgb(0_0_0/0.6)]">
      <div className="card flex w-[460px] flex-col gap-2 p-5!">
        <div className="text-[20px] font-bold">Check bed screws?</div>
        <div className="text-[15px] text-ink-2">The printer homes, levels the bed with Z tilt, then probes beside each screw. Clear the bed first.</div>
        <div className="mt-3 grid grid-cols-2 gap-3">
          <button className="btn h-[56px] text-[16px]!">Back</button>
          <button className="btn btn-primary h-[56px] text-[16px]!">Start</button>
        </div>
      </div>
    </div>
  )
}

function Stage({ done, now, children, extra }: { done?: boolean; now?: boolean; children: ReactNode; extra?: ReactNode }) {
  return (
    <div className="flex items-center gap-2.5">
      <span className={`grid h-6 w-6 flex-none place-items-center rounded-full ${done ? 'bg-good-tint text-good' : now ? 'bg-accent-tint text-accent-ink' : 'bg-inset text-ink-3'}`}>
        {done ? <Check size={15} /> : <span className={`h-2 w-2 rounded-full ${now ? 'bg-accent' : 'bg-ink-3'}`} />}
      </span>
      <span className={`flex-1 text-[15px] ${done ? 'text-ink-2' : now ? 'font-bold text-accent-ink' : 'text-ink-3'}`}>{children}</span>
      {extra}
    </div>
  )
}

function Running() {
  return (
    <Page
      side={
        <div className="card flex flex-col gap-3 p-3.5!">
          <div className="text-[17px] font-bold">Checking bed screws…</div>
          <Stage done>Homing</Stage>
          <Stage done>Z tilt adjust</Stage>
          <Stage now extra={<span className="num text-[15px] font-bold text-accent-ink">2 / 4</span>}>Probing screws</Stage>
          <div className="bar"><i style={{ width: '62%' }} /></div>
        </div>
      }
    >
      <BedMap states={{ fl: { kind: 'probed' }, fr: { kind: 'probing' }, rr: { kind: 'waiting' }, rl: { kind: 'waiting' } }} />
    </Page>
  )
}

function Results({ level }: { level?: boolean }) {
  const states: Record<Corner, ScrewState> = level
    ? { fl: { kind: 'base', z: '' }, fr: { kind: 'turn', minutes: 2, sign: 'CW', z: '−0.006 mm' }, rr: { kind: 'turn', minutes: 4, sign: 'CCW', z: '+0.011 mm' }, rl: { kind: 'turn', minutes: 0, sign: 'CW', z: '−0.001 mm' } }
    : { fl: { kind: 'base', z: '' }, fr: { kind: 'turn', minutes: 15, sign: 'CW', z: '−0.175 mm' }, rr: { kind: 'turn', minutes: 75, sign: 'CCW', z: '+0.875 mm' }, rl: { kind: 'turn', minutes: 3, sign: 'CW', z: '−0.035 mm' } }
  return (
    <Page
      side={
        <>
          <div className="card flex flex-col gap-2 p-3.5!">
            {level ? (
              <>
                <div className="flex items-center gap-2 text-[20px] font-bold text-good"><Check size={22} /> Bed is level</div>
                <Pill tone="good">Max deviation 0.011 mm</Pill>
              </>
            ) : (
              <>
                <div className="text-[20px] font-bold">Turn 2 screws</div>
                <Pill tone="warn">Max deviation 0.875 mm</Pill>
                <div className="text-[13px] leading-snug text-ink-2">Turn each screw the way its arrow shows, then check again. 01:15 is one full turn and a quarter.</div>
              </>
            )}
          </div>
          <div className="mt-auto flex flex-col gap-2.5">
            <button className={`btn ${level ? '' : 'btn-primary'} h-[56px] text-[16px]!`}>Check again</button>
          </div>
        </>
      }
    >
      <BedMap states={states} />
    </Page>
  )
}

function Failed() {
  return (
    <Page
      side={
        <>
          <div className="card flex flex-col gap-2 p-3.5!">
            <div className="flex items-center gap-2 text-[18px] font-bold text-bad"><CircleAlert size={20} /> Check stopped</div>
            <div className="text-[14px] leading-snug text-ink-2">Probe triggered prior to movement</div>
          </div>
          <div className="mt-auto flex flex-col gap-2.5">
            <button className="btn btn-primary h-[56px] text-[16px]!">Try again</button>
          </div>
        </>
      }
    >
      <BedMap states={{ fl: { kind: 'probed' }, fr: { kind: 'idle' }, rr: { kind: 'idle' }, rl: { kind: 'idle' } }} />
    </Page>
  )
}

/** Klipper's BED_SCREWS_ADJUST: the nozzle waits over a screw for the paper test, and Accept or Adjusted moves on. */
function ByHand({ fine }: { fine?: boolean }) {
  const states: Record<Corner, ScrewState> = fine
    ? { fl: { kind: 'accepted' }, fr: { kind: 'accepted' }, rr: { kind: 'here' }, rl: { kind: 'idle' } }
    : { fl: { kind: 'accepted' }, fr: { kind: 'here' }, rr: { kind: 'idle' }, rl: { kind: 'idle' } }
  return (
    <Page
      side={
        <>
          <div className="card flex flex-col gap-1 p-3.5!">
            <span className="section-label">Screw</span>
            <div className="text-[22px] leading-tight font-bold">{fine ? 'Rear right' : 'Front right'}</div>
            <div className="text-[14px] text-ink-2">{fine ? '3 of 4 · fine adjustment' : '2 of 4'}</div>
            <div className="mt-2 flex items-baseline justify-between">
              <span className="section-label">Accepted screws</span>
              <span className="num text-[15px] font-bold">{fine ? 2 : 1} <span className="text-[13px] font-normal text-ink-3">of 4</span></span>
            </div>
            <div className="bar"><i style={{ width: fine ? '50%' : '25%' }} /></div>
          </div>
          <div className="text-[13px] leading-snug text-ink-2">Slide a sheet of paper under the nozzle and turn the screw until it drags slightly. Press <b>Adjusted</b> if you turned it a lot, or <b>Accept</b> to go on.</div>
          <div className="mt-auto grid grid-cols-2 gap-2.5">
            <button className="btn h-[52px] text-[15px]!">Adjusted</button>
            <button className="btn btn-primary h-[52px] text-[15px]!">Accept</button>
            <button className="btn btn-danger col-span-2 h-[44px] text-[14px]!"><X size={17} /> Abort</button>
          </div>
        </>
      }
    >
      <BedMap states={states} />
    </Page>
  )
}

export const BED_SCREWS: Record<string, () => ReactNode> = {
  'bed-screws-entry': Entry,
  'bed-screws': () => <Ready />,
  'bed-screws-ask': () => <Ready ask />,
  'bed-screws-running': Running,
  'bed-screws-results': () => <Results />,
  'bed-screws-level': () => <Results level />,
  'bed-screws-failed': Failed,
  'bed-screws-by-hand': () => <ByHand />,
  'bed-screws-by-hand-fine': () => <ByHand fine />,
}
