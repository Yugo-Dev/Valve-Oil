// Mockups of the VO screen, Valve Oil's touchscreen app, at the panel's 800x480, drawn with Valve Oil UI's own
// stylesheet and icons so the two read as one product. Development only: not built into Valve Oil UI.
//
//   npm run dev, then http://localhost:5173/dev/vo-screen/#home
//   ?accent=%23RRGGBB  the printer's accent color, as Settings -> General sets it
//   ?name=Garage%20Max  the printer's name
import { createRoot } from 'react-dom/client'
import type { ReactNode } from 'react'
import {
  Box,
  Fan,
  Flame,
  Folder,
  House,
  Layers,
  Move,
  OctagonX,
  SlidersHorizontal,
  Snowflake,
  Thermometer,
} from 'lucide-react'
import './mockups.css'
import { accentCss } from '../../src/lib/identity'
import { Spool as VoSpool } from '../../src/components/Spool'
import { BoxHeat, BoxHeating, KlipperStopped, SettingsNetwork, SettingsScreen, SettingsUpdates, Standby, WifiJoin, NameEdit, chosen } from './system'
import { CancelAsk, Objects, Finished, PrintSetup, PrintStart, Runout, TempsChart, Toggle, Tune } from './flow'
import { HOME_BOX_FILES } from './home-box-files'
import { SCREENSAVER } from './screensaver'
import { TIME_ZONE } from './time-zone'
import { Calibration } from './calibration'
import { EXTRUDE } from './extrude'
import { USB_INSTALL } from './usb-install'
import { SPOOLMAN } from './spoolman'
import { BED_SCREWS } from './bed-screws'
import { ChoiceSheet, ColSpark, Keypad, PARTS, PrintCard } from './parts'

const params = new URLSearchParams(location.search)
const accent = params.get('accent')
const printerName = params.get('name') ?? 'QIDI Max 4'
if (accent) {
  const style = document.createElement('style')
  style.textContent = accentCss(accent)
  document.head.append(style)
}

// ---- the frame ------------------------------------------------------------------------------------------------------

type Tab = 'home' | 'files' | 'box' | 'control' | 'settings'
const TABS: { id: Tab; label: string; icon: ReactNode }[] = [
  { id: 'home', label: 'Home', icon: <House size={24} /> },
  { id: 'files', label: 'Files', icon: <Folder size={24} /> },
  { id: 'box', label: 'Box', icon: <Box size={24} /> },
  { id: 'control', label: 'Control', icon: <Move size={24} /> },
  { id: 'settings', label: 'Settings', icon: <SlidersHorizontal size={24} /> },
]

const printerIcon = params.get('icon') ? '/dev/vo-screen/icon-sample.svg' : null

/** The printer's icon from VO UI's Settings when one is set, as VO UI's top-left logo is, or else Valve Oil's oil can. */
function Logo() {
  return printerIcon ? <img src={printerIcon} alt="" width={40} height={40} /> : <img src="/favicon.svg" alt="" width={22} height={40} />
}

export function Frame({ tab, title, sub, progress, children }: { tab: Tab; title?: ReactNode; sub?: ReactNode; progress?: number; children: ReactNode }) {
  return (
    <div className="relative flex h-[480px] w-[800px] overflow-hidden bg-page text-ink" style={{ fontSize: 15 }}>
      <nav className="flex w-[84px] flex-none flex-col items-stretch gap-1 border-r border-line bg-rail px-1.5 py-2">
        <div className="grid h-[52px] place-items-center"><Logo /></div>
        {TABS.map((t) => (
          <div key={t.id} className={`rail-item min-h-[68px]! ${t.id === tab ? 'on' : ''}`} style={{ fontSize: 13 }}>
            {t.icon}
            <span>{t.label}</span>
          </div>
        ))}
      </nav>
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="relative flex h-[56px] flex-none items-center gap-3 border-b border-line px-4">
          <div className="min-w-0 flex-1">
            {title ?? (
              <>
                <div className="truncate text-[17px] leading-tight font-bold">{printerName}</div>
                {sub && <div className="truncate text-[13px] text-ink-2">{sub}</div>}
              </>
            )}
          </div>
          <div className="num text-[15px] font-semibold text-ink-2">14:32</div>
          {/* Stop shows only while a print runs or is paused, the screens with a progress line. */}
          {progress !== undefined && progress < 100 && <button className="estop h-[40px]! px-3! text-[15px]!"><OctagonX size={18} /> Stop</button>}
          {progress != null && (
            <div className="absolute right-0 -bottom-px left-0 h-[3px] bg-inset"><div className="h-full bg-accent" style={{ width: `${progress}%` }} /></div>
          )}
        </header>
        <main className="min-h-0 flex-1 p-3">{children}</main>
      </div>
    </div>
  )
}

