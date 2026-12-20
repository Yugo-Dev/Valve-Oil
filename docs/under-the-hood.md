# What the installer changes

[← Back to the README](../README.md)

For anyone who wants to know exactly what's touched on the printer. The rules behind every change:

- **Only recognized files are changed.** If a QIDI file doesn't match a version the installer knows, it's left alone and reported, and the feature that needed it is skipped.
- **Your changes win.** A setting you changed from QIDI's value is kept. A file you change after installing is kept and reported by uninstall.
- **Everything is backed up first.** See [Restore a backup](troubleshooting.md#restore-a-backup).
- **The printer must be idle** for any change that restarts Klipper or Moonraker.
- **The installer runs as `qidi`,** the user that owns `~/printer_data`, even when started with `sudo`, and uses `sudo` only for the steps that need it. Started as root, by `sudo`, the USB installer, or Valve Oil's services through `systemd-run`, it keeps a root process for those steps instead, so it needs no password. On the Q2, where `qidi` may not use `sudo`, a run started as `qidi` takes those steps through QIDI's `mks` account, as `su mks -c 'sudo …'` (see [The `qidi` password](install.md#the-qidi-password)). If an earlier run as root left any of Valve Oil's own files owned by root, it gives them back to `qidi`. QIDI's own files keep their owners.
- **Each service restarts once.** Changes are made first, then each changed service restarts once at the end. After Moonraker restarts, the installer restarts the [VO screen](vo-screen.md), or QIDI's `qidi-client` on a printer without it, so it reconnects.

## Prints during an installer run

An installer run holds a lock (`~/printer_data/.vo_installer.lock`) and checks that the printer is idle before it changes anything. While it holds the lock, a print, QIDI's power-loss resume, and Box drying refuse to start, so either the start stops with an error or the installer finds the printer printing. They also refuse while a QIDI firmware update is waiting to finish. Prints also refuse to start after the installer [reset the probe's Z offset](print-start.md#the-probes-z-offset), until you acknowledge it. Nothing inside a print that has already started is held up.

A run also leaves markers in `~/printer_data` for the next one: `.vo_recovery_required` when it stopped part way and needs recovering, `.vo_klipper_restart_required`, `.vo_host_reboot_required`, and `.vo_reboot_recommended` for a restart or reboot it left undone, `.vo_saved_variables_verify_pending` for saved variables it sent but hasn't yet seen saved, and `.vo_saved_variables_before_save.json`, a copy of `saved_variables.cfg` kept while Klipper saves to it, which the next run uses to put back what a power cut took.

Each step that would end a print asks Klipper again right before it runs. Those steps are stopping or restarting Klipper, Moonraker, or the touchscreen app, a firmware restart, and a reboot. While a print is running, paused, or starting, the step isn't done and the run says so. A Klipper restart left undone waits for the next run, and a reboot for a later check. Valve Oil UI's Klipper switch and the Box monitor check the same way before they restart Klipper.

## Klipper configuration

| What | Change |
|---|---|
| `printer.cfg` | Adds `[include vo-macros/*.cfg]`, and changes recognized QIDI values for homing speed and retraction, the [top speed](fixes.md#xy-motors-skipping-at-top-speed), Z-tilt and mesh travel speed, the Max 4's closed-loop homing timing, and a few others. On the Max 4 with firmware `01.01.06.04` or later, it also sets values QIDI changed in that firmware, which a QIDI update leaves as they were: the closed-loop motors' `query_cycle` from 5 to 10, and the chamber protection sensor's `max_temp` from 150 to 170. On the Plus 5 and the Q2 it runs the mainboard fan whenever the X, Y, or Z motors are on, not only Z. On the Plus 5 and Smart 5 it runs the extruder motor at 0.7 A instead of QIDI's 0.857 A. On the Q2 the other values keep QIDI's: in `printer.cfg` it changes only the Z-tilt and bed mesh travel speed, the print error macro, the hotend fan tachometer poll interval, and the mainboard fan, and in `timelapse.cfg` the timelapse verbosity. Once per printer, it puts a probe Z offset (`[probe_air]` `z_offset`) that isn't QIDI's back to QIDI's value, and moves QIDI's value out of the `SAVE_CONFIG` block. See [The probe's Z offset](print-start.md#the-probes-z-offset). |
| `config/vo-macros/` | Valve Oil's macros, including the printer's own homing, cutter, wiper, and chute moves. QIDI's own macros in `klipper-macros-qd/` stay in place. On the Q2, `stock_compat.cfg` also defines the QIDI macro names the other printers' stock macros have and the Q2's lack, and the Box modules listed under [QIDI Box](qidi-box.md) are left out. |
| QIDI's `RESUME`, `CANCEL_PRINT`, `CUT_FILAMENT_1`, `MOVE_TO_TRASH`, `M106`, `M107`, `M109.0`, `M300`, `homing_override`, `_km_apply_print_offset`, beeper, and external spool sensor sections | Removed from QIDI's files and replaced by optimized versions. On the Q2: the external spool sensor and the beeper in `printer.cfg`, and `RESUME`, `PAUSE`, `CANCEL_PRINT`, `CUT_FILAMENT_1`, `MOVE_TO_TRASH`, `M84`, `M106`, `M107`, `homing_override`, `_lazy_home_inner`, `save_zoffset`, `set_zoffset`, and `SHAPER_CALIBRATE` in `gcode_macro.cfg`. |
| `crowsnest.conf` | Adds `custom_flags: --slowdown` to the camera's section, so the camera captures about one frame a second while nobody streams it, instead of 10 to 15. See [The camera using CPU with nobody watching](fixes.md#the-camera-using-cpu-with-nobody-watching). Uninstall removes it, unless you've changed it. Crowsnest restarts to use it, unless a print is running. |
| `officiall_filas_list.cfg` | On the Max 4 with firmware `01.01.06.04` or later, renames QIDI's filament 25 from `PA-CF` to `PA6-CF`, as QIDI did in that firmware. |
| `saved_variables.cfg` | Adds missing defaults for [this project's settings](settings.md) and repairs missing QIDI Box tool mappings. Existing values are kept. |
| `config/qidi_filament_config` | Earlier releases' link to QIDI's filament files. Install and update remove it while it still leads there, and put back a link of your own that an earlier release removed. |
| QIDI's filament files, `~/QIDI_Client/resource/filament_config/filament-*.json` | The first install with the [filament library](qidi-box.md#the-filament-library) brings your filaments over from them, then puts them back to QIDI's, keeping a copy in the install's backup. Uninstall adds the library filaments your Box slots and external spool use. |

## Klipper and Moonraker source and services

| What | Change | Restarts |
|---|---|---|
| `klippy/extras/vo_*.py` | Valve Oil's Klipper modules, behind the features in [Print start and end](print-start.md), [QIDI Box](qidi-box.md), [Spoolman](spoolman.md), [Fixes](fixes.md), and [Tools](tools.md), the [earlier command names](settings.md#commands), and the printer warnings in Fluidd's warning banner. | Klipper |
| [Shake&Tune](tools.md#shaketune) installed by hand | Removed: its folder, its link in QIDI's `klippy/extras`, its `[update_manager]` section in `moonraker.conf`, its links and `[include]` lines in the config folder, and the `[shaketune]` section. Earlier results stay. Uninstall doesn't put it back. | Klipper, and Moonraker when its section is removed |
| `klippy/extras/homing.py` | On the Max 4, replaced with this project's version of QIDI's homing code, for faster homing and the [X/Y homing guard](fixes.md#xy-homing-grinding-into-the-frame). QIDI's closed-loop homing checks stay in place. | Klipper |
| `klippy/extras/print_stats_manager.py` | Keeps the [real shutdown reason](fixes.md#the-real-error-instead-of-mcu-shutdown) on screen. | Klipper, once |
| `klippy/extras/box_config.py` | Lets Fluidd set Box heater targets, capped at 65 °C. | Klipper, once |
| `klippy/chelper/c_helper.so` | Replaced with Klipper's C code built with [later upstream fixes](fixes.md#fixes-in-klippers-c-code). QIDI's source files beside it are unchanged. | Klipper, once |
| Moonraker `file_manager.py` and `metadata.py` | The [3MF metadata cache and plate fix](fixes.md#multi-plate-3mf-files), and [the filaments a file uses](fixes.md#filaments-a-file-uses). The metadata reader runs below Moonraker's priority. | Moonraker, when the patch changes |
| Moonraker `spoolman.py` | Charges the new spool from the start of each filament change, keeps the Spoolman connection from dropping, passes a spool picked in Fluidd to the [loaded slot](spoolman.md), and finds the spool Spoolman links a Box spool's [tag](spoolman.md#spools-with-tags) to. | Moonraker, once |
| `~/vo-moonraker-speedups`, `vo-moonraker-speedups.pth` in `~/moonraker-env`, and `vo-klipper-speedups.pth` in `~/klippy-env` | Adds `msgspec` and `uvloop` for QIDI's Moonraker and Klipper, which use less CPU with them. Nothing in QIDI's `~/moonraker-env` or `~/klippy-env` is replaced. | Moonraker and Klipper, when the packages change |
| `vo_klipper_jinja_cache.py` and `vo-klipper-jinja-cache.pth` in `~/klippy-env`, and `~/printer_data/.vo_klipper_jinja_cache` | Klipper keeps its compiled G-code macros in the last file, written once it's ready, so a start, `RESTART`, or `FIRMWARE_RESTART` doesn't compile them all again, which took about 16 seconds. A macro you edit is compiled again at the next start. Uninstall removes all three. | Klipper, when a file changes |
| `vo_moonraker_fixes.py`, `vo_moonraker_mqtt.py`, and `vo-moonraker-fixes.pth` in `~/moonraker-env` | Runs [Moonraker's own MQTT](settings.md#mqtt-and-home-assistant) in place of QIDI's, which connected only to QIDI's cloud, and keeps QIDI's LAN only mode on, so [the printer stays off QIDI's servers](settings.md#qidis-cloud), and keeps the touchscreen's [AI detection settings](settings.md#qidis-ai-detection) off. Also the Moonraker fixes for [not starting after a restart](fixes.md#moonraker-not-starting-after-a-restart) and [a large G-code folder](fixes.md#moonraker-stalling-on-a-large-g-code-folder), and timelapse renders run below Moonraker's priority. Uninstall removes the three files, which brings QIDI's MQTT back. | Moonraker, when a file changes |
| `/etc/systemd/system/{klipper,moonraker,qidi-client,nginx,crowsnest,algo_app}.service.d/vo-priority.conf` | Sets each service's CPU priority and CPUs, so Klipper gets the CPU before Moonraker, and both before the touchscreen app. Moonraker also gets the memory settings Valve Oil's add-ons run with. Klipper may lock its memory in RAM, and Linux stops other programs before Klipper when memory runs out. See [Klipper sharing the CPU with the touchscreen](fixes.md#klipper-sharing-the-cpu-with-the-touchscreen) and [Klipper freezing when memory runs low](fixes.md#klipper-freezing-when-memory-runs-low). | Each service, once |
| `/etc/systemd/system/qidi-tuning.service.d/vo-tuning.conf` and `/etc/systemd/system/irqbalance.service.d/vo-tuning.conf` | Replace QIDI's CPU tuning script, which ran every 35 seconds, with one run at boot that pins the USB and toolhead serial interrupts, and on the Smart 5 the mainboard's serial interrupt, and tell `irqbalance` to leave them alone and keep every other interrupt off Klipper's CPUs. | QIDI's tuning service and `irqbalance`, once |
| `/etc/systemd/system/{moonraker,klipper}.service.d/vo-restart-on-exit.conf` | Starts Moonraker and Klipper again 10 seconds after they stop on their own. Before, they stayed down until a restart or reboot. | None |
| `/etc/systemd/system/makerbase-webcam.service.d/vo-wait-for-camera.conf` | Makes QIDI's camera setup at boot wait for the camera, instead of clearing it from `crowsnest.conf`. See [The camera doesn't show in Fluidd](troubleshooting.md#the-camera-doesnt-show-in-fluidd). | None; takes effect at the next boot |
| `/etc/udev/rules.d/99-valve-oil-wifi-start.rules` and `/etc/systemd/system/makerbase-wlan0.service.d/vo-wait-for-wlan0.conf` | Start QIDI's Wi-Fi service whenever the Wi-Fi interface appears, and keep trying at boot instead of giving up. Without them a slow Wi-Fi driver, as on the Smart 5, could leave the printer off the network. | None; takes effect at the next boot |

### Valve Oil's Klipper

[Valve Oil's Klipper](klipper.md) is installed on the Max 4 with `01.01.07.01` or `01.01.07.02`, the Plus 5 and Smart 5 with `01.01.02.01`, and the Q2 with `01.01.03.04`. QIDI's `~/klipper` isn't changed.

| What | Change | Restarts |
|---|---|---|
| `~/vo-klipper` | Valve Oil's Klipper, with a copy of QIDI's compiled modules checked against the copy reviewed for the printer's firmware. When QIDI's modules don't match, nothing is installed. A `~/vo-klipper` the installer didn't create is left alone, and the install refuses. Each update replaces it, so [add your own modules](klipper.md#modules-you-added-to-klipper) to QIDI's `~/klipper/klippy/extras` instead. | Klipper, when Valve Oil's Klipper changed |
| `/usr/local/lib/vo_klipper_launch.py` and `/etc/systemd/system/klipper.service.d/vo-klipper.conf` | Starts Valve Oil's Klipper with QIDI's arguments. It writes what [changed](klipper.md#if-it-doesnt-match-what-was-installed) since Valve Oil's Klipper was installed to `~/printer_data/.vo_klipper_status.json`. | None |
| `~/printer_data/.vo_klipper_ready.json` | Valve Oil's Klipper writes it once it's ready, so an install can tell a Klipper that keeps failing to start. An install removes `.vo_klipper.json` and `.vo_klipper_hold.json`, which earlier releases wrote to choose QIDI's Klipper. | None |
| `~/printer_data/logs/vo_klipper_modules.json` | Written only when QIDI's compiled modules don't match the reviewed copy, with a prefilled support issue link, for you to attach to that issue. | None |
| `klippy/extras/vo_user_macros.py` and `vo-macros/user_macros.cfg` | Loads [your own macros](valve-oil-ui.md#your-own-macros) from `vo-user-macros.cfg` in the config folder, which the installer doesn't change, and the `VO_USER_MACROS_RELOAD` command. | Klipper |
| `klippy/extras/vo_klipper.py` and `vo-macros/klipper.cfg` | The `VO_KLIPPER` command. | Klipper |

## Fluidd and the web server

| What | Change |
|---|---|
| `~/vo-fluidd` | This project's [Fluidd build](fluidd.md). Updates replace it whole. |
| `~/fluidd` | QIDI's Fluidd, left untouched as the fallback. |
| `~/vo-valve-oil-ui` | [Valve Oil UI](valve-oil-ui.md). Updates replace it whole. |
| Fluidd's nginx configuration | Serves `~/vo-valve-oil-ui` at the printer's address and at `/valve-oil/`, and `~/vo-fluidd` at `/fluidd/` instead of `~/fluidd` at the printer's address. If `~/vo-valve-oil-ui` doesn't hold the installer's current build, `~/vo-fluidd` stays at the printer's address. Adds `/vo-remote-screen/`, `/vo-addons/`, `/vo-status/`, and `/vo-ssh-console/` routes for the services below. If the installer doesn't recognize QIDI's configuration, it leaves it alone and QIDI's Fluidd stays in use. |
| `vo-remote-screen` service | Streams the touchscreen to the [Printer screen](fluidd.md#printer-screen) card. |
| `vo-addons` service | Installs and removes [add-ons](addons.md), and sets the Spoolman server when you [set up Spoolman](spoolman.md#setting-it-up). It changes only the `server` option of `[spoolman]` in `moonraker.conf`, and restarts Moonraker only while the printer is idle. |
| `vo-filaments` service | Serves the [filament library](qidi-box.md#the-filament-library) to Valve Oil UI and Fluidd at `/vo-filaments/`, keeps `~/printer_data/valve_oil/qidi-filaments.json` current, and restarts QIDI's touchscreen after a change once no print is running. Uninstall removes it. |
| `vo-status` service | Behind the **Valve Oil** section of Fluidd's Settings and Valve Oil UI's [Updates](valve-oil-ui.md#updates) screen, **Update now**, **Uninstall**, [Diagnostics](troubleshooting.md#diagnostics), the support bundle, the Wi-Fi scan and switch, and the [password change](install.md#the-qidi-password). It writes `~/printer_data/logs/vo_memory.log` when the [printer runs low on memory](troubleshooting.md#the-printer-running-low-on-memory), at most 512 KB with its rotated copy. |
| `vo-ssh-console` service and socket | The [SSH console](valve-oil-ui.md#ssh-console)'s shells. The socket listens on the printer itself, and the service starts only when the console opens and stops once no shell is left. |
| `~/QIDI_Client/bin/qidiclient` | QIDI's touchscreen app, patched so its [firmware pop-up](fixes.md#touchscreen-offering-firmware-you-already-have) accepts this project's board firmware, it [doesn't offer QIDI's online update](install.md#qidis-own-firmware-updates), it leaves `box.cfg` to the [Box monitor](qidi-box.md#connecting-disconnecting-and-moving-boxes), it [doesn't open QIDI's P2P connections](fixes.md#qidi-app-connections-disabled-for-security), it [matches filament by type](fixes.md#touchscreen-greying-out-filament-of-the-right-type), it reads the [filament library](qidi-box.md#the-filament-library) instead of QIDI's filament files, it doesn't show [its MQTT connection error](fixes.md#touchscreen-mqtt-connection-error), and it leaves [its background work](install.md#what-qidis-touchscreen-app-still-does) to Valve Oil and doesn't contact QIDI's cloud. Updates from a USB drive aren't blocked. Only on the touchscreen apps of Max 4 firmware `01.01.07.01` and `01.01.07.02`, Plus 5 firmware `01.01.02.01` and `01.01.02.02`, Smart 5 firmware `01.01.02.01`, and Q2 firmware `01.01.03.04`. QIDI's original is kept for uninstall. |
| Moonraker's camera entry and `~/printer_data/.vo_camera_entry.json` | Switches QIDI's camera entry from snapshots to the MJPEG stream, so viewers get every frame. Only while it's still QIDI's entry; the record lets uninstall switch it back, unless you've changed it. |
| `~/printer_data/moonraker.asvc` | Adds `qidi-client`, so Fluidd can [restart the touchscreen app](fluidd.md#restart-the-touchscreen-app). |

The services listen only on the printer itself, and Moonraker checks every request that reaches them through the web server.

## System

| What | Change |
|---|---|
| `~/valve-oil/` | The installer, `restore.sh`, `auto-update.sh`, `box-firmware.sh`, `mainboard-firmware.sh`, `thr-firmware.sh`, and `addons.sh`. Updates run from here. |
| `~/vo-addons/` and each add-on's service | Only for [add-ons](addons.md) you install. |
| `/usr/local/lib/vo-addons/zerotier/` | Only with the [ZeroTier](addons.md#zerotier) add-on: the `tun` kernel driver Valve Oil builds for QIDI's kernel. Removing ZeroTier deletes it. |
| `/usr/local/lib/vo-addons/zerotier/load-attempt` | Only on a Q2 with the [ZeroTier](addons.md#zerotier) add-on: the boot that last loaded the `tun` driver, until ZeroTier comes online on a network. While it names an earlier boot, ZeroTier isn't started; delete it as root to try again. |
| `~/printer_data/config/vo_bed_soak/` | [Bed soak test](tools.md#bed-soak-test) runs. Uninstall keeps them. |
| `~/printer_data/config/vo_shaketune/` | [Shake&Tune](tools.md#shaketune) results. Uninstall keeps them. |
| `~/printer_data/config/vo_chopper_tuning/` | [Chopper tuning](tools.md#chopper-tuning)'s previous and default settings and its reports. Uninstall keeps them. |
| `~/printer_data/config/vo_phase_correction/` | [Phase correction](tools.md#phase-correction)'s profile and reports. Uninstall keeps them. |
| `~/.cache/valve-oil/phase-correction/` | Working files of a running phase correction measurement, removed when it ends. |
| `~/printer_data/.vo_qidi_update_folder/` | A copy of QIDI's update folder files for the printer's QIDI firmware, which puts them back after QIDI's Offline Update empties `/home/qidi/update`. See [QIDI's update folder is empty](troubleshooting.md#qidis-update-folder-is-empty). Uninstall removes it. |
| `~/printer_data/.vo_skip_box_rfid_read` | The boot ID while an install runs. QIDI's start-up Box RFID read is skipped while it's there, and runs again at the next Klipper start. The install removes it when it ends, and after a reboot it skips nothing. |
| `~/printer_data/valve_oil/filaments.db` | The [filament library](qidi-box.md#the-filament-library), with your own and edited filaments. Install and update replace only Valve Oil's filaments in it, and uninstall leaves it. It's in the install's backups and the support bundle. |
| `~/printer_data/valve_oil/qidi-filaments.json` | A copy of the filament library in QIDI's format, which QIDI's touchscreen reads instead of QIDI's own filament files. |
| `~/printer_data/.vo_removed_filaments.json` | Earlier releases' record of the filaments taken out of QIDI's list. The first install with the filament library brings them into the library and removes the record. |
| `~/printer_data/logs/vo_rfid_*.json` | [Spool tag reports](qidi-box.md#spools-that-dont-read). |
| `~/printer_data/logs/vo_box485.log`, `vo_box485_report.json`, and `~/printer_data/.vo_box485_salt` | Written only when [RS-485 Box hardware](qidi-box.md#rs-485-boxes) is detected or `VO_RS_BOX_REPORT` runs. |
| DNS (Max 4 `01.01.06.03` only), package sources, `xl2tpd`, `bluetooth`, `/etc/profile.d/valve-oil-adb-usb-only.sh`, `/etc/ssh/sshd_config.d/vo-limits.conf`, `algo_app`, `rockchip.service`, touchscreen images, `/etc/default/cpufrequtils` | The [OS optimizations](install.md#os-optimizations). `algo_app` is [QIDI's AI detection](settings.md#qidis-ai-detection). |
| `/usr/local/lib/vo-zram-swap/` and `/etc/systemd/system/vo-zram-swap.service` | The [zram swap](install.md#zram-swap). Only with the OS optimizations, and only on QIDI's kernel build. |
| Boot partition, `~/printer_data/vo_system_backups/boot-partition-<id>.img`, and `~/printer_data/.vo_boot_logo.json` | Valve Oil's [boot logo](install.md#the-touchscreen-at-boot) in place of QIDI's. Only the logo images change, with their checksums where the partition keeps them, shrunk on the Q2's 480x272 touchscreen. Where the touchscreen is another size, the partition isn't written. The original partition is saved first, with a record of it, and uninstall writes QIDI's logo back. A write that fails is undone, and one that can't be undone is put back by the next install or uninstall. |
| `/etc/systemd/system/vo-boot-animation.service` | The [boot animation](install.md#the-touchscreen-at-boot), until the touchscreen app starts. |
| `/etc/update-motd.d/10-valve-oil-header` and `/etc/default/armbian-motd` | The [SSH login message](install.md#the-ssh-login-message). The second file switches off QIDI's banner without changing QIDI's files. Uninstall removes both. |
| `/etc/systemd/system/vo-screen.service` | The [VO screen](vo-screen.md), Valve Oil's touchscreen app, run as `qidi` by `vo-services`. It restarts when an install brings a new `vo-services`. |
| `/etc/systemd/system/vo-screen-fallback.service` | Shows that the VO screen stopped when it [keeps stopping](vo-screen.md#if-the-vo-screen-keeps-stopping), and writes why to `/run/vo-screen-fallback.json`, which a restart clears. |
| `/usr/local/lib/vo_screen_check.py` and `/etc/systemd/system/qidi-client.service.d/vo-screen.conf` | The check the VO screen and QIDI's app each run before they start, so QIDI's app doesn't start while the VO screen is installed. It also draws the fallback screen. Without the check, QIDI's app starts. |
| `~/printer_data/.vo_screen.json` | The touchscreen app an earlier release let you keep. The next install or update removes it and puts the [VO screen](vo-screen.md#which-app-is-on-the-touchscreen) on. |
| `/etc/udev/rules.d/99-vo-screen-backlight.rules` | Lets the VO screen set the touchscreen's brightness. |
| `/etc/udev/rules.d/99-vo-usb-tag-reader.rules` | Lets Klipper open a [USB tag reader](usb-tag-reader.md). A reader plugged in during the install needs plugging in again once. |
| `vo-box-monitor` service and `/etc/udev/rules.d/99-vo-box-monitor.rules` | The [Box monitor](qidi-box.md#connecting-disconnecting-and-moving-boxes), which writes `box.cfg` for the USB Boxes connected and restarts Klipper for them while the printer is idle. Its records are `~/printer_data/.vo_box_numbers.json`, `.vo_box_monitor.json`, and `.vo_box_cfg.previous`. It also keeps `MCU_ID.cfg` naming the mainboard and removes `printer-*.cfg` backups, as [QIDI's touchscreen app did](install.md#what-qidis-touchscreen-app-still-does). |
| `vo-qidi-agent` service | Does [what QIDI's touchscreen app did in the background](install.md#what-qidis-touchscreen-app-still-does): records print progress and where the toolhead is for power-loss resume, restarts Klipper after the errors the app resumed from and resumes a print that was printing, saves the number of USB Boxes, writes the thumbnails of `.gcode.3mf` prints, and announces the printer to QIDI Studio. It also keeps the camera capturing every frame while a print with a timelapse runs. |
| `/usr/local/lib/valve-oil/vo-services` | The program the `vo-qidi-block`, `vo-remote-screen`, `vo-qidi-agent`, `vo-addons`, `vo-filaments`, `vo-status`, `vo-ssh-console`, and `vo-screen` services run. Uninstall removes it. |
| `vo-qidi-block` service | [Keeps the printer off QIDI's servers](settings.md#qidis-cloud). Points the names of QIDI's servers, and of the third-party services QIDI's software uses, nowhere in a block of `/etc/hosts`, refuses connections to their addresses, and keeps QIDI's `frpc.service` stopped. Uninstall removes the block. |
| `vo-usb-mount` service and its udev rules | Mounts a USB drive at `~/printer_data/gcodes/USB` once when it's connected, in place of QIDI's `makerbase-automount`. Uninstall puts QIDI's mounter back. |
| `/sbin`, `/bin`, `/lib`, and `/sbin.valve-oil-<date>` (or `/bin.`, `/lib.`) | Only where a folder has replaced one of these links. The install moves the folder aside and puts the link back. Uninstall doesn't undo it. See [The files the printer starts from](install.md#the-files-the-printer-starts-from). |
| `dosfstools` package | Installed from the touchscreen app's own copy when `mkfs.fat` is missing, so **Format External Storage** doesn't break `/sbin`. Uninstall leaves it installed. |

## Updates and firmware

| What | Change |
|---|---|
| `/etc/systemd/system/vo-auto-update.{service,timer}` | The [update check](install.md#automatic-updates), hourly, at low priority on CPUs 0 and 3, away from Klipper. It installs anything only with automatic updates on, and an install or board update it starts runs at normal priority on every CPU. |
| `~/printer_data/.vo_auto_update_enrolled` | There while automatic updates are on. |
| `~/printer_data/.vo_experimental_updates` | There while [experimental updates](install.md#experimental-updates) are on. |
| `~/printer_data/.vo_auto_update_settings.json` | The [update window](install.md#update-window). |
| `/etc/localtime` and `/etc/timezone`, set with `timedatectl`, and `~/printer_data/.vo_time_zone.json` | The printer's [time zone](settings.md#time-zone), which the first install sets while the printer is on UTC. The record keeps the zone the printer had before, which uninstall puts back, and its presence stops installs from setting the zone again. |
| `~/printer_data/.vo_clock.json`, and `uiSettings.general.timeFormat` in Moonraker's `fluidd` database namespace | The printer's [clock](settings.md#clock). Fluidd's own time format holds it, and Valve Oil sets it to 12-hour where the time zone's country uses a 12-hour clock. The record says whether the clock still follows the time zone and what Valve Oil set, which uninstall takes back. |
| `~/printer_data/config/vo_state.json` and `vo_state.yaml` | What Valve Oil installed and changed, which updates, uninstall, and `restore.sh` read. Both hold the same record, and `vo_state.yaml` is the one earlier releases read. Uninstall removes both. |
| `~/printer_data/config/vo_auto_update_state.json` | The installed build and the last one the update check found. |
| `~/printer_data/.vo_update_lights_hold.json` | Keeps the [chamber light](install.md#the-chamber-light) off after an automatic update that started with it off. |
| `~/printer_data/.vo_probe_offset_reset.json` | That the installer checked the probe's Z offset, and, when it [reset it](print-start.md#the-probes-z-offset), the old and new values and whether you've acknowledged it. |
| `~/printer_data/.vo_status.json` (and its `.vo_status.lock`), `.vo_progress.json`, `.vo_update_check.json`, `.vo_board_admission.json`, and `.vo_install_started` | What's waiting, each board's firmware, the progress of the install running now or the last one, and what the last board reads found. |
| `~/printer_data/.vo_install_screen` | There while an install shows [Installing Valve Oil](install.md#the-touchscreen-during-an-install) on the touchscreen. |
| `~/printer_data/.vo_system_ledger.json` | A copy of what Valve Oil recorded about the system before changing it, outside the config folder, so uninstall can still undo those changes after a QIDI update replaces the config folder. |
| `~/printer_data/.vo_system_journal.json`, `.vo_system_journal.json.set-aside-<time>`, and `.vo_system_ledger_migration.json` | System changes a run is part way through, so the next run can finish or undo them; changes a run couldn't undo, kept for a support report; and an older release's system record being moved to the current one. |
| `~/printer_data/.vo_thr_firmware_backups/`, `.vo_mainboard_firmware_backups/`, `.vo_box_firmware_backups/` | Each board's reads, and QIDI's firmware from before Valve Oil first [flashed it](firmware.md), for `restore` and `rescue`. |
| `~/printer_data/.vo_box_firmware_holds.json` | Boxes put back on QIDI's firmware with `./box-firmware.sh restore`, kept there until the next release. |
| `~/printer_data/logs/vo_thr_firmware.json`, `vo_mainboard_firmware.json`, `vo_box_firmware_box<N>.json` | The report of a board Valve Oil [doesn't support yet](install.md#boards-valve-oil-doesnt-support-yet), with its prefilled support link. |
| `~/printer_data/logs/vo_input_shaper_thr_flash.json` | The input shaper calibration from when Valve Oil last flashed the THR, so Fluidd can ask for a new one. |
| `/etc/systemd/system/vo-thr-firmware.service`, `/etc/systemd/system-generators/vo-thr-catch`, and `/usr/local/lib/vo_thr_catch*` | Finish a [THR flash that was interrupted](firmware.md#if-a-thr-flash-is-interrupted) at the next startup. They do nothing unless a flash didn't finish. |
| `~/printer_data/.vo_thr_firmware_pending.json`, `.vo_mainboard_firmware_pending.json`, `.vo_box_firmware_pending.json` | A board flash that started and didn't finish. The next installer run finishes it before anything else. |
| `/etc/systemd/system/vo-firmware-update.service` | Runs a [QIDI firmware update](install.md#qidi-firmware-updates) apart from the session that started it, and continues it after a power loss. |
| `~/printer_data/.vo_firmware_update_pending.json`, `.vo_firmware_update.lock`, `.vo_install_answers.json`, `.vo_carried_system_ledger.json`, and `.vo_firmware_update_result.json` | A QIDI firmware update that's running or waiting to finish, the answers and system record its install carries across QIDI's package, and how the last one ended. Every other installer command refuses to run while one is pending, except a board's rescue. |
| `~/.cache/valve-oil/firmware-update/` | QIDI's firmware package while it downloads, and the update's logs. |
| `~/update/` and QIDI's system package (`qd-max4-system`, `qd-plus5-system`, `qd-q2-system`, `qd-q2c-system`) | Replaced and installed by a QIDI firmware update, as QIDI's updater does. A backup of the config folder is saved first, and your config changes, saved calibration, and `saved_variables.cfg` go back afterwards. |
| `~/printer_data/logs/valve-oil-<run>-<time>.log` | The [log](install.md#logs) of each install, update, uninstall, backup restore, and USB installer session. The newest 10 are kept. |
| `~/.cache/valve-oil/auto-update/` | A Valve Oil release while it downloads. |

## USB installer

Each release publishes `valve-oil-usb-<version>.zip` for a FAT32 drive. It holds one zip per printer in `QD_Update/`, which QIDI's **Firmware → Offline Update** installs, and a `valve-oil/` folder with the Valve Oil bundle and each printer's target QIDI firmware package. Every QIDI file on the drive is pinned by size and SHA-256.

QIDI's app installs the printer's zip as a firmware update. The package in it installs no files. It puts QIDI's own update files back in `~/update`, copies the bundle from the drive, and starts the installer in the background, which takes the touchscreen over.

The VO screen's **Install from USB drive** asks `vo-status` to run the installed release's `bootstrap.py usb-start`. It checks the zip, copies the bundle from the drive the same way, and starts the same installer, without QIDI's app or `dpkg`, and leaves `~/update` alone.

| What | Change |
|---|---|
| `valve-oil-usb-handoff` | The hand-off package. The installer removes its `dpkg` record afterwards. |
| `~/.cache/valve-oil/usb/` | The bundle while it's unpacked, and what the hand-off did with `~/update`. |
| `/run/valve-oil-usb/` | The launcher and its starting screen while the USB installer starts. Removed when it stops. |
| `/etc/sudoers.d/valve-oil-usb-install` and `/etc/tmpfiles.d/valve-oil-usb-install.conf` | Passwordless `sudo` for `qidi` while the USB installer runs. Removed when it stops, or at the next boot if the power is lost first. |
| `~/printer_data/logs/valve-oil-usb-<time>.log` and `valve-oil-install.log` on the drive | The USB installer session's log, copied to the drive before the finish or failure screen shows. |
| `~/printer_data/logs/valve-oil-usb-handoff.log` | What the hand-off did. When it fails before the installer starts, it's copied to the drive as `valve-oil/logs/valve-oil-usb-handoff-<time>.log`. |

## What uninstall does

Uninstall first puts QIDI's firmware back on the THR, the mainboard, and the USB Boxes that run Valve Oil's, as `./thr-firmware.sh restore`, `./mainboard-firmware.sh restore`, and `./box-firmware.sh restore` do. The QIDI firmware version Valve Oil installed stays.

It then turns automatic updates off and removes Valve Oil's macros, modules, services, add-ons with their settings, Valve Oil UI, this project's Fluidd, and Valve Oil's Klipper, and restores every QIDI file above. QIDI's Fluidd, QIDI's Klipper, and QIDI's touchscreen app come back, with QIDI's firmware updates on the touchscreen, the app's own handling of `box.cfg` and USB drives and its background work, and QIDI's MQTT in Moonraker. QIDI's LAN only mode stays on until it's turned off on the touchscreen, and its AI detection settings stay off until they're turned on. A touchscreen app that has since been replaced or changed is left as it is. It asks before undoing the OS optimizations. Files you changed after installing are kept and listed. Installing again afterwards counts as a new install. It can't run while a QIDI firmware update is unfinished.

It leaves:

- The filaments Valve Oil added to QIDI's filament list, since Box slots may use them. QIDI's filaments taken out for being above the nozzle's limit go back.
- Values QIDI's own configuration has for the printer's firmware, such as `query_cycle` 10.
- The `/sbin`, `/bin`, and `/lib` links an install repaired, and `dosfstools`.
- The board firmware backups and reports, the installer's logs, `~/.cache/valve-oil/`, the configuration backups, and `~/valve-oil/`.
