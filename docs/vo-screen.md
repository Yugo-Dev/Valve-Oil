# The VO screen

[← Back to the README](../README.md)

Valve Oil runs its own app on the printer's touchscreen in place of QIDI's. Three names mean three different things here:

- **VO screen**: Valve Oil's touchscreen app, on the printer's own screen.
- **VO UI**: [Valve Oil UI](valve-oil-ui.md), the web interface at `http://<your printer's ip>/valve-oil/`.
- **VO remote screen**: the live picture of the touchscreen in Valve Oil UI's [Printer screen](valve-oil-ui.md#printer-screen) window and Fluidd's [Printer screen](fluidd.md#printer-screen) card. It shows whatever is on the touchscreen.

## Which app is on the touchscreen

While Valve Oil is installed, the touchscreen runs the VO screen. QIDI's touchscreen app stays on the printer, and [uninstalling Valve Oil](install.md#uninstall) gives the touchscreen back to it. Starting QIDI's app does nothing while Valve Oil is installed, including **Start** or **Restart** on `qidi-client` in Fluidd's or Valve Oil UI's services list.

A printer that kept QIDI's app with an earlier release moves to the VO screen at its next update of any kind, and the update says so.

The VO screen draws on 800x480 and 480x272 touchscreens. On a touchscreen of another size, the installer stops before it changes anything and says `Valve Oil can't be installed on this printer, because the VO screen draws only on 800x480 and 480x272 touchscreens`, followed by the touchscreen's size.

While an install, a [QIDI firmware update](install.md#qidi-firmware-updates), or a board flash has the touchscreen, it shows Valve Oil's install screen, and the VO screen comes back when it ends. On a Q2 the install screen is drawn scaled down to fit its touchscreen.

## Brightness and sleep

Drag **Settings → Screen** up to reach the printer name and accent color.

Set the VO screen's brightness, from 50% to 100%, **Sleep when idle**, **Sleep during prints**, **Turn off case light on sleep**, and **Turn off RGB light on sleep** in Valve Oil UI's **Settings → Touchscreen**. On the VO screen, **Settings → Screen** also selects **Language** (English, Magyar, Русский, 简体中文, or 日本語); its other controls match Valve Oil UI, while the two light settings are the **Case light** and **RGB** buttons of **Turn off when screen sleeps** on **Control → Lights**. They don't change QIDI's app.

After the time chosen in **Sleep when idle** without a touch (10 minutes unless you change it), the VO screen shows its screensaver. It only sleeps between prints unless **Sleep during prints** is on, and a paused print wakes it either way. A touch wakes it and does nothing else, so the touch that wakes it can't press a button. **Never** keeps it awake.

When **Turn off case light on sleep** is on (the default), sleeping turns the case light off and waking turns it back on. During a print with timelapse enabled, the case light stays on so the frames aren't dark.

On the Max 4, Plus 5, and Smart 5, **Turn off RGB light on sleep** (off by default) does the same for the RGB light, during prints too. Waking brings back the effect it had. A light breathing for a [finished print](print-start.md#finished-print-light) stops, and waking brings back the printer's status light.

Choose the screensaver under **Screensaver** in the same places:

| Screensaver | What it shows |
|---|---|
| **Off** | Nothing. The backlight turns off until a touch. |
| **Clock** | The clock, the printer's name and icon, and the temperatures. This is the default. |
| **Logo** | The printer's icon and name bouncing around the screen, changing color at each bounce. |
| **Gallery** | Your last 12 finished prints, one every 20 seconds, with what they were printed in, how long they took, and how much filament they used. A print with a [timelapse](https://github.com/mainsail-crew/moonraker-timelapse) shows the timelapse's last frame, as long as the timelapse's **Thumbnail** setting is on. Otherwise it shows the slicer's thumbnail. |
| **Spools** | The QIDI Box's spools in their colors, with each Box's humidity and temperature. Only with a Box. |
| **Stats** | Hours printed, filament used, and prints since the first print in the history, with this week's hours. |
| **Rain** | Lines from the last print's G-code running down the screen. |
| **Custom image** | Your own picture, filling the screen. |

Every one but **Off** and **Custom image** keeps moving, so nothing stays lit in one place long enough to burn into the screen. **Clock** glides across the screen and bounces off its edges. **Gallery**, **Spools**, and **Stats** drift a few pixels each minute and swap sides as they go. One with nothing to show yet, such as **Gallery** before any print has finished, shows the clock.

To use your own picture, choose **Custom image** in Valve Oil UI's **Settings → Touchscreen** and pick a JPEG, PNG, or any other picture your browser opens. Drag and zoom it to choose the part the screen shows, then **Save**. Valve Oil UI saves it on the printer, sized for the screen, as `~/printer_data/config/vo_screensaver.jpg`, where restarts and updates keep it. **Replace** under **Picture** changes it. The VO screen's own **Screensaver** page offers **Custom image** once a picture is saved.

## Moving an axis that isn't homed

Control's **Move** tab moves only homed axes, unless you turn on **No homing**, as on Valve Oil UI's toolhead card. It shows while an axis isn't homed. It asks first, unless **Require confirm when activating FORCE_MOVE** is off in Fluidd's or Valve Oil UI's settings, and asks only once until the VO screen restarts. While it's on, the buttons for unhomed axes are red and move them with no limits, so the toolhead can hit the frame and the bed can hit the nozzle. The motors turn off after each of those moves, so every axis needs homing again before printing. It turns off when every axis is homed, a print starts, you leave **Move**, or the screen sleeps.

## Full calibration

Open **Settings → Calibration** after installing Valve Oil or flashing the toolhead. It lists the steps in order and runs the next one when you choose its button, after asking. Each step homes the printer first if it isn't homed, so clear the bed before each one.

1. **Input shaper** runs [Shake&Tune's input shaper calibration](tools.md#shaketune) on X and then Y, and uses and saves each axis's low vibrations shaper. Turn the heaters off first. While it shakes, the screen shows the axis and the frequency the test has reached.
2. **Chopper tuning**, on the Plus 5, Q2, and Q2C, tunes each X and Y motor's [driver settings](tools.md#chopper-tuning). It's optional, so it has its own **Run chopper tuning** button and the steps after it don't wait for it. If it saves new settings, phase correction shows **Calibrate again** and runs next. The screen shows the motor and how far it has got.
3. **Phase correction**, on the Max 4, Plus 5, and Q2 with [Valve Oil's Klipper](klipper.md), measures each X and Y motor and saves a [correction](tools.md#phase-correction).
4. **Full bed mesh** levels the bed with Z tilt on the Max 4, Plus 5 and Q2, then probes the whole bed and saves the mesh as the `default` profile. It doesn't heat, and it leaves the print Z offset as it was. The screen marks each point as it's probed, with the front of the bed at the bottom.
5. **Print Z offset**. Start a print and watch the first layer. If it's too high or too low, adjust Z offset in **Print → Tune** while it prints. The printer keeps the new offset when the print ends.

A step that's already done shows **Done**, with **Calibrate again**, **Tune again**, or **Mesh again** to run it again. That's a saved input shaper with no warning to run it again, motors whose chopper was tuned or kept, motors already corrected, or a saved `default` mesh.

The screen stays awake while a step runs, even if you leave the tab. If Klipper restarts or the connection drops during a step, the screen won't repeat it. For the bed mesh, check the saved mesh in Valve Oil UI under **Tune → Bed**, then choose **I checked the saved mesh**.

**Bed screws**, at the foot of the page, checks the bed screws and shows how far to turn each one. See [Bed screws](tools.md#bed-screws).

## Time zone

The VO screen's clock is in the printer's [time zone](settings.md#time-zone). **Settings → About** shows it with the printer's time, and tapping it lists the zones by region, each with its time now. Tapping one sets the printer's zone, and the clock follows. Under it, **Clock** picks the printer's [clock](settings.md#clock), 12-hour or 24-hour, or the one the time zone gives, for the VO screen, Valve Oil UI, and Fluidd.

## Printer settings

The VO screen's **Settings → Printer** has **Motors off when idle**, the [auxiliary fan's speed while the chamber heats](print-start.md#auxiliary-fan-while-heating-the-chamber) on printers with a chamber heater, the [bed mesh area and probe points](print-start.md#bed-mesh-area-and-probe-points), [**Polar cooler attached**](print-start.md#polar-cooler) on the Max 4 and Plus 5, [**When a spool runs out**](qidi-box.md#when-a-spool-runs-out) with a QIDI Box, the [load alert](qidi-box.md#load-alert)'s tune with **Play** and its RGB light, the [finished print light](print-start.md#finished-print-light), and **Timelapse**. **Timelapse** opens the [timelapse](https://github.com/mainsail-crew/moonraker-timelapse) settings that Valve Oil UI's Settings → Timelapse and Fluidd's timelapse settings have, in tabs: **Capture**, **Parking** while **Park Head** is on, and **Render**. Drag a tab's list to see the rest of it. A setting your `moonraker.conf` sets is shown but can't be changed. A change on any of them shows on the others.

## A Box slot's filament

A slot's **Filament** button on the VO screen's **Box** tab opens a page with the slot's **Material**, **Brand**, **Filament**, and **Color**. Tap one to change it, and the page comes back as soon as you pick. Materials are grouped, so PLA-CF, PLA Aero, and PLA support are under PLA. **Filament** shows only when the brand makes more than one of that material. Drag the **Brand** and **Filament** lists up and down to see the rest.

**Same as** along the top copies another slot's filament and color in one tap, for a spool that will run out into the next slot. **Color** shows **In use**, the colors the slots already hold, above the palette. Drag either row sideways when it runs past the edge. Nothing is saved until you tap **Save**.

## A Box slot's Spoolman spool

With [Spoolman](spoolman.md) set up, each slot's card on the **Box** tab has a spool button at its top right with the slot's spool and how much is left on it. It opens Spoolman's spools, with the slot's own spool marked. Filter them by material, sort them, or search with the magnifier at the top. Tap a spool to make it the slot's spool, or **Unassign spool** below the list to clear it. During a print, a change to the loaded slot's spool asks first when the spool's material doesn't match the print's or it hasn't enough left, as Valve Oil UI does. The pencil on the slot's own spool [sets the filament left](spoolman.md#setting-the-filament-left) on it.

## Drying filament on the bed

Between prints, **Dry** under Preheat on Home [dries spools on the bed](tools.md#drying-filament-on-the-bed). Pick the filament, and its drying temperature and time from the [filament library](qidi-box.md#the-filament-library) fill in. Change either before you tap **Start**. It starts on the filament at the toolhead where the printer knows it. Clear the bed when it asks, wait while the printer homes and moves the bed down, then put the spools on the bed.

While the bed dries, Home shows the temperature, the time left, and **Stop** in place of the last print. Dry, Preheat, print starts, and Control's **Move** are hidden until it ends. Valve Oil UI's Home does the same, and a dry started from either shows on both.

## Tuning a print

During a print, **Tune** sets the speed, flow, pressure advance, Z offset, and fans, as Valve Oil UI's **Tune** does. **Z step** under Z offset sets how far each tap moves it. Pressure advance changes by 0.001 a tap. If your filament profile in the slicer sets pressure advance, the print sets it again from the G-code, so turn it off there to tune it from the printer.

Set the heater targets from the print screen. Tap a heater to open the temperature chart, then use − and + or tap the target to type one. In Valve Oil UI they're on Home's **Temperatures** card.

## Resuming after a power cut

After a power cut, or a Klipper stop while a print is paused, Home offers to resume the print as Valve Oil UI does. See [Resuming after a power cut](valve-oil-ui.md#resuming-after-a-power-cut).

## If the VO screen keeps stopping

When the VO screen stops again and again, or can't use the printer's touchscreen, the touchscreen says **The VO screen stopped**, with the VO screen's last message and the address of Valve Oil UI. QIDI's app doesn't take over. **Settings → Touchscreen** in Valve Oil UI shows the same message, and **Try again** starts the VO screen once more. Restarting the printer starts it again too. **Try again** shows only while the VO screen is stopped, and waits until a print or a Valve Oil install has finished.

If it keeps happening, [report it](troubleshooting.md#reporting-a-problem) with the support bundle and the message Valve Oil UI shows.

## Installing from a USB drive

Plug in a drive with the [USB installer](install.md#install-from-a-usb-drive) on it, and **Settings → Updates** shows the drive's Valve Oil release beside the installed one. **Install from USB drive** opens the installer on the touchscreen. When the install ends, or you quit, the VO screen comes back.

The VO screen starts a drive with the installed release or a newer one. An older release says so instead. A drive that says it mixes Valve Oil releases has an older `QD_Update` zip beside a newer download. Empty its `QD_Update` folder and extract the download again. The button doesn't show while a print is running or another update is under way, and the screen says why.

The drive, like every Valve Oil update, also brings the printer to the QIDI firmware this release supports, so QIDI's own firmware packages aren't needed. See [QIDI firmware updates](install.md#qidi-firmware-updates).

## Uninstalling

[Uninstall](install.md#uninstall) removes the VO screen and gives the touchscreen back to QIDI's app once it has undone everything else.