export function Segments<T extends string>({ value, options }: { value: T; options: { value: T; label: ReactNode }[] }) {
  return (
    <div className="seg">
      {options.map((o) => (
        <button key={o.value} className={`h-[38px]! px-4! text-[15px]! ${o.value === value ? chosen : ''}`}>
          {o.label}
        </button>
      ))}
    </div>
  )
}

// ---- shared parts, as Valve Oil UI draws them -------------------------------------------------------------------------

/** VO UI's own spool drawing: the filament color, winding rings, and the slot label on the hub when given. */
export function Spool({ color, size = 44, empty, label }: { color?: string; size?: number; empty?: boolean; label?: string }) {
  return <VoSpool slot={{ label: label ?? '', present: !empty && !!color, color: color ?? '', reading: false }} size={size} label={!!label} />
}

export function HeaterTile({ icon, name, now, target, heating }: { icon: ReactNode; name: string; now: number; target: number; heating?: boolean }) {
  return (
    <div className={`card flex flex-col gap-1 p-3! ${heating ? 'shadow-[inset_0_0_0_1.5px_var(--accent)]!' : ''}`}>
      <div className="flex items-center gap-2 text-[14px] font-semibold text-ink-2">
        <span className={heating ? 'text-accent-ink' : ''}>{icon}</span>
        {name}
      </div>
      <div className="num text-[34px] leading-none font-bold">
        {now}
        <span className="text-[18px] text-ink-3">°C</span>
      </div>
      <div className={`text-[14px] font-semibold ${heating ? 'text-accent-ink' : 'text-ink-3'}`}>{target ? `→ ${target} °C` : 'Off'}</div>
    </div>
  )
}



// ---- Printing --------------------------------------------------------------------------------------------------------

function Printing({ overlay }: { overlay?: ReactNode } = {}) {
  return (
    <Frame tab="home" sub="Printing · 47% · done at 17:03" progress={47}>
      <div className="grid h-full grid-cols-[1fr_232px] gap-3">
        <PrintCard />
        <div className="[&>div]:h-full"><ColSpark /></div>
      </div>
      {overlay}
    </Frame>
  )
}

// ---- Control ---------------------------------------------------------------------------------------------------------

type ControlTab = 'move' | 'heat' | 'fans'
function ControlFrame({ tab, children }: { tab: ControlTab; children: ReactNode }) {
  return (
    <Frame
      tab="control"
      title={
        <Segments
          value={tab}
          options={[
            { value: 'move', label: <><Move size={17} /> Move</> },
            { value: 'heat', label: <><Flame size={17} /> Temperatures</> },
            { value: 'fans', label: <><Fan size={17} /> Fans</> },
          ]}
        />
      }
    >
      {children}
    </Frame>
  )
}

function ControlHeat({ keypad }: { keypad?: boolean } = {}) {
  const rows = [
    { icon: <Flame size={20} />, name: 'Nozzle', now: 212, target: 250 },
    { icon: <Layers size={20} />, name: 'Bed', now: 58, target: 60 },
    { icon: <Thermometer size={20} />, name: 'Chamber', now: 38, target: 0 },
  ]
  return (
    <ControlFrame tab="heat">
      <div className="flex h-full flex-col gap-3">
        <div className="flex items-center gap-2">
          <span className="section-label mr-1">Presets</span>
          {['PLA', 'PETG', 'ABS', 'ASA'].map((p) => <button key={p} className="btn h-[48px] px-5! text-[16px]!">{p}</button>)}
          <button className="btn ml-auto h-[48px] text-[15px]!"><Snowflake size={18} /> Cool down</button>
        </div>
        <div className="card flex flex-1 flex-col justify-around p-0!">
          {rows.map((r, i) => (
            <div key={r.name} className={`flex items-center gap-4 px-4 ${i ? 'border-t border-line' : ''} h-full`}>
              <span className={r.target ? 'text-accent-ink' : 'text-ink-3'}>{r.icon}</span>
              <span className="w-[100px] text-[17px] font-semibold">{r.name}</span>
              <span className="num w-[90px] text-[30px] font-bold">{r.now}°</span>
              <span className={`text-[14px] font-semibold ${r.target ? 'text-accent-ink' : 'text-ink-3'}`}>{r.target ? (r.now < r.target ? 'Heating' : 'At target') : 'Off'}</span>
              <div className="ml-auto flex items-center gap-2">
                <button className="btn h-[56px] w-[56px] p-0! text-[24px]!">−</button>
                <div className={`num grid h-[56px] w-[104px] place-items-center rounded-xl bg-inset text-[26px] font-bold ${r.target ? '' : 'text-ink-3'}`}>{r.target ? `${r.target}°` : 'Off'}</div>
                <button className="btn h-[56px] w-[56px] p-0! text-[24px]!">+</button>
              </div>
            </div>
          ))}
        </div>
      </div>
      {keypad && (
        <div className="absolute inset-0 grid place-items-center bg-[rgb(0_0_0/0.6)]">
          <Keypad />
        </div>
      )}
    </ControlFrame>
  )
}

