# QIDI Box

[← Back to the README](../README.md)

The **QIDI Box** card in [this project's Fluidd](fluidd.md) shows every Box's slots, the filament path, and tool mapping, and controls loading, the Box heater, and Box settings. See [thelegendtubaguy/fluidd](https://github.com/thelegendtubaguy/fluidd) for how to use it.

This page covers what Valve Oil changes for the Box.

## Tool mapping

A normal print end restores the default tool mapping, T0 → 1A, T1 → 1B, and so on. `VO_RESET_TOOL_MAPPINGS` restores it while the printer is idle.

### Printing from the external spool with a Box attached

**Use QIDI Box** decides whether prints load filament from the Box. Switch it on the QIDI Box card in Valve Oil UI or on the VO screen's Box tab. It applies to every later print, including prints sent straight from a slicer, until you switch it back. It can't be changed during a print.

While **Use QIDI Box** is off, the Box loads nothing. A Box slot's Load is hidden in Valve Oil UI, on the VO screen, and on Fluidd's Box card, and a load from the touchscreen or the console says `Use QIDI Box is off` and doesn't move or heat anything. Turn **Use QIDI Box** on to load a slot. Unload and Eject still work, so a slot loaded before you turned it off can come out of the toolhead.

To load the external spool with a Box attached, select the external spool on the Box card in Valve Oil UI, on the VO screen's Box tab, or on Fluidd's Box card and press **Load**. It's there while the toolhead is empty, the Box hub is clear, and no print is running, with **Use QIDI Box** on or off. The nozzle heats, then the printer waits for you to push the filament into the toolhead until the extruder grips it, and purges it at the chute. **Stop** ends the wait.

### Load alert

When an external spool load is ready for filament, the printer plays a tune on its beeper, with or without a Box. The RGB light breathes amber on the Max 4, Plus 5, and Smart 5. When the filament reaches the toolhead, the printer answers with the tune's second half, the light shows green for a moment, and then the light goes back to how you had it. If you haven't pushed the filament in, the tune plays again after 20 seconds, then every 45 seconds for 5 minutes. The light keeps breathing until the load ends.

Choose the tune, or turn it off, under **Alerts** in Valve Oil UI's [Settings → Printer](valve-oil-ui.md#printer-settings) or on the VO screen's [Settings → Printer](vo-screen.md#printer-settings). **Play** lets you hear it first. Each tune plays its own notes:

| Tune | While waiting | When the filament goes in |
|---|---|---|
| Fanfare (default) | A bugle call up to a held note | A flourish |
| Chime | A three-note doorbell, twice | Three rising notes |
| Cuckoo | A cuckoo clock calling three times | The cuckoo turned around |
| Arcade | Three rising arpeggios | A level-up |
| Robot | Chirps up and down | A beep-boop |
| Waltz | Three bars of oom-pah-pah | Notes falling home |

From the console, `SAVE_VARIABLE VARIABLE=vo_load_alert_tune VALUE='"robot"'` chooses a tune, `VALUE='"off"'` turns it off, and `VO_LOAD_ALERT_TEST TUNE=robot` plays one.

The same tune and light play when a print pauses on its own. See [A print that pauses on its own](print-start.md#a-print-that-pauses-on-its-own).

For one print, choose **External spool** for a filament in Valve Oil UI's print dialog or on the VO screen before starting. Every filament in the file then prints from the external spool, and **Use QIDI Box** is on again after the print ends.

When a print starts with **Use QIDI Box** on, filament at the toolhead, and the Box hub empty, the filament can only be the external spool's, so the Box doesn't try to load a slot:

- A print from Valve Oil's OrcaSlicer G-code that uses one filament prints it from the external spool, and the console says so. **Use QIDI Box** is on again after the print ends.
- A print that uses more than one filament, and every print from Valve Oil's QIDI Studio G-code, pauses before the Box moves. Valve Oil UI and the VO screen ask whether to print every filament from the external spool or cancel. **Resume** from Fluidd or the touchscreen prints from the external spool too.

If filament from a Box slot is still at the hub, for example after a load that failed, print start loads from the Box as usual. Unload that slot first.

### Printing from the external spool by tool number

A print that starts on a tool with no slot on your connected USB Boxes prints from the external spool. With one Box that's T4 and up, and a tool mapped to the external spool counts too. Print start turns **Use QIDI Box** off for that print, as QIDI's touchscreen does when you choose the external spool. A normal print end turns it back on. After a cancelled or failed print, the next print that starts on a Box slot turns it back on, unless you set **Use QIDI Box** yourself in between. A tool change during a print to a tool with no Box slot still fails and pauses the print.

With no Box attached, USB or RS-485, print start turns **Use QIDI Box** off and prints from the external spool. Without this, QIDI's code paused the print with `QDE_004_029`, `Unable to recognize the loaded filament`. It stays off after the print. When you attach a Box, turn **Use QIDI Box** on again on the touchscreen, in Fluidd, or in Valve Oil UI.

## Tool changes outside a print

`T0` through `T15`, also the tool buttons in Fluidd's Tool card, are QIDI's print-time tool change. They cut, unload, and load without heating the nozzle. They now run only while a print is running or paused. Otherwise nothing moves and the console says:

```text
T4 not run: QIDI's tool change runs only during a print. To load a slot, use Load on the QIDI Box card or LOAD_FILAMENT_CONTROL SLOT=<n>.
```

**Load** on the QIDI Box card heats the nozzle for the slot's filament and swaps out whatever is loaded.

## Box heater

Box heater targets go up to 65 °C, the Box's advertised maximum. A higher target from the console, a macro, or a print file heats to 65 °C, and the console says so.

### Drying

Drying is Box heat that turns off after a time. In Valve Oil UI or on the VO screen, set the Box's temperature and pick how long under **Turn off after**. While it heats you can change the temperature, change the time, or clear it so the heat stays on. Every screen shows the time left, Fluidd's Box card included.

- Setting the Box heater to 0 from anywhere stops the time too.
- After a Klipper restart or a power cut, no Box heats until you start it again.
- **Dry** on QIDI's touchscreen app, or `BOX_START_DRYING BOX=1 TEMP=50 TIME=8` in the console (`ENABLE_BOX_DRY BOX=1 TEMP=50 END_TIME=8` on the Max 4's 01.01.06 firmware), starts the same timed heat. QIDI's app shows the heater's temperature but not the time left. `BOX_STOP_DRYING BOX=1` stops it.

The empty slots of a drying Box [turn their spools](#turning-spools-while-the-box-heats) as for any Box heat.

### Printing while a Box dries

A print starts while a Box dries, and a Box can start drying during a print. Neither waits for the other, and the print doesn't pause or slow for the Box.

The print's end, a cancel, and the printer's idle timeout leave a Box heating on a timer alone, so it heats until its time runs out. Heat without a time goes off at the end of a print, except on the Q2, where QIDI's print end, cancel, and idle timeout turn off only the Boxes the print heated.

Each Box's processor temperature shows in Fluidd's temperature card as **Box1 MCU** through **Box4 MCU**. These sensors have no limits, so they never stop a print.

### Box heater switching speed

The Box heater switches on and off 10 times a second. If that makes lights on the same circuit flicker, make it switch faster, as `pwm_cycle_time` does for the bed and chamber heaters. The value is in seconds and applies to every USB Box:

```text
SAVE_VARIABLE VARIABLE=vo_box_heater_pwm_cycle_time VALUE=0.02
FIRMWARE_RESTART
```

Values from `0.01` to `0.1` work, and anything else keeps `0.1`. If you've shortened `pwm_cycle_time` for the bed or chamber, the same value is a good start. To go back, save `0.1` and restart Klipper. RS-485 Boxes aren't changed.

### Turning spools while the Box heats

While a Box's heater has a target, each of its empty slots turns its spool back 25 mm every 5 minutes, one slot at a time, so the spool sits in the heat on a different side. A print doesn't pause or slow for it.

- Only empty slots turn. Put the spool on the rollers without feeding its filament. A slot with filament parked at the hub or loaded to the toolhead never turns.
- Nothing turns while a print is paused, or while the Box loads, unloads, or changes tools.

### Box fans on a warm printer

QIDI runs a USB Box's two fans while the Box heats or a slot motor is on, and while the Box air is above 35 °C. A Box sitting near 35 °C, as on top of a printer with a hot chamber, kept switching its fans on and off. The fans now keep running until the air is 0.5 °C lower.

On a printer whose chamber keeps the Box warm, a higher temperature stops the fans running all print. Both settings apply to every USB Box without a restart:

- `SAVE_VARIABLE VARIABLE=vo_box_fan_threshold VALUE=40` starts the fans above 40 °C. From `35` to `45`. Some filaments soften in a warmer Box with no air moving.
- `SAVE_VARIABLE VARIABLE=vo_box_fan_hysteresis VALUE=1` keeps them running until the air is 1 °C below that. From `0`, QIDI's behaviour, to `2`.

Heating and slot motors still run the fans. RS-485 Boxes are unchanged.

### Box humidity

Each QIDI Box measures its humidity. QIDI calls below 40 % normal, below 60 % high, and anything above that too high.

When a print takes a Box slot, at print start and at each tool change, Valve Oil checks the slot's filament. If it's a type that takes up moisture and its Box is at 40 % or above, the console says so:

```text
Box 1 is at 52 % humidity with Generic PETG (PETG) in 1C, at or above the 40 % warning level. PETG takes up moisture, which can cause stringing, bubbles, and weak parts. The print goes on; dry the filament before printing it again.
```

Fluidd and Valve Oil UI show **Box 1 is too humid for its filament.** until that Box's humidity falls below the warning level or the next print starts. It only warns. The print never waits or stops for it, and Valve Oil never starts drying by itself. To dry the filament, [heat the Box with a time](#drying).

- Filaments that warn: nylon (PA, PA6, PA12, PAHT, PPA, UltraPA), PET and PETG, TPU, TPE, TPEE, PEBA, PVA, BVOH, PC, and PPS, with their `-CF`, `-GF`, and other kinds. PLA, ABS, and ASA don't warn.
- The external spool and tool changes outside a print aren't checked.
- `SAVE_VARIABLE VARIABLE=vo_box_humidity_threshold VALUE=50` warns at 50 % instead. From `10` to `90`.
- `SAVE_VARIABLE VARIABLE=vo_box_humidity_warning VALUE=0` turns the check off, and `VALUE=1` back on.

`VO_BOX_HUMIDITY` shows each Box's humidity and temperature, how long it has been at or above the warning level, whether it heats on a timer, and both settings.

## Load and unload speed

A load pushes filament from the spool to the Box hub, then fast toward the toolhead, then slowly until the toolhead filament sensor trips. An unload has the extruder pull the filament back, then the Box pulls it back to the hub and its parked position.

The installer saves this project's defaults unless you've already saved any of these settings, in which case yours are kept. Change them in the QIDI Box card, or with `VO_BOX_MOTION` in the console. `VO_BOX_MOTION` with no parameters shows the current settings.

**Max 4.** The fast push and the unload to the hub each run in two stages.

| Parameter | What it sets | This project | QIDI | Allowed |
|---|---|---|---|---|
| `HUB_SPEED` | Speed from the spool to the Box hub, in mm/s. All slots only. | QIDI's | 85 | 10–150 |
| `FAST_LENGTH` | How far the fast push goes, in mm | 950 | 930 | 100–2000 |
| `FAST_SPEED_1` | Speed of the first fast stage, in mm/s | 85 | 85 | 10–150 |
| `FAST_SPEED_2` | Speed of the second fast stage, in mm/s | 65 | 65 | 10–150 |
| `APPROACH_SPEED` | Speed for the rest of the way to the toolhead sensor, in mm/s | 25 | 10 | 2–40, below both fast speeds |
| `LOAD_ACCEL` | Load acceleration | QIDI's | 100 | 20–400 |
| `UNLOAD_EXTRUDER_LENGTH` | How far the extruder pulls filament back before the Box takes over, in mm. All slots only. | 55 | 120 | 20–300 |
| `UNLOAD_SPEED_1`, `UNLOAD_SPEED_2` | Speeds of the two stages back to the hub, in mm/s | 65, 85 | 65, 85 | 10–150, must differ |
| `UNLOAD_ACCEL` | Unload acceleration | QIDI's | 100 | 20–400 |
| `PARK_SPEED` | Speed from the hub back to the parked position, in mm/s. All slots only. | QIDI's | 80 | 10–150 |

**Plus 5.** The fast push and the pull back to the hub are each one move, and every setting applies to all slots. QIDI's 720 mm fast push stopped about 125 mm short of the toolhead sensor, so this project pushes 850 mm.

| Parameter | What it sets | This project | QIDI | Allowed |
|---|---|---|---|---|
| `HUB_SPEED` | Speed from the spool to the Box hub, in mm/s | QIDI's | 85 | 10–150 |
| `FAST_LENGTH` | How far the fast push goes before the approach, in mm | 850 | 720 | 100–2000 |
| `FAST_SPEED` | Speed of the fast push, in mm/s | QIDI's | 100 | 10–150 |
| `APPROACH_SPEED` | Speed for the rest of the way to the toolhead sensor, in mm/s | QIDI's | 25 | 2–40 |
| `LOAD_ACCEL` | Acceleration of the fast push | QIDI's | 100 | 20–400 |
| `UNLOAD_EXTRUDER_LENGTH` | How far the extruder pulls filament back before the Box takes over, in mm | QIDI's | 100 | 20–300 |
| `UNLOAD_SPEED` | Speed back to the hub, in mm/s | QIDI's | 100 | 10–150 |
| `UNLOAD_ACCEL` | Acceleration back to the hub | QIDI's | 50 | 20–400 |
| `PARK_SPEED` | Speed from the hub back to the parked position, in mm/s | QIDI's | 80 | 10–150 |

**Smart 5.** The settings are off, and the Box loads and unloads at QIDI's values until a Smart 5 Box load has been measured.

**Q2.** No defaults are saved on the Q2, whose Box loads and unloads at QIDI's values.

```gcode
VO_BOX_MOTION HUB_SPEED=120 PARK_SPEED=120
```

Settings take effect on the next load or unload. The command refuses a combination the Box can't run and says why. If a saved setting is invalid, or a QIDI firmware update changes how the Box moves filament, the Box uses QIDI's motion and the console says why.

- **One setting back to QIDI's:** `PARAM=vendor`, for example `HUB_SPEED=vendor`.
- **Everything back to QIDI's,** including slot settings: `VO_BOX_MOTION RESET=1`. Updates won't reapply this project's defaults after that.

### Per-slot settings

On the Max 4, the fast push, approach, and unload settings can also be set for one slot. For example, to load slot 2 more gently:

```gcode
VO_BOX_MOTION SLOT=2 FAST_SPEED_1=60 FAST_SPEED_2=60 APPROACH_SPEED=8
```

Slots are numbered from 0, so 1A is slot 0 and 2A is slot 4. `SLOT=2 FAST_SPEED_1=global` makes slot 2 follow the all-slots setting again, and `SLOT=2 RESET=1` clears all of slot 2's settings.

### Choosing values

- **`FAST_LENGTH`** is used exactly as set. The fast push stops at the toolhead sensor, so setting it past the sensor brings filament to the toolhead at full speed. On a Max 4, filament reached the sensor 1001–1016 mm into the push, and on a Plus 5 about 845 mm.
- **`UNLOAD_EXTRUDER_LENGTH`** is how far the extruder pulls after its first 30 mm, before the Box takes over. How far the filament needs to clear the sensor varies between printers. If the sensor hasn't cleared by then, the extruder pulls up to 20 mm more before the unload [stops](#filament-caught-at-the-toolhead). If unloads stop that way and the filament comes out freely by hand, raise this setting, or set it back to QIDI's with `VO_BOX_MOTION UNLOAD_EXTRUDER_LENGTH=vendor`.

## Inserting filament

Push filament into a slot's inlet and the slot grabs it at once, 50 mm in, during a print or between prints, and the print never waits for it.

- Between prints, several slots inserted together grab together. With **Detection on insertion** on in the Box settings and no filament at the hub, each slot then runs its filament up to the hub and parks it, one slot at a time, reading its spool tag on the way. If one of them fails, the rest stay grabbed.
- During a print, or with filament at the hub, the slot stays grabbed and its tag isn't read. If 1A is loaded and 1B has filament at its inlet, Valve Oil UI and the VO screen tell you to unload 1A before asking QIDI to read 1B. With just the external spool loaded and the hub clear, you can read 1B without unloading.
- During a print, slots grab and eject one at a time, in the order you inserted or ejected them. Nobody has yet measured whether the Box's power supply holds up with several slot motors running at once, and a Box that resets stops the print.
- While a print is paused, inserting filament works as on QIDI's firmware, so a slot you refill during a runout loads as QIDI's resume expects.
- While the Box is loading, unloading, or changing tools, a grab waits until that's done.

## Eject

QIDI's eject parks the toolhead over the waste chute, homing X and Y first if needed. When the eject only needs the Box to pull filament back, because nothing is fed past the hub or another slot's filament is loaded, the toolhead now stays where it is. Either way the eject turns the hotend and the extruder motor off afterward.

### Ejecting during a print

While a print is printing, a slot the print doesn't use has **Eject** and its filament's pencil on the Box card in [Valve Oil UI](valve-oil-ui.md) and on the VO screen's **Box** tab, so you can swap a spool without pausing. From the console it's `VO_BOX_SLOT_EJECT SLOT=<n>`, with slots counted from 0 (1A is 0, 1D is 3, 2A is 4). The slot pulls its filament back until the inlet sensor clears, then 50 mm more to free it, and the print carries on throughout.

A slot is in use, and can't be ejected this way, when one of the print's tools maps to it, its filament is loaded or at the hub, or the print could switch to it after a runout, through [When a spool runs out](#when-a-spool-runs-out) or its [backups](#choosing-backups). Until the printer has read which tools the file uses, every mapped slot counts as in use.

- A pause, or a Box load, unload, or tool change, holds the eject until it's done, and it then carries on.
- While a print is paused, and between prints, **Eject** runs QIDI's eject as usual.
- If the inlet sensor still sees filament after 3000 mm, the eject stops with `Box slot 1B eject stopped after 3000 mm with filament still at its inlet sensor.` and the slot is marked as failed. Check the filament isn't caught on the spool, then eject it between prints.

## Cutting the filament

`VO_CUT_FILAMENT`, and **Cut** on the QIDI Box card, cuts the filament at the toolhead without heating the nozzle, for example to free Box filament caught in the hub. It homes X and Y first if needed, then runs the same cutter moves as a filament change. The piece below the cut stays in the hotend until the next load pushes it out.

- The nozzle heater isn't changed. During the cut, the extruder may pull back with the nozzle cold but not push forward.
- It's refused while a print is running or paused, or while the Box is busy, including while a failed Box step waits for `FLOW_RETRY` or `FLOW_STOP`.

Every other cut, by hand, while paused, or in a filament change, also moves the toolhead off the cutter even if the cut stops with an error. If the toolhead is already stuck, see [The toolhead is stuck in the filament cutter](troubleshooting.md#the-toolhead-is-stuck-in-the-filament-cutter).

### Unloading and ejecting cold

QIDI's Box unload and eject, and its external spool unload, first heat the nozzle to the top of the filament's range, 280 °C for some ASA. Between prints, Valve Oil runs the same steps without heating, from the touchscreen, Valve Oil UI, Fluidd, or the console:

```gcode
UNLOAD_FILAMENT_CONTROL SLOT=1
EJECT_FILAMENT_CONTROL SLOT=1
UNLOAD_FILAMENT_CONTROL SLOT=16
```

Slot 16 is the external spool. An unload always takes out the filament at the toolhead. When a Box slot's filament is there, unloading slot 16 or any other slot unloads that Box slot and says so in the console. On every printer the touchscreen's **Unload** runs `UNLOAD_FILAMENT_CONTROL SLOT=16`, so it unloads the external spool or the Box slot loaded, cold between prints, and leaves the toolhead at the waste chute. On the Smart 5, a load, unload, or eject that finishes at the chute between prints then brings the toolhead straight forward to Y 169, clear of the rear window. The external spool can't be ejected, since it isn't in the Box, so `EJECT_FILAMENT_CONTROL SLOT=16` is refused. On the Q2 the touchscreen's load homes only X and Y. You can unload while a finished print cools on the bed. QIDI's loads and unloads home only X and Y, never Z, so the nozzle doesn't come down onto the part.

Between prints, an unload or eject, and a load that cuts first, lowers the bed before the toolhead moves, so a nozzle left down on the bed or a part doesn't drag across it. With Z homed and the nozzle less than 10 mm above the bed, the bed drops to 10 mm. If Z isn't homed, as after a failed print start, the bed moves 10 mm down from wherever it is, and Z stays unhomed.

`COLD=1` asks for a cold unload and says why when it can't be one. `COLD=0` heats the nozzle as QIDI does. **Unload** and **Eject** on the QIDI Box card, and the external spool's **Unload**, send `COLD=1` unless a print is paused. With no heat there's no ooze, so QIDI's wait and nozzle wipe at the end of a Box unload are skipped. The toolhead also goes straight to the cutter instead of stopping at the waste chute first.

- While a print is running or paused, unloads heat as QIDI's do.
- If a cold unload keeps failing, for example because the cut didn't go all the way through, **Stop** it, then unload from the console with `COLD=0`.

## Nozzle wipes after loads and unloads

After a load's purge, and after an unload that heated the nozzle, QIDI's Box code turns the nozzle off and wipes it at the waste chute. The part fan now runs at full speed from the first wipe until the load, unload, or tool change finishes, so the ooze cools and breaks off on the wiper. Between prints it keeps running until the nozzle is below 170 °C. Then it goes back to the speed it had before the load, unload, or tool change started, off unless you had it on, and during a print to the print's own speed. Nothing waits for it, and heating the nozzle or starting a print puts the fan back at once.

## Moving a slot by hand

`VO_BOX_SLOT_JOG` moves a slot's filament toward the toolhead or back toward the spool, for example to back filament off the hub or work a tangle loose:

```gcode
VO_BOX_SLOT_JOG SLOT=1 DISTANCE=-10
```

The QIDI Box card in Fluidd has **In** and **Out** buttons that jog the selected slot 10 mm.

`DISTANCE` is in mm, positive toward the toolhead, up to 1500 either way. `SPEED` is optional, 20 mm/s by default, up to 100. Slots are numbered from 0, so 1B is slot 1.

- The slot moves whatever its sensors read. The extruder doesn't turn, so jogging filament that's in the extruder pushes or pulls against its gears.
- A jog is refused while printing or while the Box is moving filament. It works while a print is paused and while a failed Box step waits, for example to free filament after [an unload stops](#filament-caught-at-the-toolhead).
- Jogging out past the slot's inlet sensor takes the filament out of the feeder, and jogging in won't grab it again. Push it back into the inlet by hand and the Box loads it as newly inserted filament.

## Setting a slot's filament

Select a slot on the Box card in [Valve Oil UI](valve-oil-ui.md) and use the pencil beside its filament. Nothing changes on the printer until you press **Save**.

- **Material** lists families, such as PLA, PETG, and PA. A family with several types shows them under it. PLA-CF and PLA Aero are under PLA, every nylon (PA6, PA12, PAHT, UltraPA) is under PA, and each support filament is under the material it supports.
- **Brand** lists every brand making that type, Generic first. If you change the type and the brand doesn't make it, the brand becomes Generic, or QIDI when Generic doesn't make it either.
- **Same as** gives the slot another slot's filament and color in one click, from any slot holding filament or the external spool. Use it for the slot a spool should run out into, since [Same type and color](#when-a-spool-runs-out) looks for the same filament type and color.
- **In use** shows the colors already in the slots, each once with the slots holding it, before the palette.
- A color you pick with **+**, or one a spool tag set, shows its hex code. A slot keeps its color until you pick another, even one the palette no longer has.

<a id="editing-qidis-filament-list"></a>

## The filament library

Valve Oil keeps its own filament library on the printer. Every filament list you pick from uses it: the Box and external spool pickers in Valve Oil UI and on the VO screen, QIDI's touchscreen, Fluidd's QIDI Box card, and spool tags. QIDI firmware updates don't change it.

Edit it on Valve Oil UI's **Filaments** page, with or without a Box. Each filament has its brand, name, type, nozzle temperatures, Box heating limit, Box drying temperature and time, bed drying temperature and time, chamber temperature, and whether it's a support material.

- **Valve Oil's filaments** are QIDI's list plus the [spool brands' filaments](#anycubic-elegoo-bambu-lab-and-creality-filaments). A Valve Oil update can change them, adding QIDI's changes in each QIDI firmware Valve Oil brings your printer to.
- **Edited** filaments are Valve Oil's filaments you changed. Updates keep your values. The page shows each value that differs from Valve Oil's, says when Valve Oil's has changed since you edited it, and has **Reset** to go back to Valve Oil's.
- **Your own** filaments are the ones you add. Updates never change them. A new filament gets an ID starting `QFJ`, `QFK`, or `QFM`, which Valve Oil's filaments never use.
- A filament Valve Oil no longer ships stays while a Box slot or the external spool uses it.
- The page won't delete a filament a Box slot or the external spool uses, and names the slot.

QIDI's touchscreen restarts to show a change once no print is running. Klipper and the VO screen pick it up straight away.

### Moving to the library

The first install with the library brings over what you had in QIDI's filament files. That means the filaments you added, the ones you edited, and any Valve Oil had taken out because the nozzle can't reach them. Every Box slot and the external spool keep their filament. QIDI's files then go back to how QIDI ships them, and a copy of them as they were goes into the install's [backup](troubleshooting.md#restore-a-backup). The **Filaments** page says how many filaments were brought over and lists any it couldn't, with the reason, until you dismiss it.

A firmware update before this release replaced QIDI's files and removed what you had added. Those filaments can't be brought back, so add them again on the **Filaments** page.

If you go back to an earlier Valve Oil release, it uses QIDI's list again. A slot set to one of your own filaments then loads at QIDI PLA Basic temperatures and warns that it isn't in the list. Updating again brings the library back as you left it.

When you uninstall, the filaments your Box slots and external spool use are added to QIDI's filament list, so QIDI's firmware still knows them. The library stays on the printer for a later install.

### Filaments the nozzle can't reach

The pickers and spool tags leave out filaments whose maximum nozzle temperature is above the printer's nozzle limit, the `max_temp` of its `[extruder]`, since loading one would stop with an error. On the Smart 5, at 315 °C, that's QIDI's PAHT-CF, PAHT-GF, UltraPA-CF25, PET-CF, PET-GF, PPS-CF, and PPS-GF, and 7 of the spool brands' filaments. The Max 4 and Plus 5 lose none. The **Filaments** page still lists them, marked as beyond the nozzle.

## Spool tags

With the [Valve Oil Box firmware](firmware.md#qidi-box-firmware), which the installer puts on every USB Box, the Box reads **Anycubic**, **Elegoo**, **Bambu Lab**, **Creality**, **TigerTag**, **OpenTag3D**, and **OpenSpool** spool tags as well as QIDI's. They read as QIDI spools do, when you insert filament or with **Read RFID** on the touchscreen. Boxes on QIDI's firmware read only QIDI tags.

- A tag sets the slot to that brand's filament in QIDI's list, such as **Anycubic PLA High Speed**, **Elegoo Rapid PLA+**, **Bambu PLA Basic**, or **Creality Hyper PLA**. If the list has no such filament, the slot gets the brand's plain filament of that type, then Generic's, then QIDI's. A two-color Bambu Lab spool sets both colors. TigerTag, OpenTag3D, and OpenSpool tags name their brand, so a TigerTag spool from Polymaker sets the Polymaker filament. An OpenSpool tag with no brand sets Generic's filament of its type. A filament you added yourself with the same name is used instead of this project's.
- Creality, TigerTag, OpenTag3D, and OpenSpool support follows their published formats and hasn't been tried on real spools yet. If one doesn't read, [send a report](#spools-that-dont-read).
- Tags the Box can't read, such as OpenPrintTag, leave the slot's filament as it was.
- Each reader serves two slots, 1A with 1B and 1C with 1D. A spool may need a full turn before it reads.
- With [Spoolman](spoolman.md#spools-with-tags), a tag also brings its spool to the slot.
- The external spool's tag can be read on a [USB tag reader](usb-tag-reader.md).

<a id="anycubic-elegoo-and-bambu-lab-filaments"></a>

### Anycubic, Elegoo, Bambu Lab, and Creality filaments

The [filament library](#the-filament-library) has 30 Anycubic, 32 Elegoo, 49 Bambu Lab, and 34 Creality filaments, so you can pick them with or without tags. Their names and nozzle temperatures come from the vendors' slicer profiles, and their Box and drying settings from QIDI's filament of the same type. The touchscreen offers them for a print by their type, so an Anycubic PLA+ slot can print a PLA file (see [Touchscreen greying out filament of the right type](fixes.md#touchscreen-greying-out-filament-of-the-right-type)).

Bambu Lab's are listed under QIDI's **Bambu** vendor. Their IDs start with `QFX` (Anycubic), `QFY` (Elegoo), `QFZ` (Bambu Lab), and `QFW` (Creality).

The library also has Polymaker ASA under QIDI's own ID for it, `QFL23`, which QIDI's own list leaves out. Without it, a slot holding it would show as Unknown.

When a Box slot or the external spool holds a filament whose ID isn't in the printer's list, a printer warning names the slot and the ID. Choose the slot's filament again to clear it.

### Writing spool tags

With the Valve Oil Box firmware, you can write a filament to a spool's RFID tag, so the Box sets the slot from it like a QIDI spool. Use it for spools with no tag, blank tags you stick on yourself, or an empty QIDI spool's tag. MIFARE Classic 1K, NTAG213, NTAG215, and NTAG216 work.

On the Box card in [Valve Oil UI](valve-oil-ui.md), or the QIDI Box card in Fluidd, select the slot and use **Write spool tag** beside the pencil. Pick the filament, the tag format, and up to four colors. On the [VO screen](vo-screen.md), use **Write tag** on the slot's filament page and pick the format.

- **QIDI** works on every tag above and holds the exact filament you picked.
- **OpenSpool** needs an NTAG215 or NTAG216. It holds the filament's brand, type, colors, and nozzle range, so printers and apps that read [OpenSpool](https://openspool.io) read it too. The Box reads it back as the same filament. A filament you added whose name doesn't start with its brand may read as another one, and the write says which.

The next write starts on the format you used last, in Valve Oil UI and on the VO screen.

- **Spool on an empty slot's rollers, filament not fed:** the Box turns the spool backward until its tag passes the reader, at most about one and a half turns.
- **Filament fed from the slot:** turn the spool slowly backward by hand for up to a minute.

The tag has to be on the side of the spool facing the reader, so turn the spool over if it isn't. Any filament in the printer's list can be written, including ones you added.

Only blank tags, tags in QIDI's layout (QIDI's spools, and tags other apps wrote for QIDI), OpenSpool tags, and tags Valve Oil wrote are written. Tags holding other brands' data, Bambu Lab tags, and locked tags are left alone, and the dialog says why. A parked spool on the same reader is never written.

The commands behind it, for macros:

```gcode
VO_BOX_RFID_WRITE SLOT=2
VO_BOX_RFID_WRITE SLOT=2 FILAMENT=QFY08 COLORS=E5484D
VO_BOX_RFID_WRITE SLOT=2 FORMAT=OPENSPOOL
```

Without `FILAMENT=` and `COLORS=` it writes the slot's saved filament and color. `FORMAT=OPENSPOOL` writes an OpenSpool tag instead of QIDI's layout. `NAME=0` leaves the name off, and `SECONDS=` (5 to 300, default 60) sets how long it waits when you turn the spool by hand. `VO_BOX_RFID_TEST SLOT= ACTION=SCAN` lists every tag a slot's reader sees, for diagnosing.

### Spools that don't read

When the Box reads a tag it doesn't recognize, Klipper saves it as `vo_rfid_<reason>_<reader>_<time>.json` in its log folder (Fluidd: **Logs**). To read a tag on purpose, put the spool in a slot without feeding its filament and run:

```gcode
VO_BOX_RFID_REPORT SLOT=7
```

Slots are numbered from 0, so 2D is slot 7. Turn the spool slowly by hand until it reports, within 60 seconds (`SECONDS=` up to 300). Attach the saved `vo_rfid_report_<slot>_<time>.json` to a [feature request](https://github.com/thelegendtubaguy/valve-oil/issues/new?template=feature-request.yml) to get that brand supported. Reports never include the tag's serial number.

## Filaments missing from QIDI's list

If a Box slot or the external spool has a saved filament that isn't in QIDI's list, such as `None`, QIDI's load shut Klipper down with `Internal error on command:"LOAD_FILAMENT_CONTROL"`. The load now uses QIDI PLA Basic temperatures and the console names the saved filament. Choose the slot's filament again to clear it.

Setting the external spool to a filament that isn't in QIDI's list is refused with `External spool filament not changed`.

## Stuck Box loads

If a slot's filament sits at the Box hub but no slot is recorded as loaded, QIDI's load stops with `无法识别到已进料耗材` ("can't identify the loaded filament") and `Step BOX_UNLOAD failed. Pausing flow.` on every retry. This can happen when a Box disconnects while it feeds new filament to the hub.

The printer now remembers which slot fed the hub. When it can tell, the load unloads that slot and carries on. Otherwise the console lists the slots with filament. Follow the filament from the hub back to its slot, then save that slot and continue:

```gcode
SAVE_VARIABLE VARIABLE=last_load_slot VALUE='"slot1"'
FLOW_RETRY
```

Slots are numbered from 0, so `slot0` is 1A, `slot1` is 1B, and `slot4` is 2A. Include the `vo_box_loaded_slot` lines from `klippy.log` when [reporting a problem](troubleshooting.md#reporting-a-problem).

## Failed Box loads and unloads

When a step of a Box load, unload, or eject fails, QIDI pauses it with a line such as `Step BOX_LOAD failed. Pausing flow.`, usually after an error such as `Code:QDE_004_006; Message:Extruder loading failure.` The nozzle stays hot. The touchscreen offers no way out, but the QIDI Box card in Fluidd does, and so does the console:

- **`FLOW_RETRY`** heats the nozzle again and repeats the failed step.
- **`FLOW_STOP`** ends the paused flow. With no print running or paused, it also turns the nozzle off.

With QIDI's code, `FLOW_STOP` never finished and only a Klipper restart got the printer back. It now finishes straight away. A step that ends with an error, such as `Communication timeout during homing` from a Box motor, is now paused like a failed step, so Retry and Stop work. A load, unload, or eject outside a print also switches to absolute positioning first, which stops `Move out of range` failures after something left relative positioning on.

### Failed load at print start

When the Box doesn't load the first filament, the print pauses right away with the nozzle off. Free the filament, then **Resume** to load it again and carry on with print start, or cancel the print. When the Box stops print start with filament at the toolhead, such as after `QDE_004_024`, fix what its error says before you resume. For `QDE_004_024`, check that the filament entered the extruder.

### Failed tool changes during a print

When a step of a filament change during a print fails, the print pauses, and **Resume** finishes the change and carries on. A step that ended with an error, such as `Error during homing b_endstop: Communication timeout during homing`, used to cancel the print. It now pauses it too, and the console says which step failed and why. Only a Klipper shutdown, such as a lost Box connection, still ends the print.

### Filament caught at the toolhead

An unload pulls the filament back with the extruder until the toolhead filament sensor clears. While the sensor still detected filament, QIDI kept pulling, shaking, and retrying for more than 400 mm and about a minute and a half, grinding the filament, before `Code:QDE_004_008; Message:Extruder unloading failure.`

The unload now stops once the extruder has pulled 20 mm past the pull-back without the sensor clearing, and the console says so, for example `Box unload of 1D stopped: the toolhead filament sensor still detects filament after the extruder pulled it back 105 mm, ...`. Something is holding the filament, at the toolhead (a cutter blade that hasn't sprung back, a swollen cut end) or in the Box (a slot feeder that won't turn). Free it, then:

- During a print, **Resume** tries the tool change again.
- Otherwise, **Retry** (`FLOW_RETRY`) repeats the unload, or **Stop** (`FLOW_STOP`) ends it.

The slot can be [jogged](#moving-a-slot-by-hand) meanwhile, for example `VO_BOX_SLOT_JOG SLOT=2 DISTANCE=-20` to pull 1C back, or **Out** on the Box card.

When Klipper didn't move the extruder at all, the message says so instead, and names the [cancelled part](#filament-changes-inside-a-cancelled-part) when that's why. Include the `vo_box_flow_recovery` lines from `klippy.log` when you report an unload that stopped.

### Filament changes inside a cancelled part

Klipper drops every move while a print is inside a part you've cancelled. OrcaSlicer marks where a part ends only when the next part starts, so a filament change right after a cancelled part ran without the toolhead or extruder. There was no cut, pull-back, or purge, and the unload stopped as if filament were [caught at the toolhead](#filament-caught-at-the-toolhead).

Moves now go through during a filament change and while the print is paused. The cancelled part's own lines are still skipped. This works with any slicer and with files already sliced.

### A slot that runs out during a tool change

When the loaded slot runs out and the print then changes tool, the printer pushes the rest of the filament out at the waste chute, then a bug in QIDI's Box code stops the tool change with `'BoxExtruderStepper' object has no attribute 'loaded_stepper'`. The print is paused, and the console says which slot ran out, for example `T3 paused the print: 1C ran out of filament. ...`. The slot's tools move to the slot its [backups](#choosing-backups) or [When a spool runs out](#when-a-spool-runs-out) pick, and the console names it. **Resume** loads the new tool's slot and carries on. With nothing picked, put filament in the slot that ran out before the print needs it again.

### Filament stopped between the hub and the toolhead

A load that gets filament to the Box hub but not to the toolhead, for example because the tube is longer than `FAST_LENGTH` allows for, leaves it in the tube. QIDI's Unload then did nothing but report success, and its Eject heated the nozzle first.

With no print running or paused, **Unload** and **Eject** of that slot now pull its filament back out of the hub without heating the nozzle:

- **Unload** parks the filament in the Box, ready to load again.
- **Eject** pulls it out of the slot's feeder.

If the printer can't tell which slot's filament is at the hub, nothing moves and the console says why.

### Unloading the external spool with a Box attached

With a Box attached, the external spool's **Unload**, in Fluidd's and Valve Oil UI's Box cards, is there while the toolhead sensor detects filament, the hub sensor detects none, and no print is running or paused. It cuts the filament and pulls it out of the extruder, as the touchscreen's external spool unload does, without heating the nozzle between prints. See [Unloading and ejecting cold](#unloading-and-ejecting-cold).

When the external spool was fed by hand after a Box load, QIDI's unload did nothing and said `传感器状态错误，请先清理耗材。` ("sensor state error, clear the filament first"). The unload now records the external spool as loaded first. This needs a USB Box.

## Resuming a paused print

Pausing turns the nozzle off. With the Box, **Resume** now moves the toolhead to the waste chute and heats the nozzle back up before QIDI's resume reloads the filament. QIDI's resume cut first, so after a long pause it stopped with `Extrude below minimum temp`.

If you load another Box slot from the Box card while a print is paused, the tool prints from that slot for the rest of the print, and **Resume** carries on from it. QIDI's resume used to unload it and load the tool's old slot again.

## When a slot runs out during a print

When a slot runs out and the print doesn't [carry on by itself](#when-a-spool-runs-out), it pauses. The print card on Valve Oil UI's Home and the VO screen then say which slot ran out and list the Box slots it can continue from, each with its material, and the external spool. Pick one to continue the print from it. For a Box slot, the printer heats the nozzle at the waste chute, loads that slot, purges, and carries on. The tool uses that slot for the rest of the print, so later tool changes load it too.

The list holds the loaded slots of the same material as the one that ran out, in any color. Material means the base material, whatever the finish or filler: PLA Matte, PLA Silk, PLA-CF, PLA+, and Support For PLA are all PLA, PET and PETG are one material, and so are all nylons (PA, PA6, PA12, UltraPA, PAHT). The slot **When a spool runs out** would pick comes first, marked **Suggested**. The nozzle stays at the print's temperatures, which is why another material isn't offered. If the slot that ran out has no filament set, every loaded slot is listed, so check its material before picking it.

To carry on from the slot that ran out, put a new spool in it. It then shows in the list as **New spool** on the VO screen. **Try 1D again** (for slot 1D) does the same as **Resume** in Valve Oil UI. Both show only while 1D has filament at its inlet that isn't already listed as **New spool**, since only then can they help.

The VO screen shows up to four Box slots per page. Use the arrows to see the rest. **Suggested** marks a match, not a selection. Tapping a slot or the external spool starts the request. The screen shows the chosen spool straight away, then the step the printer reports. If the printer doesn't confirm the request within two minutes, the choices come back with a warning. Check the print status before trying again. The screen won't resend it.

To carry on from the external spool, its tube and the Box's have to meet before the toolhead, as with a Y splitter. **Use QIDI Box** turns off for the rest of the print, the nozzle heats, and the printer waits, with the [load alert](#load-alert), for you to push the external spool's filament into the toolhead. Once it's in, the print resumes. **Use QIDI Box** is on again after the print ends.

If the slot doesn't load, the print stays paused, the tool keeps the slot it had, and the card shows QIDI's reason, such as `QDE_004_006`. See [Failed Box loads and unloads](#failed-box-loads-and-unloads), then pick a slot again.

From the console, `VO_RUNOUT_CONTINUE SLOT=<n>` does the same, with slots counted from 0 (1A is 0, 1D is 3, 2A is 4) and the external spool as 16. It's refused unless the print is paused because a spool ran out and the slot is in the list.

### Choosing backups

Between prints, select a loaded slot in **QIDI Box** in Valve Oil UI or on the VO screen and open **Backups**. Add one or more loaded slots, drag them into order and tap **Save**. On the VO screen, swipe a row to scroll or drag its handle on the left to change the order. Pick the same filament type. Generic PETG can continue with Elegoo PETG, even in a different color. The color changes wherever the print switches spools.

For example, set 1D first and 1B second for 1A. When 1A runs out, the printer loads 1D. If 1D runs out too, it loads 1B. It skips slots that are empty or no longer match. If no backup remains or a load fails, the print stays paused for you to choose what to do. If you pick a slot from the order, the order carries on after it. If you pick one that isn't in the order, the print pauses again when that slot runs out.

The printer keeps the order for that slot across prints. It comes before [When a spool runs out](#when-a-spool-runs-out), even set to **Pause**. Remove all the backups and save to go back to that setting.

### When a spool runs out

**When a spool runs out**, in Valve Oil UI's [Settings → Printer](valve-oil-ui.md#printer-settings) and the VO screen's [Settings → Printer](vo-screen.md#printer-settings), decides what a print does when a Box slot with no [backups](#choosing-backups) runs out:

- **Pause** pauses the print for you to pick a slot.
- **Same type** carries on from another loaded slot of the same filament type, in any color. Fill the Box with spools of one type in whatever colors you have, and the print uses them one after another.
- **Same type and color** carries on only from a loaded slot of the same filament type and color.

Same type means PLA for PLA, whatever the filament's name or brand. PLA-CF, PLA+, and support filaments aren't PLA here, though you can still pick them from the list yourself. A slot holding the same filament and color comes first, then the slots in order. It never picks the external spool. Set it from the console with `SAVE_VARIABLE VARIABLE=vo_box_runout VALUE='"type"'`, or `"pause"` or `"type_color"`.

When the Box sees the end of a spool, the print carries on with the filament still in the tube. Once the toolhead sensor no longer sees filament, the print pauses, loads the slot it picked at the waste chute, and carries on, with no pause alert. With the toolhead filament sensor turned off, nothing pauses and the print carries on without filament. If the print changes tool before the toolhead runs out, see [A slot that runs out during a tool change](#a-slot-that-runs-out-during-a-tool-change).

The print pauses and calls you, with the list of slots, when:

- The setting is **Pause** and the slot has no backups.
- The slot that ran out has no filament set.
- No other loaded slot holds the same filament type, or the same type and color.
- The slot it picked doesn't load. It tries one slot per runout. The card shows why, and you can pick another.

### When the external spool runs out

When the external spool runs out during a print, the print pauses. Load the external spool, then resume. With a Box attached, Valve Oil UI and the VO screen also list the Box slots holding the external spool's material, or every loaded slot if the external spool has no filament set. Picking one turns **Use QIDI Box** on for the rest of the print and loads the slot through the Box hub, so its tube has to reach the toolhead, as with a Y splitter. **Use QIDI Box** is off again after the print ends.

### When a spool is tangled

When a spool won't turn, because its filament is wrapped or something caught the spool, the Box can't feed it. QIDI's firmware then pauses the print with `QDE_004_013`, with the filament still loaded. Valve Oil treats this like a runout of that slot, and the print card says the Box couldn't feed it:

- With [backups](#choosing-backups) or **When a spool runs out** set to carry on, the printer unloads the tangled slot, loads the next one, and carries on by itself.
- Otherwise, the print card lists the slots it can continue from, as after a runout. The external spool isn't listed, since the tangled filament is still in the toolhead.
- Continuing unloads the tangled slot first. If its filament doesn't come out of the toolhead and the hub, the print stays paused, the card says why, and nothing else loads. Free the filament, then pick a slot again.

The slot is marked **Tangled** on the Box card and the VO screen. A Tangled slot isn't loaded, listed, or picked as a backup, and still ejects. Once its spool turns freely, press **Clear Tangled**, or run `VO_BOX_TANGLE_CLEAR SLOT=<n>`. To carry on from the same spool instead, free its filament during the pause and press **Resume**. That clears the mark too.

## Runouts during Box loads and unloads

A runout during a Box unload inside a resume or the print-start load used to be handled minutes later, once new filament was loaded. The print paused for nothing, or an idle printer homed and reported `Auto reload failed`. The runout is now handled only if the toolhead sensor still reports no filament and the print is still running.

## Connecting, disconnecting, and moving Boxes

On the Q2, connect or disconnect a Box only with the printer off, as QIDI's label says.

QIDI's touchscreen app restarted Klipper whenever the USB Boxes it found changed, including a Box board briefly resetting. It could restart several times in a row, turn the heaters off, and restart during a print. It numbered Boxes by USB port, so a Box moved to another port took another Box's slots.

With Valve Oil:

- **A Box keeps its number,** and so its slots and tool mapping, on any USB port.
- **`box.cfg` changes only when the Boxes do.** Boxes dropping off USB and coming back leave it as it is.
- **A new Box** gets the lowest free number. While a Box is disconnected, the Boxes after it move up, and they get their numbers back when it returns.
- **Klipper restarts only while the printer is idle,** and the heaters are never turned off for it. Otherwise a printer warning says `A USB Box was connected or disconnected.`, and Klipper restarts once the printer is idle.

This applies to the touchscreen apps of Max 4 firmware `01.01.07.01` and `01.01.07.02`, Plus 5 firmware `01.01.02.01` and `01.01.02.02`, Smart 5 firmware `01.01.02.01`, and Q2 firmware `01.01.03.04`, with QIDI's app or the VO screen on the touchscreen. On the Q2, `box.cfg` is written in the layout the Q2's app writes, with the buffer's pin in `[box_extras]`. A `box.cfg` you've edited out of QIDI's layout is left as it is. RS-485 Boxes aren't affected.

## Box disconnects

See [Fixes](fixes.md#qidi-box-disconnects) for what this project changes, and [Troubleshooting](troubleshooting.md#box-link-monitor) to record why a Box drops.

## RS-485 Boxes

Max 4 firmware `01.01.07.01` and later, Plus 5 and Smart 5 firmware `01.01.02.01` and later, and Q2 firmware `01.01.03.04` support Boxes, buffers, and filament racks that connect over RS-485 through a USB adapter. This project hasn't been tested with RS-485 hardware yet, so it watches for it, on the Q2 too:

- **If you have RS-485 hardware,** the console asks you to open a [GitHub issue](https://github.com/thelegendtubaguy/valve-oil/issues) once per Klipper start. Attach `vo_box485_report.json` and `vo_box485.log` from the `logs` folder in Fluidd. Chip ids and USB serial numbers are replaced with codes that can't be traced back to your hardware. Nothing about how the hardware works is changed.
- **To write the report yourself,** run `VO_RS_BOX_REPORT`.
- **Without RS-485 hardware,** nothing is written. QIDI's `Can not find 485 device` log line is normal with USB Boxes. A newly connected adapter can take up to 30 seconds to be found.

> [!WARNING]
> Don't put a USB Box's id from `box.cfg` into `[box485] serial_port` in `printer.cfg`. It stops the `Can not find 485 device` lines, but QIDI's RS-485 code then takes that Box's connection and the Box drops. Set `serial_port` back to `/dev/serial/by-id/usb-1a86_USB_Serial-if00-port0`.
