# Fixes for QIDI bugs

[← Back to the README](../README.md)

These are installed whether or not you choose the optional OS optimizations, and uninstall puts QIDI's original behavior back.

## The real error instead of `MCU shutdown`

When Klipper stopped on an error, such as a heater or fan fault or a lost Box connection, QIDI's print status module could crash Klipper during the shutdown, so the screen, Fluidd, and slicers showed only `MCU shutdown`. Now the original reason stays on screen. `FIRMWARE_RESTART` recovers as usual.

## QIDI Box disconnects

Boxes dropped with `Lost communication with MCU 'mcu_boxN'`, most often at print start or end with the Box heater on. Klipper was too busy to keep the Box heater checked in, and QIDI's Box firmware restarts the Box instead of reporting that. Valve Oil gives each Box heater QIDI's 5-second limit with either Klipper and has it check in every second, takes the slow work out of print start and end, makes `SAVE_VARIABLE` skip saves that change nothing, and stops reading Box heater sensors after a shutdown. A power cut during a save can no longer leave `saved_variables.cfg` empty or half written.

For a Box that still drops, the [Valve Oil Box firmware](firmware.md#qidi-box-firmware) keeps it connected so Klipper shows why, keeps it running when a spool tag reader stops answering, keeps its filament feeding from filling its move queue, and the [Box link monitor](troubleshooting.md#box-link-monitor) records what happened.

## Klipper slowing down during long Box prints

Every QIDI Box load left timers behind in Klipper, so it got busier with each filament change. After about 400 changes a Box motor move could fail with `Communication timeout during homing`, which cancelled the print. Those timers are now removed, and a filament change that fails that way [pauses the print](qidi-box.md#failed-tool-changes-during-a-print) instead.

Klipper also does much less work per move, per macro, and per status update, so Box motor moves keep more headroom. QIDI's Box modules no longer rewrite `saved_variables.cfg` when nothing changed, and long non-printing moves such as the end-of-print bed drop no longer hold Klipper up.

Klipper watches how busy it is. If it stays busy, the console says so, at most once an hour. If a homing or probing move times out, including the load cell's `WEIGHT sensor error`, the console says which board timed out and whether the board, the connection, or the printer's CPU looks at fault.

In Fluidd, the **System Utilization** card on the System page charts **Klipper Main Thread** under Klipper Load, and **Klipper Timers**. The timer count stays around 60.

When reporting a slip, a stall, or a homing timeout, include the `vo_klipper_health` lines from `klippy.log`. With [Valve Oil's Klipper](klipper.md), they also say what held Klipper up.

## Klipper sharing the CPU with the touchscreen

QIDI runs Klipper, Moonraker, and the touchscreen app at the same priority, so a busy touchscreen or Moonraker could delay Klipper. Klipper now gets the CPU first, then Moonraker, then the touchscreen app. Each service also starts on the CPUs QIDI meant for it and stays there, instead of QIDI's script moving them back every 35 seconds.

Klipper has CPUs 1 and 2 to itself. The hourly update check runs on the other two at low priority, and the storage, Wi-Fi, and network interrupts stay there too. On the Smart 5 the mainboard's serial port interrupt goes to CPU 1, beside the toolhead's on CPU 2, instead of sharing CPU 0 with the touchscreen and the camera. A timelapse video and the reading of an uploaded file's details run below Moonraker's priority, so Fluidd, Valve Oil UI, and the VO screen keep answering while they run.

## Klipper freezing when memory runs low

When another program takes most of the printer's memory, Linux makes room by swapping out the memory of programs that aren't using it right then, Klipper included. Klipper then has to wait for its memory to come back, and when every Klipper thread waits for seconds, the motors run out of steps. On a Max 4 that slipped X and Y during a print. Klipper's memory now stays in RAM, and when memory runs out completely, Linux stops another program before Klipper. Other programs get the [zram swap](install.md#zram-swap) instead.

`klippy.log` says at each Klipper start whether its memory is locked, in a line starting `vo_klipper_health: memory`. Include it when you report a slip or a freeze.

## The camera using CPU with nobody watching

QIDI's camera service captures every frame the camera sends, 10 to 15 a second, whether or not anyone is watching. Capturing alone took 10 to 17% of a CPU core on the Max 4 and Smart 5, more than Moonraker uses. Valve Oil has the camera capture about one frame a second while nobody streams it, which brings that down to about 2%. A stream in Fluidd, Valve Oil UI, or a phone app gets every frame again within a tenth of a second, and so does a print with a timelapse, so its frames show the printer as it is. Snapshots taken outside a timelapse print, such as Obico's, can be up to a second old.

## Moonraker freezing and MQTT errors from QIDI's cloud

<a id="moonraker-freezing-while-it-connects-to-qidis-cloud"></a><a id="not-authorized-from-qidis-cloud-after-the-printer-starts"></a><a id="mqtt-errors-after-turning-lan-only-mode-on"></a>QIDI's Moonraker kept its own connection open to QIDI's cloud, and it went wrong in several ways. While it waited for QIDI's server to answer, Moonraker stopped for up to 60 seconds at a time, so Fluidd and the touchscreen got no answers, and at power-on the touchscreen could show **Printer service failed to start** (`QDC_400_005_015_001`) while Klipper was running normally. At power-on it connected before the touchscreen app had started and was refused, so Fluidd showed **Moonraker has failed plugins** with `mqtt` and `MQTT Connection Failed: Not authorized`. With a slicer connected first, it couldn't read the printer's QIDI account at all. On a printer with no QIDI account it kept retrying after LAN only mode was turned on, and the touchscreen kept an MQTT error until Moonraker restarted.

Valve Oil [keeps the printer off QIDI's servers](settings.md#qidis-cloud), and Moonraker runs [its own MQTT](settings.md#mqtt-and-home-assistant) in place of QIDI's, which connects only to a broker you set up. None of this happens.

## Moonraker not starting after a restart

QIDI's Moonraker checks at startup that the touchscreen app and Klipper answer over D-Bus, with no time limit. When one didn't answer, Moonraker waited until the printer was switched off and on. Fluidd and the touchscreen couldn't reach the printer, and an update stopped with `Moonraker did not answer after its restart.` Each check now gives up after 5 seconds and Moonraker starts anyway.

## Moonraker stalling on a large G-code folder

With a large G-code library or a USB drive in the printer, every file list request made Moonraker re-read the whole folder, and the requests came back to back. Moonraker stopped answering for up to 35 seconds at a time. The touchscreen showed every temperature as 220 °C and restarted, Fluidd and Valve Oil UI timed out, and `moonraker.log` had `Updating File List <gcodes>...` every few seconds with `EVENT LOOP BLOCKED` lines between them.

Moonraker now reads the folder in the background, shares one read between requests, and spaces the reads out. New files still show up as before. Moonraker also reads each file once, where QIDI's code read it five to seven times, and works out which of its protected folders hold a folder once for the folder instead of once for each file in it. A folder opened on Fluidd's or Valve Oil UI's Files page is read in the background too, and Moonraker starts sooner with a large library, since it reads the whole library as it starts. The lists are the same as before. If QIDI changes `file_manager.py`, Moonraker reads files the way QIDI's code does.

If Moonraker still doesn't answer, installing, updating, and uninstalling Valve Oil ask Klipper directly whether the printer is printing or heating.

## Touchscreen offering firmware you already have

With this project's [toolhead board](firmware.md#toolhead-accelerometer-fix) or [mainboard](firmware.md#mainboard-closed-loop-reply-fix) firmware, QIDI's touchscreen showed **New MCU or THR firmware has been detected. Please go to the firmware page to update.** and the firmware page then had nothing to update. The pop-up now accepts Valve Oil's board versions. It still appears when QIDI ships a newer version than the board has.

This and the next three fixes change QIDI's touchscreen app on Max 4 firmware `01.01.07.01` and `01.01.07.02`, Plus 5 firmware `01.01.02.01` and `01.01.02.02`, Smart 5 firmware `01.01.02.01`, and Q2 firmware `01.01.03.04`. A touchscreen app the installer doesn't recognize is left as it is. The same change [hides QIDI's online firmware updates](install.md#qidis-own-firmware-updates) on the touchscreen.

## QIDI app connections disabled for security

QIDI's touchscreen app ran the peer-to-peer (P2P) remote access that QIDI's phone app uses for the camera and files, on a printer linked to a QIDI account. Some of its connections raised security concerns. Valve Oil keeps the printer off QIDI's servers, and the touchscreen app no longer starts P2P at all. Its P2P code also no longer relays other people's sessions or sends its own through other people's devices.

## Touchscreen greying out filament of the right type

On the touchscreen's **Match filament** screen, QIDI's app took a slot's type from the first word of its filament's name. For a PLA file it greyed out filaments such as Generic PLA+, Polymaker PLA-HT, and Elegoo Rapid PLA+. The touchscreen now uses the filament's type, so those slots show **PLA** and can be picked. A slot of another type, such as PLA-CF or ABS, is still greyed out. Max 4 firmware `01.01.07.02`, Plus 5 firmware `01.01.02.02`, and Q2 firmware `01.01.03.04` already do this and need no change.

## Touchscreen MQTT connection error

QIDI's touchscreen app showed **MQTT connection error** (`QDC_400_004_010_001`) at every start, and on a printer that can't reach QIDI's servers it never went away. The app no longer raises this error. Its other errors, QIDI's cloud, and LAN only mode work as before, and Moonraker's own MQTT warnings in Fluidd are unchanged.

## Fixes from newer Klipper

QIDI's Klipper is upstream Klipper from August 2024 with QIDI's changes. These later upstream fixes are applied to it when Klipper starts:

- Homing moves, including the Box's, can no longer time out because their setup waited behind the move itself.
- A Box or toolhead board that restarts by itself stops Klipper with `MCU '…' spontaneous restart` instead of failing later with a misleading error.
- Once Klipper loses contact with a board, commands waiting on it fail with `No communication with MCU` instead of holding up every later command.
- Heaters turn off if Klipper stops working while temperature readings keep arriving, and a lost board is reported as lost rather than as a heater fault.
- Smaller fixes to stepper enables, timers, and garbage collection.

`klippy.log` lists the fixes applied at each start. A fix is skipped, and listed as skipped, if QIDI's code isn't exactly the version it was written for.

## Fixes in Klipper's C code

Valve Oil replaces QIDI's compiled Klipper helper, `klippy/chelper/c_helper.so`, with the same code built with later upstream fixes:

- Klipper's memory no longer grows through every print with OrcaSlicer's adaptive pressure advance, which changes the value many times a layer.
- Multi-board homing and probing can no longer time out with `Communication timeout during homing` sooner than intended.
- A step far in the future can no longer corrupt Klipper's memory.
- Each board reconnect, such as at `FIRMWARE_RESTART`, no longer leaves files open.

Only the helper QIDI ships with Max 4 firmware `01.01.06.04` and later and Plus 5 and Smart 5 firmware `01.01.02.01` is replaced. Any other is left as it is. The Q2's is the same build, so it is replaced too. Install restarts Klipper once to load it, and uninstall puts QIDI's back.

## Probe points retrying forever

When a point's probe samples never agreed, QIDI's Klipper probed it forever and print start hung. The point now gets at most `samples_tolerance_retries` retries (10), then the bed mesh, `Z_TILT_ADJUST`, or `PROBE` fails with `Probe samples exceed samples_tolerance`, as in upstream Klipper. During print start that error stops the print.

QIDI also re-zeroed the nozzle load cell for a retry while the nozzle was still pressed on the bed, so the retried samples read low and went into the mesh. The load cell is now re-zeroed after the nozzle lifts off.

## Motors turning on late

On the Max 4, the first homing move after X and Y were turned off scheduled the motors' turn-on too late, and `klippy.log` showed `Timer too close` between the `ENABLE delay: stepper=stepper_x` and `stepper_y` lines. The turn-on now always comes before the move. The Plus 5 needed no change.

When Klipper sends a board a command too late, or too far ahead, `klippy.log` gets a `late MCU command` or `MCU command too far ahead` warning naming the board and command. A board that stops taking Klipper's commands for 3 seconds is reported in the console, and so is a board whose commands Klipper keeps having to resend. See [A board stopped taking Klipper's commands](troubleshooting.md#a-board-stopped-taking-klippers-commands) and [A board's connection keeps losing Klipper's commands](troubleshooting.md#a-boards-connection-keeps-losing-klippers-commands). Include those lines when reporting a problem.

## Fans and lights switching at the wrong time

`M106`, `M107`, `SET_FAN_SPEED`, and `SET_PIN` could reach the board so far ahead of when they were due that the board took them as already past. On the Plus 5 this hit part fan changes during a pause, and on the Smart 5 the part fan in QIDI's start G-code. These commands now go to the board at most 3 seconds before they take effect, as in newer upstream Klipper. In a print's normal flow nothing changes.

## X/Y motors skipping at top speed

QIDI sets the Max 4's top speed to 800 mm/s for the toolhead, but on a CoreXY a diagonal move turns one motor about 1.4 times as fast. At 800 mm/s the X motor skipped steps loudly and the printer didn't notice. At 500 mm/s nothing skipped.

The Max 4's top speed is now 565 mm/s, which keeps every motor at or below 800 mm/s in any direction. Bed mesh, leveling, and Valve Oil's fast travel moves run at 565 mm/s. A slicer or command that asks for more with `SET_VELOCITY_LIMIT VELOCITY=` or `M203` gets 565 mm/s and a console note. The slicer's own speeds, up to 500 mm/s travel in QIDI's Max 4 profile, are unchanged.

The Plus 5's X/Y motors skipped steps at 565 mm/s, so its top speed is 450 mm/s instead of QIDI's 600, and its bed mesh and Z-tilt speeds are raised from 150 to 450.

The Smart 5's top speed is 350 mm/s instead of QIDI's 400, and its bed mesh speed is raised from 150 to 350.

The Q2's top speed is 500 mm/s instead of QIDI's 600. Its Z-tilt and bed mesh speeds are raised from 150 and 100 to 500 mm/s. A higher `SET_VELOCITY_LIMIT VELOCITY=` gets 500 mm/s and a console note, and Valve Oil's fast travel moves run at 500 mm/s, the fastest travel in QIDI's Q2 macros.

Install and update lower a `max_velocity` in `printer.cfg` above the printer's top speed, including one you set yourself, and a bed mesh or Z-tilt `speed` above it too. Lower values are kept, and uninstall puts back the values you had. On the Max 4, the [X/Y step-loss monitor](tools.md#xy-step-loss-monitor) can tell you if a motor skips anyway.

## Homing into the rear window from the waste chute

Behind the bed only the waste chute fits, so an X move there can hit the rear window or the frame. Every printer homes Y first, which brings the toolhead straight forward out of the chute, then X, then Y and X again. Homing X on its own, as `G28 X` or before a cut, first brings the toolhead straight forward to the bed's rear edge, or homes Y first if Y isn't homed. On the Max 4, homing X always homes Y too.

## X/Y homing grinding into the frame

On the Max 4, each closed-loop X/Y driver decides when the toolhead has reached the frame, and QIDI's driver firmware sometimes misses it. Klipper then keeps driving the motor into the frame for the rest of the homing move, grinding loudly, and stops with `No trigger on x after full movement`. After one miss the next home usually misses too.

The homing guard, on by default on the Max 4:

- Makes sure both drivers are ready before each touch. If a driver doesn't confirm, homing fails before the toolhead moves and asks you to check the cables to the X and Y motors.
- Watches the motors during each home. When something holds the toolhead, it stops the move, backs off 20 mm, and homes that axis again. When Y keeps stopping, the toolhead has usually caught the filament cutter at the front left, so it homes X first to move away, then Y.
- Fails homing if X stops twice, or Y stops again after X homed. Check that nothing blocks the toolhead and that the belts are tight before homing again.
- Fails homing with `Stopped homing X because the X and Y motor drivers stopped answering` when the drivers stop answering. Turn the printer off and on, then home again.
- Fails X and Y homing with `A closed-loop motor firmware upgrade is running` while the drivers' firmware is being updated. Home again once it has finished.
- Limits each X/Y homing move to the axis length plus 6 mm, instead of QIDI's 1.5 times the axis, so a missed home grinds for less time. This limit stays when the guard is off.

To turn the guard off, run `SAVE_VARIABLE VARIABLE=vo_homing_guard VALUE=0`. When reporting a homing problem, include the `vo_homing_guard:` lines from `klippy.log`.

After each X or Y home, on every supported printer, `klippy.log` says how far the toolhead was from where Klipper had it, such as `Y home found the toolhead at Y=402.610 where Klipper had Y=403.000, -0.390 mm off`. A large difference points at a slip or skipped steps since the last home.

## Unknown Box filaments shutting Klipper down

Loading a slot whose saved filament isn't in QIDI's list no longer shuts Klipper down. See [QIDI Box](qidi-box.md#filaments-missing-from-qidis-list).

## Klipper shutting down at startup on `INIT_RFID_READ`

On a slow start, with or without a Box, Klipper could shut down with `Internal error on command:"INIT_RFID_READ"` until a firmware restart. `INIT_RFID_READ` now waits for QIDI's Box code to start. If that takes more than a minute, the startup tag read is skipped.

## Box loads stuck at `无法识别到已进料耗材`

A Box load no longer stalls on every try when a slot's filament is at the Box hub but no slot is recorded as loaded. See [QIDI Box](qidi-box.md#stuck-box-loads).

## `FLOW_STOP` hanging Klipper

Stopping a failed Box load with `FLOW_STOP` no longer leaves every later command waiting and the nozzle hot until Klipper is restarted. See [QIDI Box](qidi-box.md#failed-box-loads-and-unloads).

## Box filament stranded between the hub and the toolhead

Unload and Eject now pull back a slot's filament that a failed load left between the Box hub and the toolhead. See [QIDI Box](qidi-box.md#filament-stopped-between-the-hub-and-the-toolhead).

## External spool loads ending in `Step EXT_WIPE failed`

Loading the external spool from the touchscreen ended with `Step EXT_WIPE failed. Pausing flow.` after the purge and wipe, and turned the nozzle heater off. The load now finishes. A wipe that hits a real error still pauses the load.

## Klipper shutting down when a print starts on a tool with no Box slot

A print that started on a tool with no slot on the connected USB Boxes, such as T4 with one Box, shut Klipper down with `Internal error on command:"BOX_PRINT_START"` and `Unknown config object 'box_stepper slot4'`. Such a print now uses the external spool with the Box off. See [Printing from the external spool by tool number](qidi-box.md#printing-from-the-external-spool-by-tool-number).

## Multi-plate 3MF files

A 3MF file started without a plate number, for example from Fluidd, a reprint, or the job queue, prints the plate it was sliced on instead of plate 1. Before, files exported from a plate other than plate 1 failed with `3MF processing error: [Errno 2] No such file or directory`.

## Filaments a file uses

Fluidd's Box print dialog now lists the filaments the file actually uses, for OrcaSlicer G-code files and for each plate of a multi-plate 3MF. Before, OrcaSlicer G-code files named none, and multi-plate 3MF files named every plate's filaments or none.

While a Box is connected, Fluidd opens the Box print dialog for every print. For a file that still names no filaments, it lists every filament in the file's slicer project and needs a slot for at least one.

## Faster Moonraker startup

Unchanged 3MF files reuse their metadata instead of being re-extracted every time Moonraker starts. Manual metadata rescans keep QIDI's thumbnails, and a failed rescan keeps the previous metadata.

## Z offset reset to 0

Cancelling a print during its start no longer wipes your saved Z offset to `0`. See [Print start](print-start.md#z-offset).

## Box eject homing the toolhead

An eject that only needs the Box to pull filament back no longer homes and parks the toolhead. See [QIDI Box](qidi-box.md#eject).

## `Invalid stepper "box_stepper slot0"` on pause

On the Q2, QIDI's `PAUSE` ends by switching the Box feeder off under a name Klipper doesn't know, so every pause while a Box slot fed the extruder ended in this error. Valve Oil's Q2 `PAUSE` is QIDI's without that step. The feeder stays powered while the print is paused, as it did when the step failed.

## `'s' is undefined` from `M204`

On the Q2, QIDI's `M204` macro stopped the print with this error when it got no `S`, or only one of `P` and `T`. Valve Oil leaves QIDI's macro out, so Klipper's own `M204` runs as on the other printers. It sets the same acceleration, and an incomplete `M204` leaves the acceleration as it was and says `Invalid M204 command`.

## Cancelled parts printing again after a power loss

When a print resumes after a power loss, parts you cancelled before the power went off stay skipped. Before, a resume that landed inside a cancelled part printed the rest of it in the air. A filament change inside a cancelled part finishes as [usual](qidi-box.md#filament-changes-inside-a-cancelled-part).

QIDI's resume keeps no cancelled parts for a print with more than 64 parts, so those print again.

## Power-loss resume interrupted by other commands

While QIDI's power-loss resume homes, heats, and moves the toolhead back over the print, a command you send waits until it has finished, as it does between a print's lines. Before, the command ran in the middle of it. A home failed the resume, and a park moved the toolhead while the resume was setting where Klipper takes it to be. A resume that fails now turns the heaters off. Before, the nozzle stayed at print temperature.

The resume restarts the file a little before where the power went off. When the power went off soon after a short first layer, that used to be inside the start G-code, so the printer homed, probed, and primed again over the part. It now restarts no earlier than the first layer's start, which it finds by the `SET_PRINT_STATS_INFO CURRENT_LAYER` line the slicer's layer change G-code writes before each layer. The resume is only offered for a print whose file has that line, since it's what tells the printer the print got past its first layer.
