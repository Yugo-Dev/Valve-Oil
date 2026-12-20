# Valve Oil UI

The project's own web interface for the printer, served at `http://<printer>/valve-oil/` beside Fluidd. Operator docs are in [`docs/valve-oil-ui.md`](../docs/valve-oil-ui.md).

Vite, React 19, TypeScript, and Tailwind CSS 4. It talks to Moonraker over its JSON-RPC websocket on the same origin, so it needs no configuration on the printer.

## Develop

```sh
cd ui
npm ci
npm run dev:fake                       # fake Moonraker on :7125, serving dist/ at /valve-oil/
npm run dev                            # http://localhost:5173/?moonraker=localhost:7125
```

`?moonraker=<host:port>` points the dev server at any Moonraker, the fake or a printer, and is remembered in development builds. Production builds always use the page's own origin.

The fake Moonraker (`dev/fake-moonraker.mjs`) models a Max 4 on firmware 01.01.07.01 with two Boxes. It simulates printing, temperatures, Box loads and unloads, Valve Oil's timed Box heat (`vo_box_heat`), and the commands the UI sends. Pause turns the nozzle off, as QIDI's does, and Resume heats it back up and purges for 8 seconds before printing, reporting `vo_pause_timeout.resuming` meanwhile. A print started from it runs a Max 4 print start with a Box load first, reporting `vo_start_stages` for 4 seconds a stage. Pick a starting state with `--scenario`:

| Scenario | State |
|---|---|
| `printing` | A two-color print at 62% using 1B and 2B, with Box 1 heating on a timer. `VO_BOX_SLOT_EJECT` ejects another slot's filament in 3 seconds |
| `idle` | Ready, with print history and a printer warning |
| `box-busy` | A Box load running |
| `box-failed` | A Box unload paused on `QDE_004_008` |
| `stranded` | Filament stuck between the hub and the toolhead |
| `external-box` | Two Boxes, the hub clear, and the external spool's filament at the toolhead while QIDI still records 1B as loaded |
| `external-start` | A two-color print paused at its start to ask whether to print every filament from the external spool, with the external spool's filament at the toolhead and the hub clear. Resume clears the question, turns Use QIDI Box off for the print, and prints after heating and purging. Cancel clears it and leaves the Box on. Use QIDI Box comes back on when the print ends |
| `no-box` | No QIDI Box, the external spool loaded; a load waits 8 seconds for filament at the toolhead |
| `runout` | The `printing` print paused because 1C, T2's PETG slot, ran out. The printer offers 2D, which holds the same filament, then the external spool. `VO_RUNOUT_CONTINUE` continues from one of them after heating and loading for 8 seconds, `VO_RUNOUT_FAIL` makes the next one fail as a load QIDI couldn't finish, and `VO_RUNOUT_REFILL` puts a new spool in 1C, which is then offered too. Resume with 1C still empty stays paused on `QDE_004_005` |
| `tangled` | The same print paused because the Box couldn't feed 1C (`QDE_004_013`), with its filament still at the toolhead and 1C marked Tangled. The printer offers only 2D. Resume carries on from 1C and clears its mark, `VO_BOX_TANGLE_CLEAR SLOT=<n>` clears a slot's mark, and Load of a Tangled slot is refused |

`VO_BOX_RFID_WRITE` and `VO_BOX_RFID_TEST` write and scan made-up spool tags: 1A holds a QIDI tag, 1D (an empty slot, so the Box turns its spool) and 2C blank tags, 2A Elegoo data, and 2D a locked tag; 1B and 1C have none.

It also stands in for Valve Oil's status service at `/vo-status/api`, which feeds the Updates screen. Pick its state with `--updates` (with only `--updates` given, the printer starts `idle`):