function FanRow({ name, value, first }: { name: string; value: number; first?: boolean }) {
  return (
    <div className={`flex h-full items-center gap-4 px-4 ${first ? '' : 'border-t border-line'}`}>
      <span className={value ? 'text-accent-ink' : 'text-ink-3'}><Fan size={20} /></span>
      <span className="w-[200px] text-[17px] font-semibold">{name}</span>
      <div className="relative h-[44px] flex-1">
        <div className="absolute top-1/2 h-[10px] w-full -translate-y-1/2 rounded-full bg-inset" />
        <div className="absolute top-1/2 h-[10px] -translate-y-1/2 rounded-full bg-accent" style={{ width: `${value}%` }} />
        <div className="absolute top-1/2 h-[34px] w-[34px] -translate-x-1/2 -translate-y-1/2 rounded-full border-[3px] border-accent bg-page" style={{ left: `${value}%` }} />
      </div>
      <span className={`num w-[64px] text-right text-[20px] font-bold ${value ? '' : 'text-ink-3'}`}>{value ? `${value}%` : 'Off'}</span>
    </div>
  )
}

function ControlFans() {
  return (
    <ControlFrame tab="fans">
      <div className="flex h-full flex-col gap-3">
        <div className="card flex flex-1 flex-col p-0!">
          <FanRow name="Part fan" value={80} first />
          <FanRow name="Auxiliary fan" value={40} />
          <FanRow name="Chamber exhaust fan" value={0} />
          <div className="flex h-full items-center gap-4 border-t border-line px-4">
            <span className="text-accent-ink"><Snowflake size={20} /></span>
            <span className="flex-1 text-[17px] font-semibold">Polar cooler</span>
            <Toggle on />
          </div>
        </div>
        <button className="btn h-[52px] text-[16px]!">All fans off</button>
      </div>
    </ControlFrame>
  )
}

// ---- which mockup ----------------------------------------------------------------------------------------------------

const SCREENS: Record<string, () => ReactNode> = {
  calibration: () => <Calibration step="shaper" />,
  'calibration-bed': () => <Calibration step="bed" />,
  'calibration-running': () => <Calibration step="running" />,
  'calibration-chopper': () => <Calibration step="chopper" />,
  'calibration-chopper-running': () => <Calibration step="chopper-running" />,
  'calibration-phase-again': () => <Calibration step="phase-again" />,
  'calibration-interrupted': () => <Calibration step="interrupted" />,
  'calibration-print': () => <Calibration step="print" />,
  printing: Printing,
  'print-setup': PrintSetup,
  'print-start': PrintStart,
  tune: Tune,
  objects: () => <Objects />,
  'objects-ask': () => <Objects ask />,
  'box-heat': BoxHeat,
  'box-heating': BoxHeating,
  'settings-screen': SettingsScreen,
  'settings-updates': SettingsUpdates,
  'settings-network': SettingsNetwork,
  'wifi-join': WifiJoin,
  'name-edit': NameEdit,
  'klipper-stopped': KlipperStopped,
  standby: () => <Standby />,
  runout: Runout,
  finished: Finished,
  'cancel-ask': () => <Printing overlay={<CancelAsk />} />,
  'temps-chart': () => <Printing overlay={<TempsChart />} />,
  'control-move': EXTRUDE['control-move-extrude'],
  'control-heat': ControlHeat,
  'control-heat-keypad': () => <ControlHeat keypad />,
  'control-fans': ControlFans,
  ...HOME_BOX_FILES,
  ...SCREENSAVER,
  ...TIME_ZONE,
  ...EXTRUDE,
  ...USB_INSTALL,
  ...SPOOLMAN,
  ...BED_SCREWS,
}

function Index() {
  return (
    <div className="p-6 text-ink">
      {Object.keys(SCREENS).map((id) => (
        <div key={id}><a className="underline" href={`#${id}`} onClick={() => setTimeout(() => location.reload())}>{id}</a></div>
      ))}
    </div>
  )
}

// Single pieces for choosing between options: #part/<id> draws one piece at its real size on the page color.

function PartView({ id }: { id: string }) {
  const Part = PARTS[id]
  return (
    <div className="inline-block bg-page p-3 text-ink" style={{ fontSize: 15 }} id="part">
      {Part ? <Part /> : `no part ${id}`}
    </div>
  )
}

const hash = location.hash.slice(1)
if (hash.startsWith('choice/')) document.documentElement.style.background = '#000'
const Screen = hash.startsWith('choice/') ? () => <ChoiceSheet id={hash.slice(7)} /> : hash.startsWith('part/') ? () => <PartView id={hash.slice(5)} /> : (SCREENS[hash] ?? Index)
createRoot(document.getElementById('root')!).render(<Screen />)