| Updates scenario | State |
|---|---|
| `none` | Nothing waiting, automatic updates on, every board up to date |
| `release-off` | A Valve Oil release waiting, automatic updates off |
| `firmware-printing` | QIDI firmware, THR firmware, and a release waiting, held back by a print (switches the printer to `printing`) |
| `boards` | A Box with a bootloader Valve Oil doesn't support (with **Report this board**), a Box kept on QIDI's firmware, and a mainboard not read |
| `running` | Update now installing QIDI firmware, the THR, and a release; Moonraker and the status service go away for 15 seconds, then Klipper restarts |
| `failed` | The last update failed with its log, and the last check failed; the next Update now fails once more |
| `interrupted` | An automatic update stopped part way, with firmware still waiting |
| `refused` | A release waiting; the first Update now is refused (409) because an update check holds the installer lock with a heater on, and stays unavailable for 20 seconds |
| `firmware-failed` | A QIDI firmware update kept after it failed while installing QIDI's package; **Continue the update** carries it on |
| `firmware-rescue` | A QIDI firmware update kept after a mainboard write couldn't be verified; Update now waits for `./mainboard-firmware.sh rescue` |
| `closed-loop` | After a firmware update that left the Max 4's closed-loop drivers on their firmware |
| `thr-waiting` | QIDI firmware waiting, with the THR and mainboard updated after it in the same update |
| `reinstall` | Valve Oil's installed files are missing or changed, so the installed release waits to be installed again |
| `dev` | A dev prerelease whose update check failed, which the screen leaves out |
| `absent` | No status service (404), as on a printer without it |
| `check-finds` | Nothing waiting; **Check now** finds a Valve Oil release after 4 seconds |
| `check-fails` | The next **Check now** ends after 4 seconds without checking, as when another installer run holds the lock |
| `uninstall-fails` | The next **Uninstall** stops partway with its output. Any other scenario's uninstall runs for about 15 seconds, with the service gone for 6 of them, then answers the status service and `version.json` with Fluidd's page, as nginx does once Valve Oil UI is removed |

Every scenario sends `update_now`, `check.next_at`, `check.running` and `check_now` (**Check now** runs for 4 seconds and publishes a check), `job.run_id`, `run.firmware_update` and `run.can_continue`, `pending[].reinstall`, and `boards[].waiting_for_firmware_update`, `release.channel` and `release.commit`, and `support.issue_url` as the service does, answers `GET /vo-status/api/support-bundle` with an empty zip, and the printer warnings Klipper would report for it (with **Details** and **Open a support issue** links).

Switch at runtime from the console with `VO_UPDATES NAME=<scenario>`. **Update now** runs the same simulated update from any of them. `npm run dev` proxies `/vo-status`, `/vo-addons`, `/vo-filaments`, `/vo-remote-screen`, and `/vo-ssh-console` to `VO_PRINTER` (default `http://localhost:7125`), so point both at the same place, for example `VO_PRINTER=http://192.168.1.166 npm run dev` with `?moonraker=192.168.1.166`.

The fake is split by feature: `dev/fake-moonraker.mjs` is the core (printer state, the Box, Valve Oil's status service, scenarios) and each `dev/fake/*.mjs` adds one screen's methods, G-code, routes, and objects (see `dev/fake/README.md`). Their options:

| Option or command | What it does |
|---|---|
| `--scenario bed-soak` | Starts with a bed soak test running, 20 times faster than on a printer |
| `--scenario bed-dry`, `VO_BED_DRY TEMP=<40-100> HOURS=<1-24>`, `VO_BED_DRY_STOP` | Home's Dry (`vo_bed_dry`). The scenario starts with filament drying at 70 °C and 5 h 40 min left. `VO_BED_DRY` homes and moves for about 4 seconds, then heats the bed and the chamber, held to 65 °C. Stop, the time running out, the bed turned off, or a Klipper restart ends it, and print starts and `G28` are refused while it runs |
| `--gcode-kbps <n>` | Slows G-code downloads so the preview's progress shows |
| `--resumed` | Runs the `printing` scenario as QIDI's power-loss resume leaves it, printing QIDI's copy of the file in `~/printer_data/.cache/`, which Moonraker has no metadata for and won't serve, after the interrupted job of the original |
| `--filaments <state>`, `VO_FILAMENTS NAME=<state>` | Valve Oil's filament library service (`/vo-filaments/api`) for the Filaments page and the Box pickers, with QIDI PEEK-CF beyond the Max 4's nozzle: `migrated` (the default: QIDI PLA Matte edited, Bambu ABS edited before Valve Oil's values changed, the operator's Fennec PETG Pro saved on 1D, a retired filament, and the migration report not yet dismissed), `fresh` (Valve Oil's filaments only), `nothing` (a report that found nothing to import), `absent` (404, as without the service) |
| `--addons <state>`, `VO_ADDONS NAME=<state>` | The add-ons service: `none`, `installed`, `linking`, `busy`, `foreign`, `failed`, `absent` |
| `--diagnostics <scenario>`, `VO_DIAGNOSTICS NAME=<scenario>` | System → Diagnostics' fault check (`/vo-status/api/diagnostics`): `found` (the default: a Box step clock the installed release fixes and a QIDI error code), `clean`, `partial` (only the newest part of a large log read), `failed`, `idle` (no check run yet), `absent` (404, an older Valve Oil). A check runs for about 3 seconds |
| `--phase-correction <state>`, `VO_PHASE_CORRECTION_STATE NAME=<state>` | Tune → Motion's Phase correction card, on a Plus 5's X and Y motors: `ready` (the default: calibrated and on, with a calibration and a verification report), `off`, `uncalibrated`, `setup-changed` (stepper_y's driver changed since calibration), `unavailable` (QIDI's Klipper). A motor that's on has no angle until X and Y are homed. Calibrate and Verify run for about 20 and 30 seconds, rewriting `progress.json` after each point or run, then save the fixture report from `src/components/tune/fixtures/phase_correction/`. Stop (`printer.vo_phase_correction.stop`) ends one after its current run. `VO_PC_FIXTURES=<folder>` serves other reports |
| `--chopper-tuning <state>`, `VO_CHOPPER_TUNING_STATE NAME=<state>` | Tune → Motion's Chopper tuning tool and Full calibration's chopper step, on a Plus 5's TMC2240 X and Y motors: `tuned` (the default: stepper_x tuned and stepper_y kept, with two tune reports and a verification), `stock`, `changed` (stepper_x's registers match no result), `unsupported` (as on a Max 4 or Smart 5, where the tool doesn't show). Tune and Verify run for about 20 and 6 seconds, rewriting `progress.json` after each run, then save the fixture report from `src/components/tune/fixtures/chopper_tuning/`. Stop (`printer.vo_chopper_tuning.stop`) ends one after its current run |
| `--probe-offset-reset`, `VO_PROBE_OFFSET_RESET [FROM=-0.12] [TO=-0.05]` | The installer having reset the probe's Z offset (`vo_probe_offset_notice`), from -0.120 mm to -0.050 mm unless given, not yet acknowledged. Every screen shows the dialog, and starting a print is refused, until `VO_PROBE_OFFSET_ACKNOWLEDGE` |
| `--user-macros none\|some` | The operator's own macros (`vo_user_macros`) for Control → Macros and the macro editor. `none` (the default) has no `vo-user-macros.cfg`; `some` has NOZZLE_BRUSH (G-code with a variable and a parameter), WARM_UP (built from steps), and BROKEN, which doesn't load. Saving writes the file and `VO_USER_MACROS_RELOAD` loads it, failing a section with unbalanced Jinja, a name that is already a command, or a name given twice. Running one echoes its lines, and it's refused while a print runs or is paused |
| `--lan-mode 0\|1\|none` | QIDI's LAN only mode off, on, or missing |
| `--wifi <scenario>`, `VO_WIFI NAME=<scenario>` | Settings → Network (`/vo-status/api/wifi`, `/vo-status/api/wifi-power`) and Settings → Password (`/vo-status/api/password`): `wifi` (the default: on Wi-Fi, networks with a colon and quotes in their names), `ethernet` (on Ethernet, Wi-Fi not connected), `off` (on Ethernet, Wi-Fi turned off), `no-adapter`, `root-refused` (the scan and a password change fail as `systemd-run` can't start them as root), `absent` (404, an older Valve Oil). A scan runs for about 3 seconds and is refused during a print. A join takes about 5 seconds, and every network's password is `valve-oil-1`. Neighbours turns out to be out of range and ☕ Kitchen never answers. On Wi-Fi the printer stops answering the Wi-Fi requests while it joins, as a page that reaches it over Wi-Fi loses it. Wi-Fi turns off only on Ethernet, and about 3 seconds after it's turned on it's connected. The `qidi` password starts as `qiditech`, and a change takes about a second |
| `--klipper <state>`, `VO_KLIPPER_STATE NAME=<state>` | Valve Oil's Klipper in the status service's answer: `ok` (the default) or `changed` (the files no longer match what was installed, with the printer warning) |
| `--screen <state>`, `VO_SCREEN_STATE NAME=<state>` | What runs on the touchscreen, for **Settings → Touchscreen**: `vo` (the VO screen, the default), `fallback` (the fallback screen up because the VO screen kept stopping, with its last error), `unsupported` (the same for a panel it doesn't support), `not-installed` (QIDI's app, as partway through an install), `retry-fails` (the fallback screen up, and the next **Try again** fails and brings it back), `absent` (a status service without it). **Try again** runs for 3 seconds and is refused during a print |
| `--spoolman` | Loads Moonraker's `spoolman` component with made-up spools. Without this flag, connect it from **Settings → Add-ons** using `http://127.0.0.1:7125/spoolman` (or your fake's port). Any other address simulates an unreachable server. |
| `VO_SPOOLMAN_TAG SLOT=<n> [TAG=<name>]` | A QIDI read of a slot's spool tag, as vo_box_rfid reports it, for the Spoolman card's slot spools. A tag the fake hasn't given a spool clears the slot's spool and lists it as a new spool; `a1` and `b1` are 1A's and 1B's tags |
| `VO_TAG_READER NAME=<state>` | The USB spool tag reader on the external spool (`vo_usb_tag_reader`): `none` (the default: no reader plugged in), `ready` (plugged in, nothing read yet), `applied` (a tag set the external spool to Generic PLA), `unrecognized`, `printing` (a tag held to it during a print), `incomplete` (a tag taken away before it was read). Every state but `none` names an ACS ACR1552U reader |
| `--power-loss [layer]`, `VO_POWER_LOSS [LAYER=32] [FILE=<path>]` | A print cut off by a power cut, for Home's **Print interrupted**: the printer starts idle with an interrupted job on top of history and QIDI's recorded layer (32 unless given). The command cuts the power at any time, stopping a running print and restarting Klipper. **Resume print** (`printer.print.power_off_print`) prints the file from that layer, and **Discard** (`server.history.update.one_job_id`) marks the job cancelled |
| `--ssh <state>`, `VO_SSH NAME=<state>` | System → **SSH console**'s service (`/vo-ssh-console/ws`), with a made-up shell that marks its prompt as Valve Oil's bash integration does, runs a handful of commands with canned output (`help` lists them), follows `klippy.log` with `tail -f` until Ctrl+C, draws a full-screen `top` until `q`, and asks for the password on `sudo`. Sign-in takes the fake's `qidi` password (`qiditech` until changed under Settings → Password); three wrong ones make it wait 30 seconds. `normal` (the default), `full` (four shells already run), `absent` (connections close before any message, as without the service) |
| `--ssh-lock-seconds <n>`, `--ssh-detach-seconds <n>` | Shortens the console's lock after no typing (1800) and how long a shell outlives its page (600) |
| `VO_SSH_LOCK`, `VO_SSH_RESTART` | Locks every console shell now; ends every shell, as an update restarting the service does |
| `VO_PAUSE_REASON REASON=<reason> [STEP=<step>]` | Pauses the print as one that paused on its own, with `vo_load_alert`'s reason for Home's pause card: `external_runout`, `reload_failed`, `box_step` (with QIDI's Box step, such as `EXT_CUT`), `step_loss`, or `paused_by_print`. Resume and cancel clear it |
| `VO_KLIPPY_SHUTDOWN [SECONDS=30]` | Shuts Klipper down for a while, for the stop screen |
| `--install ssh\|usb\|automatic`, `VO_INSTALL ORIGIN=<origin>` | Runs an install's steps, as the installer publishes them, for the Updates screen's steps, the banner, and the installer logs |
| `--install-fail <step>`, `--install-interrupt <step>`, `VO_INSTALL FAIL=<step>` or `INTERRUPT=<step>` | Stops that install at that step (1-based), failed or interrupted |
| `--accel <state>`, `VO_ACCEL NAME=<state>` | Tune → Motion's live accelerometer at `/vo-status/live` (`dev/fake/accel.mjs`): `live` (the default: a Max 4 toolhead's modes and the hotend fan, ten spectra and traces a second), `unavailable` (no accelerometer), `absent` (no websocket, as an older Valve Oil; flag only), or `idle` (paused as after 10 idle minutes, until **Resume**; command only). **Tap test** hears a knock after 2 to 3 seconds, and `VO_ACCEL TAP=none` makes the next one hear none and end after 15 seconds. **Hold** runs `VO_SHAKETUNE_HOLD`, which follows the slider over the socket and stops when its viewer leaves. A print stops the stream until it ends |
| `--accel-idle <seconds>` | Pauses an idle stream after this long instead of 10 minutes |

The G-code files it serves are generated: OrcaSlicer-style `.gcode` and QIDI Studio-style `.gcode.3mf`, with objects, feature types, retractions, fan changes, and a tool change, and the printing scenario moves through the file. It also has a `config` folder, logs, history, Valve Oil's Shake&Tune (its five commands run for a few seconds each and save made-up results, a result of each tool is there from the start, and the input shaper and belts sweep 8 times faster than on a printer, tagging the live view's frames with the frequency, while vibrations and the axes map step through their measurements), a job queue, timelapse videos, cameras, services, the touchscreen stream at `/vo-remote-screen/ws`, the SSH console's service at `/vo-ssh-console/ws`, bed meshes, and the add-ons service.

`npm run build` writes `dist/`, which the fake serves at `http://localhost:7125/valve-oil/`, the same layout as the printer.

To try a build on a printer that already serves `/valve-oil/`, run `dev/sideload.sh qidi@<printer-ip>`. It builds the UI and swaps it into `~/vo-valve-oil-ui` without restarting anything or changing nginx. Open tabs pick it up on refresh. The next real install replaces it.

The VO screen's approved mockups, which the touchscreen app (`rust/crates/vo-screen`) is built to, are at `http://localhost:5173/dev/vo-screen/#home` under `npm run dev`. `dev/vo-screen/main.tsx` lists every screen. They use this stylesheet and its components, so a change to Valve Oil UI's look shows in them too.

## Look and layout

These hold for Valve Oil UI and the VO screen alike.

- A new screen or card layout gets a mockup in `dev/` first, in Valve Oil UI's dark theme, and the maintainer approves it before it's built. Offer a choice one piece at a time and recommend one option rather than laying out whole redesigns.
- New controls go on Home and in Valve Oil UI. Fluidd's fork gets no new features, and UI text never says Fluidd can't do something. Settings Fluidd shares (presets, cameras, macro categories) keep Fluidd's shape in Moonraker's database.
- No status dots beside labels or pills, no blinking indicators, and no Ready badge. State shows only when the printer isn't ready. The top bar names the printer model, not its address.
- Nothing jumps or rearranges as data loads or Klipper restarts. A card keeps its room (the camera's last shape, its row count, placeholders) instead of popping content in.
- Pages draw at once from the last printer snapshot, even a stale one, and buttons wait for Klipper to be ready. When Klipper isn't ready, the page stays up with a short notice instead of blanking.

## Translations

Valve Oil UI is in English, Spanish, Hungarian, Japanese, Russian, and Simplified Chinese. The browser chooses: the language picked in **Settings → General**, kept in this browser as `vo-language`, or else the first of the browser's languages the UI has. The printer only sends English, and text from it (printer warnings, Valve Oil's status service, the installer's steps, QIDI's Box errors, the console) is shown as it arrives.

Every message the UI writes is in `src/i18n/locales/<language>/<area>.json`, one file per area of the UI, as nested objects in i18next's JSON format. English is the source; the other languages have the same keys.

A build loads the messages the first page uses with it, and the rest with the first screen opened later (`scripts/messages-plugin.ts`). A message is the first page's when a module the first page loads names its key, or the fixed start of a key built from a template, as the check below counts a message as used. Every dynamic `import()` in `src/` waits for the rest, so a screen loaded later needs nothing more. The dev server and the tests load every message at once.

`src/i18n/preference.ts` owns language selection for both the app and the initial document. Vite inlines `document-language.ts` as a classic head script so browsers see the selected language before downloading the app or translation chunks. A deferred module or updating `lang` only after translations load is too late: Chromium can classify the empty shell as English and retain that decision. Browser translation stays enabled; switching languages and falling back after a failed translation download update `lang` to match the displayed UI.

```tsx
import { t } from '../i18n'
import { tr } from '../i18n/rich'

t('files.delete_title')                          // "Delete file"
t('files.deleted', { name })                     // "Deleted {{name}}"
t('files.selected', { count })                   // files.selected_one / _other in English; _one, _few, _many, _other in Russian
tr('updates.run_hint', { cmd: <code>./install.sh</code> }, { a: (c) => <a href={url}>{c}</a> })  // "Run {{cmd}}, then <a>check again</a>."
```

- `t()` is typed: a key English doesn't have doesn't compile. A key built at runtime needs `as MessageKey`, and its English messages must all start with the template's fixed part (`t(\`box.state.${state}\` as MessageKey)`), so the check counts them as used.
- Call `t()`, `tr()`, and `locale()` while rendering or when an action runs, never at module level: modules load before the language does. A list of options becomes a function that returns it.
- Switching language remounts the app, so every message is looked up again. Text already put in a store (a toast showing) stays in the language it was written in.
- Write whole sentences with `{{values}}` in them, never pieces joined in code, so a translation can order the words its own way. Counts go in `count`, which picks the plural form; Russian needs `_one`, `_few`, `_many`, and `_other`.
- Dates, times, and numbers use `locale()` (`date.toLocaleString(locale(), ...)`), the browser's own locale when it's in the language shown. Numbers keep `.` as the decimal point, as the printer and G-code do.
- Names and units are the same in every language: Valve Oil, Fluidd, Klipper, Moonraker, QIDI, QIDI Box, Spoolman, G-code, macro and object names, `mm`, `mm/s`, and `°C`.
- Text that isn't for reading, or reads the same in every language, takes an `i18n-ignore` comment on its line or the line before.
- Words used across the UI (Cancel, Save, Close, times, sizes) are in `common.json`.

`node scripts/check-i18n.mjs`, run by `npm run build`, fails on a message missing from a language or with other `{{values}}`, `<tags>`, or plural forms than English needs, on English written in JSX and in text props (`title`, `label`, `sub`, ...), `toast()`, `confirm()`, `prompt()`, and `new Error()`, on dates and times formatted without `locale()`, on `t()` at module level, and on English messages nothing uses.

To add a language, copy `src/i18n/locales/en/` to the language's code, translate it with the terms in [`src/i18n/GLOSSARY.md`](src/i18n/GLOSSARY.md), and add it to `LANGUAGES` in `src/i18n/preference.ts`. Translations and fixes to them are welcome as pull requests.

## Check

```sh
npm run typecheck
npm run lint      # React's hooks rules and no `any`, from eslint.config.js
npm test          # the logic ported from the Fluidd fork, with its tests, and the UI's own parsing, calculations, and printer commands
npm run build     # also runs the lint and scripts/check-i18n.mjs
```

`npm run typecheck` checks `src` with the browser's types only (`tsconfig.app.json`), so app code can't use Node's `process` or `NodeJS` types. The tests (`tsconfig.test.json`) also get Node's, and `vite.config.ts` and `scripts/` (`tsconfig.node.json`) get Node's and no DOM.

Tests run in Node. A component test that needs a document starts with `// @vitest-environment happy-dom` and renders with `render` from `src/test/dom.ts`, as `src/components/box/SlotPanel.test.ts` does.

A spec ported from Fluidd or its fork keeps its `__tests__` folder and file name (`src/qidi/__tests__/qidi-box.test.ts` is the fork's `qidi-box.spec.ts`), so it can be compared with the source. The UI's own tests sit beside the file they test (`fs.test.ts` beside `fs.ts`), and a screen's small files can share one, as in `src/components/system/system.test.ts`. Every function that builds a command for the printer needs a test of the exact text it sends, so it goes in a module that doesn't import `src/state/printer.ts`, which reads the page's address when loaded: `src/state/box-model.ts`, `src/state/preset-gcode.ts`, `src/components/control/gcode.ts`. A test that needs `runGcode` stubs `location` first, as `gcode.test.ts` does.

Numbers go into a command through the `gcode` template tag from `src/components/control/gcode.ts` (`` gcode`M104 S${target}` ``), which writes them in plain decimals. JavaScript writes 0.0000001 as `1e-7`, which Klipper reads as `1` and an E word. `runGcode` refuses a command with such a number, or with `NaN` or `Infinity`, except what the operator typed into the console or a macro's parameters.

## Layout

- `src/moonraker/client.ts`: websocket JSON-RPC client with reconnect.
- `src/App.tsx`: the shell: the left rail (a bottom bar with **More** on phones), the top bar (state, temperatures, Save config, notifications, theme, emergency stop), warnings, and Klipper's stop screen. Screens other than Home, the Box, and Updates are loaded when first opened.
- `src/lib/router.ts`: hash routes, `#/<screen>/<sub>/<path>`; tabs are sub-paths, such as `#/control/macros` and `#/files/config/printer.cfg`.
- `src/styles.css`: Valve Oil's brand tokens (from the USB installer and touchscreen screens) and the shared classes: `card`, `btn`, `choice`, `seg`, `pm`, `pill`, `tile`, `link-row`, `table`, `menu`. The theme follows the device by default; Settings can pin dark or light per browser. The top-bar toggle selects the opposite of the current colors as a manual choice.
- `src/components/ui.tsx`: shared controls: dialogs, `confirm()` and `prompt()`, segmented tabs, pill choices, − value + steppers, menus, hold-to-confirm buttons.
- `src/state/`: printer status (subscribed objects, batched updates, temperature history, console, all of `configfile.settings`), jobs, files and history, QIDI Box, warnings, add-ons, and `database.ts` for Moonraker's database. Anything Fluidd also stores goes in its `fluidd` namespace under Fluidd's own key and shape, so the two UIs agree; what only Valve Oil UI keeps goes in `valve_oil_ui`.
- `src/qidi/`: QIDI Box, printer-warning, Valve Oil status and add-ons, LAN only mode, bed soak, probe report, and Klipper health logic first ported from the Fluidd fork (`src/util/` there), with its tests. Valve Oil UI is now its source, so it can drift from the fork, which takes fixes only.
- `src/workers/`: the G-code preview's parser, ported from the fork with its tests, run in a Web Worker.
- `src/state/valve-oil.ts`: polls Valve Oil's status service for the Updates screen, and while an update runs, so the app keeps saying so while Moonraker is down for it.
- `src/screens/`: Home, Files (with the G-code preview and the config editor), Box, Control, Console, Tune, History, System, Settings, Updates. The Updates screen mirrors the Fluidd fork's Valve Oil settings section and uses its wording.
- `src/components/<screen>/`: each screen's pieces; shared ones such as the filament path, spools, temperature tiles, and the print dialog are directly in `src/components/`. The config editor is CodeMirror 6, loaded only when it opens.

## Release

`scripts/build_installer_bundle.py` runs `npm ci` and `npm run build` with `VO_UI_VERSION` set, zips `dist/` reproducibly, and pins its sha256 in the bundled `installer/package.yaml`. The build writes `version.json`, which open tabs poll so they reload after an update, `.gz` copies of scripts and styles for nginx's `gzip_static`, and `licenses.md` for the bundled npm packages.
