"""What the installed macros must hold that takes computing: moves checked against each printer's travel, cuts
compared with QIDI's, and rules that span every installed file. The order of commands inside a macro, and commands a
macro must never issue, are path contracts (openspec/contracts/gcode-paths/, scripts/check_gcode_paths.py)."""
from __future__ import annotations

import ast
import re
import shlex
import types
import unittest

from installer.tests.helpers import REPO_ROOT
from installer.tests.klipper.test_macro_call_graph import MACRO_ALIAS_RE, stock_and_installed_files
from installer.tests.printer_geometry import REAR_LIMITS, TRAVEL
from scripts.build_installer_bundle import validate_printer_macro_trees
from scripts.check_slicer_macros import iter_commands as iter_slicer_commands
from scripts.check_slicer_macros import iter_slicer_files
from scripts.klipper_macro_source import (
    PRINTER_MACRO_ROOT,
    extract_gcode_lines,
    installed_macro_files,
    iter_sections,
    load_package_manifest,
    parse_macro_definitions,
    strip_gcode_comment,
)

try:
    import jinja2
except ImportError:  # Klipper renders macros with Jinja2; the macro runs below need it.
    jinja2 = None


MAX4_MACRO_ROOT = PRINTER_MACRO_ROOT / "max4"
NEWEST_STOCK = {
    "max4": REPO_ROOT / "installer/stock/qidi-max4-defaults/firmwares/01.01.07.01",
    "plus5": REPO_ROOT / "installer/stock/qidi-plus5-defaults/firmwares/01.01.02.02",
    "smart5": REPO_ROOT / "installer/stock/qidi-smart5-defaults/firmwares/01.01.02.01",
    "q2": REPO_ROOT / "installer/stock/qidi-q2-defaults/firmwares/01.01.03.04",
}
# The Q2C runs the Q2's macro folder on its own stock config.
Q2C_STOCK = REPO_ROOT / "installer/stock/qidi-q2c-defaults/firmwares/01.01.03.04"


Q2_STOCK_XY_HOME = ('{% if "xy" not in printer.toolhead.homed_axes %}', "G28 X Y", "{% endif %}")


def _commands(text):
    return [line.split("#")[0].strip() for line in text.splitlines() if line.split("#")[0].strip()]


def _g1(line):
    """A G1 line's axis words as numbers."""
    return {word[0]: float(word[1:]) for word in line.split()[1:]}


def _moves(text):
    """Moves and acceleration changes, with `range` loops unrolled and each move's feed rate written out."""
    lines, unrolled = _commands(text), []
    while lines:
        loop = re.fullmatch(r"\{% for \w+ in range\((\d+)\) %\}", lines[0])
        if loop:
            end = lines.index("{% endfor %}")
            unrolled += lines[1:end] * int(loop.group(1))
            lines = lines[end + 1:]
        else:
            unrolled.append(lines.pop(0))
    moves, feed = [], None
    for line in unrolled:
        words = line.split()
        if re.fullmatch(r"G[0-3]", words[0]):
            feed = next((word[1:] for word in words[1:] if word.startswith("F")), feed)
            moves.append(" ".join([*(word for word in words if not word.startswith("F")), f"F{feed}"]))
        elif words[0] == "M204":
            moves.append(line)
    return moves


# The front-left corner QIDI's Q2 slicer profile keeps clear for the cutter; the stock config does not say it.
Q2_CUTTER_CORNER_X = 11
Q2_CUTTER_CORNER_Y = 16


class MacroContractTests(unittest.TestCase):
    def setUp(self):
        files = installed_macro_files("max4")
        self.macros, duplicates = parse_macro_definitions(files)
        if duplicates:
            self.fail("Optimized macro duplicate definitions are invalid for this test.")

    def test_probe_signal_check_cannot_issue_motion_heating_or_calibration_commands(self):
        gcode = self._macro_gcode("VO_TEST_PROBE")
        commands = set(re.findall(r"^\s*([A-Za-z_][A-Za-z_0-9]*)(?=\s|$)", gcode, re.MULTILINE))
        self.assertTrue(commands)
        self.assertLessEqual(
            {command.upper() for command in commands},
            {"_VO_TEST_PROBE"},
        )

    def test_chamber_heating_sets_and_waits_within_the_printer_chamber_limit(self):
        # The limit applies to the target and to the temperature waited for, so a start cannot stall.
        cap = 'printer["gcode_macro _vo_printer"].chamber_max_temp|default('
        self.assert_ordered(
            self._macro_gcode("VO_WAIT_CHAMBER"),
            "{% set target = params.S|default(0)|float %}",
            "{% set minimum = params.MINIMUM|default(0)|float %}",
            "{% set chamber_max = " + cap + "none) %}",
            "{% if chamber_max is not none %}",
            "{% set target = [target, chamber_max|float]|min %}",
            "{% set minimum = [minimum, chamber_max|float - 3]|min %}",
            "{% endif %}",
            "{% set wait_target =",
            "SET_HEATER_TEMPERATURE_SCALED HEATER=chamber TARGET={target}",
            'TEMPERATURE_WAIT SENSOR="heater_generic chamber" MINIMUM={wait_target}',
        )
        self.assert_ordered(
            self._macro_gcode("_VO_STAGGERED_START_ACTIVE"),
            "{% set chamber_target = [chamber_target, " + cap + "chamber_target)|float]|min %}",
            "SET_HEATER_TEMPERATURE HEATER=chamber TARGET={chamber_target}",
            'TEMPERATURE_WAIT SENSOR="heater_generic chamber" MINIMUM={([chamber_target - 3, 0]|max)}',
        )

    def test_chutes_keep_each_printers_qidi_chute_positions(self):
        # Every printer runs one move to the chute (macros/motion.cfg), and only its chute_* positions differ. Those
        # are QIDI's own for that printer: the window behind the bed it goes straight in from, how far forward it
        # leaves the chute from elsewhere, and where QIDI's move from the bed reaches before pushing into the chute.
        # The Plus 5 starts its push at the bed's rear edge, Y320, nearer the chute than QIDI's Y308.
        for printer, root in NEWEST_STOCK.items():
            with self.subTest(printer=printer):
                # QIDI's travel speed is the only global here that _km_globals doesn't read, and only F words use it.
                km = types.SimpleNamespace(**{"travel_speed_xy": 99999, **vars(self._km_globals(printer))})
                name = "gcode_macro.cfg" if printer == "q2" else "qd_macro.cfg"
                text = self._section_gcode(root / "config/klipper-macros-qd" / name, "gcode_macro MOVE_TO_TRASH")
                text = re.sub(r"\{([^{}%]*km\.[^{}]*)\}", lambda m: f"{eval(m.group(1), {'km': km}):g}", text)
                stock = _commands(re.sub(r"km\.\w+(\[\d\])?", lambda m: f"{eval(m.group(0), {'km': km}):g}", text))
                data = self._profile_data(printer, "chute")
                window = next(index for index, line in enumerate(stock) if "position.x" in line)
                self.assertEqual(sorted(float(x) for x in re.findall(r"[<>] ([\d.]+)", stock[window])),
                                 [float(data["chute_window_min_x"]), float(data["chute_window_max_x"])])
                self.assertEqual(_g1(stock[window + 1]), {"Y": float(data["chute_leave_y"]), "F": _g1(
                    stock[window + 1])["F"]})
                position = {}
                for line in stock[len(stock) - 1 - stock[::-1].index("{% else %}"):]:
                    if line.startswith("G1 "):
                        move = _g1(line)
                        if move["F"] <= 2000:
                            break
                        position.update({axis: move[axis] for axis in "XY" if axis in move})
                entrance = (position["X"], km.print_max[1] if printer == "plus5" else position["Y"])
                self.assertEqual((float(data["chute_entrance_x"]), float(data["chute_entrance_y"])), entrance)

    def test_cuts_keep_each_printers_qidi_cutter_positions(self):
        # Every printer runs one cut (macros/cold_cut.cfg), and only its cutter_* positions differ. Those are QIDI's
        # own for that printer: QIDI's guard off the cutter's side, its approach point, how far its press goes, and
        # its exit X. The press itself, its speed, and the moves between these points are the same on every printer.
        stock_files = {"max4": "filament.cfg", "plus5": "filament.cfg", "smart5": "filament.cfg",
                       "q2": "gcode_macro.cfg"}
        for printer, root in NEWEST_STOCK.items():
            with self.subTest(printer=printer):
                stock = _commands(self._section_gcode(root / "config/klipper-macros-qd" / stock_files[printer],
                                                      "gcode_macro CUT_FILAMENT_1"))
                data = self._profile_data(printer, "cutter")
                guard = next(i for i, line in enumerate(stock) if "gcode_move.position.x" in line)
                side, guard_x = re.fullmatch(r"\{% if \(printer\.gcode_move\.position\.x\) ([<>]) ([\d.]+) %\}",
                                             stock[guard]).groups()
                self.assertEqual(int(data["cutter_side"]), {"<": 1, ">": -1}[side])
                self.assertEqual(float(data["cutter_guard_x"]), float(guard_x))
                self.assertEqual(_g1(stock[guard + 1])["X"], float(data["cutter_clear_x"]))
                self.assertEqual(stock[guard + 3], "{% endif %}")
                moves = [_g1(line) for line in stock[guard + 4:] if line.startswith("G1 ")]
                self.assertEqual(moves[0]["Y"], float(data["cutter_approach_y"]))
                # The diagonal to the approach point mustn't cross into the guard's side, where the toolhead meets
                # the cutter's lever. QIDI's approach X is kept where it's clear of it, and otherwise the cut
                # approaches at QIDI's clear X, where QIDI's own cut moves along Y.
                side = int(data["cutter_side"])
                approach_x = float(data["cutter_approach_x"])
                self.assertFalse(approach_x * side < float(guard_x) * side, f"approach X{approach_x:g} is past the guard")
                qidi_x = moves[1]["X"]
                clear = not qidi_x * side < float(guard_x) * side
                self.assertEqual(approach_x, qidi_x if clear else float(data["cutter_clear_x"]))
                exit_index = next(i for i, move in enumerate(moves) if i > 1 and move.get("F") == 3000)
                self.assertEqual(moves[exit_index], {"X": float(data["cutter_exit_x"]), "F": 3000.})
                press = [move["X"] for move in moves[2:exit_index] if "X" in move]
                deepest = min if int(data["cutter_side"]) == 1 else max
                self.assertEqual(float(data["cutter_press_x"]), deepest(press))

    def test_every_cut_presses_the_cutter_once(self):
        # One press to the cut position and back out, both at 83 mm/s, with no hold anywhere in the strike.
        for printer in NEWEST_STOCK:
            with self.subTest(printer=printer):
                data = self._profile_data(printer, "cutter")
                gcode = _commands(self._printer_cut(printer))
                strike = gcode[gcode.index(next(line for line in gcode if line.startswith(
                    f"G1 X{data['cutter_approach_x']} Y{data['cutter_approach_y']} "))):]
                moves = [line for line in strike if line.startswith("G1 X")]
                self.assertEqual([_g1(line) for line in moves[1:]],
                                 [{"X": float(data["cutter_press_x"]), "F": 5000.},
                                  {"X": float(data["cutter_exit_x"]), "F": 5000.}])
                self.assertFalse([line for line in gcode if line.startswith(("G4", "SET_STEPPER_ENABLE"))])

    def test_cuts_press_the_cutter_only_through_the_strike(self):
        # _VO_CUTTER_STRIKE lets the pull-back through with the nozzle cold and leaves the cutter after an error,
        # so neither can leave the toolhead pressed against the cutter. Every cut runs through CUT_FILAMENT_1, and no
        # printer has a press of its own.
        common = PRINTER_MACRO_ROOT.parent / "macros/cold_cut.cfg"
        self.assertEqual(_commands(self._section_gcode(common, "gcode_macro CUT_FILAMENT_1")).count("_VO_CUTTER_CUT"), 1)
        cut = self._section_gcode(common, "gcode_macro _VO_CUTTER_CUT")
        self.assertEqual(len(re.findall(r"^\s*_VO_CUTTER_STRIKE EXIT_X=\S+ EXIT_F=5000\s*$", cut, re.M)), 1)
        self.assertNotRegex(cut, r"(?m)^\s*G1\b.*\sE-?[\d.]")
        self.assertEqual(_commands(self._section_gcode(common, "gcode_macro _VO_CUT_FILAMENT_MOTION")).count(
            "CUT_FILAMENT_1"), 1)
        for printer in NEWEST_STOCK:
            with self.subTest(printer=printer):
                self.assertFalse([path for path in (PRINTER_MACRO_ROOT / printer).glob("*.cfg")
                                  if re.search(r"^\[gcode_macro (_VO_CUTTER_PRESS|CUT_FILAMENT_1|MOVE_TO_TRASH|"
                                               r"_VO_CHUTE_APPROACH)\]", path.read_text(encoding="utf-8"), re.M)])

    def test_touchscreen_unload_keeps_qidis_states_on_every_printer(self):
        # Every printer's M603 is one macro (its commands are the filament-change path contract's), which has to show
        # QIDI's touchscreen the states and messages QIDI's own M603 sends on each printer.
        unload = _commands(self._section_gcode(PRINTER_MACRO_ROOT.parent / "macros/filament.cfg", "gcode_macro M603"))
        for printer, root in NEWEST_STOCK.items():
            with self.subTest(printer=printer):
                name = "gcode_macro.cfg" if printer == "q2" else "filament.cfg"
                stock = _commands(self._section_gcode(root / "config/klipper-macros-qd" / name, "gcode_macro M603"))
                self.assertEqual([line for line in unload if line.startswith(("SET_PRINT_", "M118"))],
                                 [line for line in stock if line.startswith(("SET_PRINT_", "M118"))])
                self.assertFalse([path for path in (PRINTER_MACRO_ROOT / printer).glob("*.cfg")
                                  if "[gcode_macro M603]" in path.read_text(encoding="utf-8")])

    def test_q2_touchscreen_load_never_homes_z(self):
        # QIDI's Q2 M604 starts with _CG28, a full home that probes Z at the bed's centre, onto a print still on the
        # plate. The load is QIDI's with its home only X and Y. E_LOAD, which no Q2 module registers, is gone.
        path = PRINTER_MACRO_ROOT / "q2/stock_compat.cfg"
        stock_load = _commands(self._q2_stock("M604"))
        self.assertEqual(stock_load.count("_CG28"), 1)
        box = next(i for i, line in enumerate(stock_load) if line.startswith("{% if printer.save_variables"))
        self.assertEqual(stock_load[box + 1:box + 4], ["M118 check box filament", "E_LOAD SLOT=16 S={hotendtemp}",
                                                     "{% endif %}"])
        expected = stock_load[:box] + stock_load[box + 4:]
        expected[expected.index("_CG28")] = "G28 O X Y"

        def squeeze(lines):
            # Spacing only: QIDI writes `mode ==1`.
            return [re.sub(r"\s+", " ", re.sub(r"\s*==\s*", " == ", line)) for line in lines]

        load = _commands(self._section_gcode(path, "gcode_macro M604"))
        # QIDI's two mode == 0 blocks, which nothing between them separates any more, are one here.
        merged = squeeze(expected)
        first_end = merged.index("{% endif %}")
        self.assertEqual(merged[first_end + 1], "{% if mode == 0 %}")
        del merged[first_end:first_end + 2]
        self.assertEqual(squeeze(load), merged)

    def test_q2_chute_wiper_and_scrape_moves_follow_qidis_q2_macros(self):
        km = self._km_globals("q2")
        path = PRINTER_MACRO_ROOT / "q2/nozzle_motion.cfg"

        def mine(name):
            # The chute and bed positions are QIDI's literals, read here through the compatibility file's globals.
            text = re.sub(r"\{([^{}%]*km\.[^{}]*)\}", lambda match: f"{eval(match.group(1), {'km': km}):g}",
                          self._section_gcode(path, f"gcode_macro {name}"))
            text = re.sub(r"km\.\w+(\[\d\])?", lambda match: f"{eval(match.group(0), {'km': km}):g}", text)
            return [line for line in _commands(text) if "_km_globals" not in line]

        # QIDI's nozzle clean: wiper strokes, then the rear-bed scrape up to its lift.
        clean = _commands(self._q2_stock("CLEAR_NOZZLE"))
        wipe_start, scrape_start = clean.index("M204 S5000"), clean.index("G1 X125 F15000")
        lift = clean.index("G1 Z30 F900") + 1
        self.assertEqual(_moves("\n".join(mine("_VO_START_PRE_SCRAPE_WIPE"))),
                         _moves("\n".join(clean[wipe_start:scrape_start])))
        scrape = _moves("\n".join(mine("_VO_REAR_BED_SCRAPE")))
        start = scrape.index("G1 X125 F15000")
        self.assertEqual(scrape[:start], ["M204 S5000"])
        stock_scrape = _moves("\n".join(clean[scrape_start:lift + 1]))
        self.assertEqual(scrape[start:start + len(stock_scrape) - 1], stock_scrape[:-1])
        # Both then leave straight forward at QIDI's speed; this stops in front of the bed's rear edge.
        leave = scrape[start + len(stock_scrape) - 1]
        self.assertEqual(stock_scrape[-1], "G1 Y10 F18000")
        self.assertRegex(leave, r"^G1 Y[\d.]+ F18000$")
        self.assertLessEqual(float(leave.split()[1][1:]), km.print_max[1])

        # QIDI's pause and resume wipe, from the chute to the wiper's far end.
        pause = _commands(self._q2_stock("PAUSE"))
        first = pause.index("MOVE_TO_TRASH")
        second = pause.index("MOVE_TO_TRASH", first + 1)
        wipe = _moves("\n".join(pause[first + 1:second]))
        self.assertEqual(_moves("\n".join(mine("_VO_WIPE_NOZZLE"))), wipe)
        # The chute drop leaves the chute and goes back in as that wipe does with QIDI's second MOVE_TO_TRASH.
        drop = mine("_VO_CHUTE_DROP")
        self.assertEqual(_moves("\n".join(drop)), [wipe[0], wipe[-1]])
        self.assertEqual(drop[drop.index(pause[second - 1]) + 1], f"OPTIMIZED_{pause[second]}")

    def test_q2_pause_is_qidis_without_the_box_feeder_step(self):
        # QIDI's last step names the feeder "box_stepper slotN", which Klipper's SET_STEPPER_ENABLE does not know.
        stock = _commands(self._q2_stock("PAUSE"))
        feeder = next(index for index, line in enumerate(stock) if "set slot_sync" in line)
        self.assertEqual(len(stock) - feeder, 5)
        self.assertIn("SET_STEPPER_ENABLE STEPPER='box_stepper '{slot_sync} enable=0", stock[feeder:])
        compat = PRINTER_MACRO_ROOT / "q2/stock_compat.cfg"
        mine = _commands(self._section_gcode(compat, "gcode_macro PAUSE"))
        # The chamber target is saved only where a chamber heater exists.
        chamber = mine.index('{% if printer["heater_generic chamber"] is defined %}')
        self.assertTrue(mine[chamber + 1].startswith("SET_GCODE_VARIABLE MACRO=RESUME_PRINT VARIABLE=echambertemp "))
        self.assertEqual(mine[chamber + 2], "{% endif %}")
        saves_chamber = mine[chamber + 1]
        del mine[chamber + 2], mine[chamber]
        # Neither the lift nor the park to QIDI's clear position starts from a position a stopped home made up, and
        # the chute moves after them are absolute whether or not the park ran.
        guard = ' and not printer["gcode_macro _vo_printer"].homing_positions_unknown %}'
        guarded = [index for index, line in enumerate(mine) if line.endswith(guard)]
        self.assertEqual([mine[index].split()[2] for index in guarded], ['"z"', '"xy"'])
        for index in guarded:
            mine[index] = mine[index].replace(guard, " %}")
        self.assertEqual(mine.pop(guarded[1] - 1), "G90")
        self.assertEqual(mine, stock[:feeder] + stock[-1:])
        # QIDI's Q2C PAUSE is the Q2's without saving the chamber target, as Valve Oil's is on a printer without one.
        q2c = _commands(self._section_gcode(Q2C_STOCK / "config/klipper-macros-qd/gcode_macro.cfg", "gcode_macro PAUSE"))
        self.assertEqual(q2c, [line for line in stock if line != saves_chamber])
        # QIDI's timelapse.cfg pauses through the name the PAUSE section renames Klipper's to.
        section = compat.read_text(encoding="utf-8").split("[gcode_macro PAUSE]\n")[1]
        self.assertTrue(section.startswith("rename_existing: BASE_PAUSE\n"))

    def test_q2_motion_macros_restore_what_they_change(self):
        for name in ("nozzle_motion.cfg", "homing.cfg"):
            lines = (PRINTER_MACRO_ROOT / "q2" / name).read_text(encoding="utf-8").splitlines()
            for section, header, end in iter_sections(lines):
                body = _commands("\n".join(line for _, line in extract_gcode_lines(lines, header + 1, end)))
                with self.subTest(section=section):
                    saved = [line for line in body if line.startswith("SAVE_GCODE_STATE")]
                    for line in saved:
                        self.assertEqual(body[-1], line.replace("SAVE_", "RESTORE_"))
                    accel = [line for line in body if line.startswith(("M204", "SET_VELOCITY_LIMIT"))]
                    # QIDI's own cut and chute leave their acceleration and modes for QIDI's callers, as stock does.
                    if accel and section.startswith("gcode_macro _VO"):
                        self.assertIn("{% set saved_accel = printer.toolhead.max_accel|float %}", body)
                        self.assertEqual(accel[-1], "SET_VELOCITY_LIMIT ACCEL={saved_accel}")
                    modes = [line for line in body if line in ("G90", "G91")]
                    if "G91" in modes and not saved:
                        self.assertEqual(modes[-1], "G90")

    def test_q2_homing_follows_qidis_q2_sequence(self):
        path = PRINTER_MACRO_ROOT / "q2/homing.cfg"
        for axis in ("X", "Y"):
            with self.subTest(axis=axis):
                stock = _commands(self._q2_stock(f"_HOME_{axis}"))
                home = _commands(self._section_gcode(path, f"gcode_macro _VO_HOME_{axis}_AND_BACKOFF"))
                backoff = [line for line in stock[stock.index(f"G28.6245197 {axis}"):] if line.startswith("G")]
                self.assertEqual([line for line in home[home.index(f"G28.6245197 {axis}"):] if line.startswith("G")],
                                 backoff)
        profile = (PRINTER_MACRO_ROOT / "q2/printer_profile.cfg").read_text(encoding="utf-8")
        current = float(re.search(r"^variable_xy_homing_current: *([\d.]+)$", profile, re.M).group(1))
        for name in ("_HOME_X", "_HOME_Y"):
            with self.subTest(macro=name):
                self.assertEqual(current, float(re.search(r"\{% set HOME_CUR = ([\d.]+) %\}", self._q2_stock(name)).group(1)))
        stock_override = _commands(self._section_gcode(
            NEWEST_STOCK["q2"] / "config/klipper-macros-qd/gcode_macro.cfg", "homing_override"))
        # The full home waits as QIDI's does before homing X and Y.
        prep = _commands(self._section_gcode(path, "gcode_macro _VO_PREP_XY_HOME"))
        self.assertEqual([line for line in prep if line.startswith("G4")],
                         [line for line in stock_override[:stock_override.index("_HOME_XY")] if line.startswith("G4")])
        z_home = stock_override.index("G28.6245197 Z")
        self.assertEqual(next(line for line in reversed(stock_override[:z_home]) if line in ("G90", "G91")), "G91")
        z_raw = _commands(self._section_gcode(path, "gcode_macro _VO_HOME_Z_FROM_SAFE_POINT_RAW"))
        self.assertEqual([line for line in z_raw[z_raw.index("G28.6245197 Z") + 1:] if line.startswith("G")],
                         ["G91", stock_override[z_home + 1], "G90"])
        # The move to the Z-home point runs at QIDI's speed for it.
        to_point = next(line for line in reversed(stock_override[:z_home]) if line.startswith("G1 X"))
        self.assertEqual(float(re.search(r"^variable_move_to_z_travel_speed_xy: *([\d.]+)$", profile, re.M).group(1)),
                         float(re.search(r"\sF([\d.]+)$", to_point).group(1)))

        # Both of QIDI's X/Y homes run _HOME_XY, which homes Y, X and Y again; Valve Oil's adds a second X touch, as
        # every printer's X/Y home touches Y, X, Y, X.
        self.assertEqual(stock_override.count("_HOME_XY"), 2)
        order = [line.replace("_HOME_", "_VO_HOME_") + "_AND_BACKOFF" for line in _commands(self._q2_stock("_HOME_XY"))]
        self.assertEqual(order, ["_VO_HOME_Y_AND_BACKOFF", "_VO_HOME_X_AND_BACKOFF", "_VO_HOME_Y_AND_BACKOFF"])
        order.append("_VO_HOME_X_AND_BACKOFF")
        override = self._section_gcode(path, "homing_override")
        for branch, after in (("{% if full_home or z_needs_full %}", "{% if xy_home %}"),
                              ("{% if xy_home %}", "{% if y_only %}")):
            with self.subTest(branch=branch):
                block = override[override.index(branch):override.index(after)]
                self.assertEqual([line for line in _commands(block) if re.fullmatch(r"_VO_HOME_[XY]_AND_BACKOFF", line)],
                                 order)

    def test_q2_globals_and_pause_state_follow_stock(self):
        km = self._km_globals("q2")
        chute = _commands(self._q2_stock("MOVE_TO_TRASH"))
        self.assertEqual({float(x) for x in re.findall(r"^G1 X([\d.]+) F20000$", "\n".join(chute), re.M)}, {km.park_x})
        self.assertEqual({float(y) for y in re.findall(r"^G1 Y([\d.]+) F1500$", "\n".join(chute), re.M)}, {km.park_y})
        stock = (NEWEST_STOCK["q2"] / "config/klipper-macros-qd/gcode_macro.cfg").read_text(encoding="utf-8")
        limits = [float(re.search(rf"^variable_max_{axis}_position: *([\d.]+)", stock, re.M).group(1)) for axis in "xy"]
        self.assertEqual(km.print_max, tuple(limits))
        profile = (PRINTER_MACRO_ROOT / "q2/printer_profile.cfg").read_text(encoding="utf-8")
        centre = [float(re.search(rf"^variable_bed_center_{axis}: *([\d.]+)$", profile, re.M).group(1)) for axis in "xy"]
        self.assertEqual(centre, [limit / 2 for limit in limits])
        # The default shapers are the ones QIDI's Q2 saves in printer.cfg.
        saved_config = (NEWEST_STOCK["q2"] / "config/printer.cfg").read_text(encoding="utf-8")
        self.assertEqual(dict(re.findall(r'^variable_default_(shaper_\w+): "?([^"\n]+)"?$', profile, re.M)),
                         dict(re.findall(r"^#\*# (shaper_\w+) = (\S+)$", saved_config, re.M)))
        self.assertIn(f"position.y) > {km.print_max[1]:g}", "\n".join(chute))
        for axis, value in (("X", km.park_x), ("Y", km.park_y), ("X", km.print_max[0]), ("Y", km.print_max[1])):
            low, high = TRAVEL["q2"][axis]
            self.assertTrue(low <= value <= high, f"{axis}{value:g}")

        # The state the error cancel restores is the one QIDI's PAUSE saves for the print.
        saved = re.findall(r"^SAVE_GCODE_STATE NAME=(\w+)$", "\n".join(_commands(self._q2_stock("PAUSE"))), re.M)
        self.assertEqual(re.search(r'^variable_pause_state: "(\w+)"$', profile, re.M).group(1), saved[0])

    def test_q2_packs_leave_the_chute_as_qidis_q2_profile_does(self):
        # After the wipe at the chute the packs come straight forward to the bed's rear edge, as QIDI's own OrcaSlicer
        # Q2 profile does after TOOL_CHANGE_END.
        km = _MacroRun("q2", _q2_status()).macro_variables("_km_globals")
        self.assertEqual(km["print_max"][1], 270)
        for pack in ("orcaslicer_gcode", "qidistudio_gcode"):
            with self.subTest(pack=pack):
                lines = (REPO_ROOT / pack / "q2/change_filament.gcode").read_text(encoding="utf-8").splitlines()
                wiped = max(index for index, line in enumerate(lines) if line == "G1 Y287.5 F1500")
                exits = [line for line in lines[wiped + 1:] if re.fullmatch(r"G1 Y[\d.]+( F\d+)?", line)]
                self.assertEqual(exits, [f"G1 Y{km['print_max'][1]:g} F8000"] * 2)

    def test_q2_compatibility_file_takes_qidis_heater_wait_and_mesh_clear(self):
        # The slicer packs call these; QIDI's Q2 stock config lacks them, so they are the Plus 5's.
        plus5 = NEWEST_STOCK["plus5"] / "config/klipper-macros-qd"
        for name, stock in (("M109.1", plus5 / "heaters.cfg"), ("G29.0", plus5 / "qd_macro.cfg")):
            with self.subTest(name=name):
                bodies = [
                    re.sub(r"\s+", "", "".join(_commands(self._section_gcode(path, f"gcode_macro {name}"))))
                    for path in (PRINTER_MACRO_ROOT / "q2/stock_compat.cfg", stock)
                ]
                self.assertEqual(bodies[0], bodies[1])

    def test_q2_slicer_moves_keep_off_the_cutter_and_enter_the_chute_at_qidis_speed(self):
        km = self._km_globals("q2")
        approach = max(float(feed) for feed in re.findall(
            rf"^G1 Y{km.park_y:g} F(\d+)$", "\n".join(_commands(self._q2_stock("MOVE_TO_TRASH"))), re.M))
        for path in iter_slicer_files(REPO_ROOT, "q2"):
            # The packs move in absolute coordinates; a placeholder makes that axis unknown.
            position, feed = {"X": None, "Y": None}, None
            for line_number, command, segment, _ in iter_slicer_commands(path):
                if command not in ("G0", "G1"):
                    continue
                where = f"{path.relative_to(REPO_ROOT)}:{line_number}: {segment}"
                words = dict(re.findall(r"\b([XYF])(\S+)", segment))
                literal = {axis: float(value) for axis, value in words.items() if re.fullmatch(r"-?[\d.]+", value)}
                position.update({axis: literal.get(axis) for axis in words if axis in "XY"})
                if "F" in words:
                    feed = literal.get("F")
                self.assertFalse(position["X"] is not None and position["X"] < Q2_CUTTER_CORNER_X
                                 and position["Y"] is not None and position["Y"] < Q2_CUTTER_CORNER_Y, where)
                if literal.get("Y") == km.park_y:
                    self.assertTrue(feed is not None and feed <= approach, where)

    @unittest.skipIf(jinja2 is None, "Jinja2 is not installed")
    def test_q2_xy_moves_run_no_faster_than_qidis_q2_travel(self):
        # Moves at the printer's top speed read it from the toolhead, which Valve Oil holds to QIDI's fastest travel.
        xy_feed = re.compile(r"^G[0-3]\b(?=.*\s[XYIJ]\S).*\sF(\{[^{}]*\}|\S+)", re.I)
        stock = [
            float(match.group(1))
            for path in sorted((NEWEST_STOCK["q2"] / "config/klipper-macros-qd").glob("*.cfg"))
            for line in path.read_text(encoding="utf-8").splitlines()
            if (match := xy_feed.match(strip_gcode_comment(line).strip())) and re.fullmatch(r"[\d.]+", match.group(1))
        ]
        fastest = max(stock)
        run = _MacroRun("q2", {"toolhead": {"max_velocity": _top_speed("q2")}})
        moves = []

        def follow(sequence, resolve):
            # A move without F runs at the last one set; a move a macro inherits from its caller is checked there.
            feed = "caller"
            for where, line in sequence:
                if not re.match(r"G[0-3](\s|$)", line, re.I):
                    continue
                word = re.search(r"\sF(\{[^{}]*\}|\S+)", line)
                feed = resolve(word.group(1)) if word else feed
                axes = set(re.findall(r"(?<=\s)([A-Za-z])(?=[-+\d.{\[])", line.upper())) - {"F", "P"}
                # Only an extruder or Z move may keep its own speed; an F-only line sets the next X/Y move's.
                if axes & set("XYIJ") or not axes & set("EZ"):
                    if feed != "caller":
                        moves.append((where, feed))

        def literal(text):
            # A feed capped at the filament's max volumetric speed runs no faster than the value it is capped from.
            capped = re.fullmatch(r"\{min\(([\d.]+),.*\)\}", text)
            return float(capped.group(1)) if capped else float(text) if re.fullmatch(r"[\d.]+", text) else None

        for path in installed_macro_files("q2"):
            lines = path.read_text(encoding="utf-8").splitlines()
            for _, header, end in iter_sections(lines):
                gcode = extract_gcode_lines(lines, header + 1, end)
                text = "\n".join(line for _, line in gcode)
                aliases = {match.group("alias"): run.macro_variables(match.group("macro"))
                           for match in MACRO_ALIAS_RE.finditer(text)}

                def render(word, aliases=aliases):
                    try:
                        return float(run.env.from_string(word).render(printer=run.printer, **aliases))
                    except (jinja2.TemplateError, ValueError):
                        return None

                follow([(f"{path.relative_to(REPO_ROOT)}:{number}: {line.strip()}", strip_gcode_comment(line).strip())
                        for number, line in gcode], render)
        for path in iter_slicer_files(REPO_ROOT, "q2"):
            follow([(f"{path.relative_to(REPO_ROOT)}:{number}: {segment}", segment)
                    for number, _, segment, _ in iter_slicer_commands(path)], literal)
        self.assertTrue(moves)
        for where, feed in moves:
            with self.subTest(move=where):
                self.assertIsNotNone(feed)
                self.assertLessEqual(feed, fastest)

    def _q2_stock(self, name):
        return self._section_gcode(NEWEST_STOCK["q2"] / "config/klipper-macros-qd/gcode_macro.cfg", f"gcode_macro {name}")

    def _km_globals(self, printer):
        # A printer whose stock config has no _km_globals gets it from its compatibility file.
        compat = PRINTER_MACRO_ROOT / printer / "stock_compat.cfg"
        globals_path = compat if compat.exists() else NEWEST_STOCK[printer] / "config/klipper-macros-qd/globals.cfg"
        globals_cfg = globals_path.read_text(encoding="utf-8")
        km = types.SimpleNamespace(**{
            name: float(re.search(rf"^variable_{name}: *([\d.]+)", globals_cfg, re.M).group(1))
            for name in ("park_x", "park_y")
        })
        km.print_max = tuple(map(float, re.search(r"^variable_print_max: *\((\d+), *(\d+)\)", globals_cfg, re.M | re.I).groups()))
        return km

    def test_printer_folders_define_the_same_sections(self):
        # The bundle builder refuses printer folders whose sections differ, except those printer_macro_sections leaves
        # out. Driver sections only add options to the printer's own stock driver sections, the mainboard
        # temperature sensor is only on the GD32F425 mainboards whose firmware has been checked, and only the Q2 has
        # a compatibility file, for the stock macros its firmware lacks.
        validate_printer_macro_trees(load_package_manifest())
        mainboard_sensor = {"adc_temperature gd32f425", "temperature_sensor mainboard_mcu"}
        max4_only = {"vo_max4_fans"}
        for printer, stock_root in NEWEST_STOCK.items():
            stock = {
                name.lower()
                for name, _, _ in iter_sections((stock_root / "config/printer.cfg").read_text(encoding="utf-8").splitlines())
            }
            names = {
                name.lower()
                for path in (PRINTER_MACRO_ROOT / printer).glob("*.cfg")
                for name, _, _ in iter_sections(path.read_text(encoding="utf-8").splitlines())
            }
            with self.subTest(printer=printer):
                self.assertEqual((PRINTER_MACRO_ROOT / printer / "stock_compat.cfg").exists(), printer == "q2")
                self.assertLessEqual({name for name in names if name.startswith("tmc")}, stock)
                self.assertEqual(mainboard_sensor <= names, printer != "smart5")
                self.assertEqual(max4_only <= names, printer == "max4")

    def test_open_loop_printers_home_sensorless_without_closed_loop_commands(self):
        for printer in ("plus5", "q2"):
            with self.subTest(printer=printer):
                self._assert_homes_sensorless(printer)

    def _assert_homes_sensorless(self, printer):
        text = "\n".join(path.read_text(encoding="utf-8") for path in (PRINTER_MACRO_ROOT / printer).glob("*.cfg"))
        for command in ("ENFORCE_MODE", "SET_HOMING_MODE", "SET_HOMING_STATE", "cl_interface", "closed_loop"):
            self.assertNotIn(command, text)

        macros, duplicates = parse_macro_definitions(installed_macro_files(printer))
        self.assertFalse(duplicates)
        for axis in ("X", "Y"):
            home = "\n".join(line for _, line in macros[f"_VO_HOME_{axis}_AND_BACKOFF"].gcode_lines)
            self.assert_ordered(
                home,
                "SET_TMC_CURRENT STEPPER=stepper_x CURRENT={homing_current}",
                "SET_TMC_CURRENT STEPPER=stepper_y CURRENT={homing_current}",
                f"G28.6245197 {axis}",
                'CURRENT={drivers["tmc2240 stepper_x"].run_current}',
                'CURRENT={drivers["tmc2240 stepper_y"].run_current}',
            )
        homing_override = self._section_gcode(PRINTER_MACRO_ROOT / printer / "homing.cfg", "homing_override")
        full_home = homing_override[:homing_override.index("{% if xy_home %}")]
        self.assert_ordered(
            full_home,
            "_VO_PREP_XY_HOME SET_Z=1 MOVE_Z=5",
            "_VO_HOME_Y_AND_BACKOFF",
            "_VO_HOME_X_AND_BACKOFF",
            "_VO_HOME_Y_AND_BACKOFF",
            "_VO_HOME_X_AND_BACKOFF",
            "_VO_RESTORE_XY_HOMING_STATE",
            "_VO_HOME_Z_FROM_SAFE_POINT_RAW",
        )
        # As on the Max 4, X and Y don't move before they home, and Y and X each touch twice, Y first.
        self.assertEqual((full_home.count("_VO_HOME_Y_AND_BACKOFF"), full_home.count("_VO_HOME_X_AND_BACKOFF")), (2, 2))
        prep = "\n".join(line for _, line in macros["_VO_PREP_XY_HOME"].gcode_lines)
        self.assertNotRegex(prep, r"G[01] [^\n]*[XY]")
        self.assertGreater(
            homing_override.index("_VO_RESTORE_DEFAULT_ACCEL WARN=1"), homing_override.rindex("action_raise_error")
        )

    def test_nozzle_moves_stay_inside_the_printers_travel(self):
        for printer, limits in TRAVEL.items():
            with self.subTest(printer=printer):
                self._assert_nozzle_moves_inside(printer, limits)

    def _assert_nozzle_moves_inside(self, printer, limits):
        motion = PRINTER_MACRO_ROOT / printer / "nozzle_motion.cfg"
        text = "\n".join((motion.read_text(encoding="utf-8"), self._printer_cut(printer),
                          self._printer_chute(printer, "MOVE_TO_TRASH")))
        profile = (PRINTER_MACRO_ROOT / printer / "printer_profile.cfg").read_text(encoding="utf-8")
        relative = False
        for line in text.splitlines():
            command = line.split("#")[0].strip()
            if command in ("G90", "G91"):
                relative = command == "G91"
            if relative or not command.startswith(("G0 ", "G1 ")):
                continue
            for axis, value in re.findall(r"\b([XY])(-?\d+(?:\.\d+)?)\b", command):
                low, high = limits[axis]
                self.assertTrue(low <= float(value) <= high, line)
        for axis, value in re.findall(r"^variable_\w+_([xy]): (-?[\d.]+)$", profile, re.M):
            low, high = limits[axis.upper()]
            self.assertTrue(low <= float(value) <= high, f"{axis} {value}")
        for path in iter_slicer_files(REPO_ROOT, printer):
            for line in path.read_text(encoding="utf-8").splitlines():
                command = line.split(";")[0].strip()
                if not command.startswith(("G0 ", "G1 ")):
                    continue
                for axis, value in re.findall(r"\b([XY])(-?\d+(?:\.\d+)?)\b", command):
                    low, high = limits[axis]
                    self.assertTrue(low <= float(value) <= high, f"{path.relative_to(REPO_ROOT)}: {line}")

    def test_phase_correction_area_stays_in_front_of_the_rear_limits(self):
        # Phase correction's strokes and the travel between them stay inside its calibration area. Its first travel
        # moves straight forward into the area from behind it (test_phase_correction.py), keeping X inside whichever
        # rear window the toolhead is in, then to the calibration centre inside the area. On the Plus 5 the area ends
        # in front of the rear window behind Y320, on the Max 4 in front of those behind Y384 and Y399, and on the Q2
        # in front of Y270, behind which the toolhead fits only in line with the chute. The Smart 5's X/Y drivers have
        # no angle phase correction can read, so it is unavailable there and the Smart 5 sets no area.
        for printer, limits in REAR_LIMITS.items():
            with self.subTest(printer=printer):
                options = {}
                for path in installed_macro_files(printer):
                    section = None
                    for line in path.read_text(encoding="utf-8").splitlines():
                        header = re.match(r"^\[([^\]]+)\]", line)
                        if header:
                            section = header.group(1).strip()
                        elif section == "vo_phase_correction":
                            option = re.match(r"^(\w+)\s*[:=]\s*(.*?)\s*$", line.split("#")[0])
                            if option:
                                options[option.group(1)] = option.group(2)
                if printer == "smart5":
                    self.assertNotIn("calibration_area", options)
                    continue
                x0, y0, x1, y1 = map(float, options["calibration_area"].split(","))
                cx, cy = map(float, options["calibration_center"].split(","))
                self.assertTrue(x0 <= cx <= x1 and y0 <= cy <= y1)
                for axis, low, high in (("X", x0, x1), ("Y", y0, y1)):
                    travel_low, travel_high = TRAVEL[printer][axis]
                    self.assertTrue(travel_low < low and high < travel_high, axis)
                for rear_y, x_low, x_high in limits:
                    self.assertTrue(y1 < rear_y or x_low <= x0 and x1 <= x_high, f"area {x0}-{x1} behind Y{rear_y}")

    def test_rear_moves_stay_inside_the_rear_x_limits(self):
        for printer, limits in REAR_LIMITS.items():
            with self.subTest(printer=printer):
                self._assert_rear_moves_inside(printer, limits)

    def _assert_rear_moves_inside(self, printer, limits):
        # Walks the printer's nozzle_motion.cfg and slicer packs with G0/G1 moves only. Not covered: homing.cfg,
        # targets the common macros compute (Z homing point, staging moves, Z tilt probing), and G2/G3 arcs.
        km = self._km_globals(printer)
        motion = PRINTER_MACRO_ROOT / printer / "nozzle_motion.cfg"
        bodies = {
            match.group(1): match.group(2)
            for match in re.finditer(
                r"^\[gcode_macro (\S+)\]\n(.*?)(?=^\[|\Z)",
                motion.read_text(encoding="utf-8"),
                re.M | re.S,
            )
        }
        # The common cut and chute moves, as they run on this printer.
        bodies["CUT_FILAMENT_1"] = self._printer_cut(printer)
        for name in ("MOVE_TO_TRASH", "_VO_CHUTE_APPROACH"):
            bodies[name] = self._printer_chute(printer, name)
        # Pure-motion entry points the common macros and slicer packs call.
        calls = {
            "VO_WIPE_NOZZLE_DROP": ["_VO_WIPE_NOZZLE", "_VO_CHUTE_DROP"],
            "_VO_FINISH_START_SCRAPE": ["OPTIMIZED_MOVE_TO_TRASH", "VO_WIPE_NOZZLE_DROP"],
            "OPTIMIZED_MOVE_TO_TRASH": ["_VO_CHUTE_APPROACH"],
        }

        def check(name, start, end):
            (x0, y0), (x1, y1) = start, end
            for rear_y, x_low, x_high in limits:
                # X changes linearly along the part of the move behind rear_y, so its ends are its extremes.
                points = [(x, y) for x, y in (start, end) if y > rear_y]
                if (y0 > rear_y) != (y1 > rear_y):
                    points.append((x0 + (x1 - x0) * (rear_y - y0) / (y1 - y0), rear_y))
                for x, y in points:
                    self.assertTrue(x_low <= x <= x_high, f"{name}: X{x:g} Y{y:g} on {start} -> {end}")

        def branch(condition, position):
            # Conditions on the toolhead position are evaluated; any other condition runs its block.
            if position is None or "gcode_move.position" not in condition:
                return True
            # Z never moves X or Y.
            where = types.SimpleNamespace(x=position[0], y=position[1], z=0.)
            printer = types.SimpleNamespace(gcode_move=types.SimpleNamespace(position=where))
            return bool(eval(condition, {"printer": printer, "km": km}))

        def run(name, text, position):
            relative = False
            active = []
            for line in text.splitlines():
                command = line.split("#")[0].split(";")[0].strip()
                block = re.fullmatch(r"\{%-? *(if|elif|else|endif|for|endfor)\b(.*?)-?%\}", command)
                if block:
                    keyword, condition = block.group(1), block.group(2).strip()
                    if keyword == "if":
                        taken = branch(condition, position)
                        active.append([taken, taken])
                    elif keyword in ("elif", "else") and active:
                        run_it = not active[-1][1] and (keyword == "else" or branch(condition, position))
                        active[-1] = [run_it, active[-1][1] or run_it]
                    elif keyword == "endif" and active:
                        active.pop()
                    continue
                if not all(state[0] for state in active):
                    continue
                word = command.split(" ")[0]
                if word in calls:
                    for called in calls[word]:
                        position = run(called, bodies.get(called, called), position)
                elif word in bodies:
                    position = run(word, bodies[word], position)
                elif command in ("G90", "G91"):
                    relative = command == "G91"
                elif word in ("_VO_PRIME_LINE_START", "_VO_PRIME_LINE_DRAW"):
                    # Klipper picks the prime line's X from the print file, so the file doesn't say where it goes.
                    position = None
                elif word in ("G0", "G1"):
                    target = list(position) if position else [None, None]
                    for axis, value in re.findall(r"\b([XY])(\{[^}]*\}|-?[\d.]+)", command):
                        index = "XY".index(axis)
                        try:
                            number = float(eval(value.strip("{}"), {"km": km}) if value.startswith("{") else value)
                        except Exception:
                            target[index] = None
                            continue
                        if relative:
                            target[index] = None if target[index] is None else target[index] + number
                        else:
                            target[index] = number
                    target = tuple(target) if None not in target else None
                    if position and target:
                        check(name, position, target)
                    position = target
            return position

        # Unknown, mid-bed, parked in the chute, at the wipe's far end, and where QIDI's Q2 rear scrape ends.
        center = km.print_max[0] / 2
        left_behind = {
            "max4": [(180.0, km.park_y)],
            "plus5": [(140.0, km.park_y)],
            "smart5": [(66.0, km.park_y)],
            "q2": [(140.0, km.park_y), (164.0, 283.0), (180.0, 283.0)],
        }[printer]
        starts = (None, (center, center), (km.park_x, km.park_y), *left_behind)
        for name in bodies:
            for start in starts:
                with self.subTest(macro=name, start=start):
                    run(name, bodies[name], start)
        for pack in (f"orcaslicer_gcode/{printer}", f"qidistudio_gcode/{printer}"):
            for path in sorted((REPO_ROOT / pack).glob("*.gcode")):
                # A move that sets only X or only Y needs a known start, so each pack starts where the macros leave
                # the toolhead.
                for start in starts[1:]:
                    with self.subTest(file=f"{pack}/{path.name}", start=start):
                        run(path.name, path.read_text(encoding="utf-8"), start)

    def test_q2_slicer_packs_take_the_plus5_files_and_placeholders(self):
        # A slicer profile written for the Plus 5 packs fills the Q2's. QIDI's Q2 has no nozzle-temperature Z
        # compensation, and Klipper's CLEAR_PAUSE leaves RESUME_PRINT's etemp from the last pause.
        placeholder = re.compile(r"\{[^}]*\}|\[[^\]]*\]")
        for printer in ("plus5", "q2"):
            # Each slicer writes its conditions in its own syntax, but both packs make the same moves.
            for path in sorted((REPO_ROOT / "orcaslicer_gcode" / printer).glob("*.gcode")):
                moves = [
                    [segment for _, command, segment, _ in iter_slicer_commands(pack_path) if command in ("G0", "G1")]
                    for pack_path in (path, REPO_ROOT / "qidistudio_gcode" / printer / path.name)
                    if pack_path.exists()
                ]
                with self.subTest(printer=printer, file=path.name):
                    self.assertEqual(moves[-1], moves[0])
        for pack in ("orcaslicer_gcode", "qidistudio_gcode"):
            plus5, q2 = REPO_ROOT / pack / "plus5", REPO_ROOT / pack / "q2"
            self.assertEqual(sorted(path.name for path in q2.glob("*")), sorted(path.name for path in plus5.glob("*")))
            for path in sorted(plus5.glob("*.gcode")):
                with self.subTest(file=f"{pack}/q2/{path.name}"):
                    texts = (path.read_text(encoding="utf-8"), (q2 / path.name).read_text(encoding="utf-8"))
                    names = [
                        {name for match in placeholder.findall(text) for name in re.findall(r"[A-Za-z_]\w*", match)}
                        for text in texts
                    ]
                    self.assertEqual(names[1], names[0])
                    self.assertNotIn("M1006", texts[1])
            self.assert_ordered(
                (q2 / "start.gcode").read_text(encoding="utf-8"),
                "CLEAR_PAUSE\n",
                "SET_GCODE_VARIABLE MACRO=RESUME_PRINT VARIABLE=etemp VALUE=0\n",
                "M109 S[nozzle_temperature_initial_layer]",
            )

    def test_macros_do_not_copy_large_status_objects(self):
        # Klipper deep-copies an object's whole status on a macro's first read of it, on its main
        # thread; these take 9-50 ms each, against QIDI's 50 ms Box endstop sync window.
        large = re.compile(r'printer(?:\.|\[")(?:configfile|gcode|multi_color_controller|box_extras)\b')
        for path in installed_macro_files("max4"):
            text = path.read_text(encoding="utf-8")
            with self.subTest(path=path.name):
                self.assertEqual(large.findall(text), [])
                self.assertEqual(
                    text.count("set box_available ="),
                    text.count("{% set box_available = printer.vo_macro_status.box_available %}"),
                )

    def test_plus5_macros_have_no_closed_loop_commands(self):
        # The Plus 5 homes sensorless; QIDI's closed-loop commands exist only on the Max 4's drivers.
        text = "\n".join(path.read_text(encoding="utf-8") for path in (PRINTER_MACRO_ROOT / "plus5").glob("*.cfg"))
        for command in ("ENFORCE_MODE", "SET_HOMING_MODE", "SET_HOMING_STATE", "cl_interface", "closed_loop"):
            self.assertNotIn(command, text)

    def test_only_the_raw_z_home_issues_klippers_own_z_home(self):
        # G28.6245197 is Klipper's G28 under homing_override; a second caller would home Z outside the safe point.
        for printer in NEWEST_STOCK:
            with self.subTest(printer=printer):
                text = "\n".join(path.read_text(encoding="utf-8") for path in installed_macro_files(printer))
                self.assertEqual(text.count("G28.6245197 Z"), 1)

    def test_nothing_installed_depends_on_qidis_compiled_cleanup_or_smart_pins(self):
        # QIDI 01.01.07.01 flows no longer call the compiled chute cleanup commands, and firmware 01.01.06.05
        # replaced the smart_output_pin sections, so neither may be relied on or redefined.
        for printer in NEWEST_STOCK:
            packs = (f"orcaslicer_gcode/{printer}", f"qidistudio_gcode/{printer}")
            files = (*installed_macro_files(printer),
                     *(path for pack in packs for path in sorted((REPO_ROOT / pack).glob("*.gcode"))))
            for path in files:
                text = path.read_text(encoding="utf-8")
                for forbidden in ("CLEAR_FLUSH", "CLEAR_OOZE", "[smart_output_pin polar_cooler]",
                                  "[smart_output_pin beeper]"):
                    with self.subTest(printer=printer, file=path.name, forbidden=forbidden):
                        self.assertNotIn(forbidden, text)

    def assert_ordered(self, text: str, *needles: str):
        position = -1
        for needle in needles:
            next_position = text.index(needle, position + 1)
            self.assertGreater(next_position, position, needle)
            position = next_position

    def _macro_gcode(self, name: str) -> str:
        macro = self.macros[name]
        return "\n".join(line for _, line in macro.gcode_lines)

    def _profile_data(self, printer, prefix) -> dict:
        profile = (PRINTER_MACRO_ROOT / printer / "printer_profile.cfg").read_text(encoding="utf-8")
        return {name: value.strip('"')
                for name, value in re.findall(rf"^variable_({prefix}_\w+): *(\S+)", profile, re.M)}

    def _fill_profile(self, printer, text) -> str:
        """`text` with the printer's _vo_printer cutter_* and chute_* values written in and its `{% set` lines
        dropped, so its conditions on the toolhead's position read as tests of that position alone."""
        data = {**self._profile_data(printer, "cutter"), **self._profile_data(printer, "chute")}
        text = re.sub(r"\bp\.((?:cutter|chute)_\w+)(\|default\([^()]*\))?",
                      lambda m: data.get(m.group(1), m.group(0)), text)
        return "\n".join(line for line in text.splitlines() if not line.strip().startswith("{% set "))

    def _printer_cut(self, printer) -> str:
        """The common CUT_FILAMENT_1 as it runs on `printer`, with _VO_CUTTER_CUT inlined and _VO_CUTTER_STRIKE
        inlined as what it runs, the strike macro and then the move back out of the cutter."""
        common = PRINTER_MACRO_ROOT.parent / "macros/cold_cut.cfg"
        strike = self._section_gcode(common, "gcode_macro _VO_CUTTER_STRIKE_MOTION")
        cut = self._section_gcode(common, "gcode_macro CUT_FILAMENT_1").replace(
            "_VO_CUTTER_CUT", self._section_gcode(common, "gcode_macro _VO_CUTTER_CUT"))
        cut = re.sub(r"^\s*_VO_CUTTER_STRIKE EXIT_X=(\S+) EXIT_F=(\S+)\s*$",
                     lambda m: f"{strike}\nG1 X{m.group(1)} F{m.group(2)}", cut, flags=re.M)
        return re.sub(r"\{(-?[\d.]+)\}", r"\1", self._fill_profile(printer, cut))

    def _printer_chute(self, printer, name) -> str:
        """The common MOVE_TO_TRASH or _VO_CHUTE_APPROACH as it runs on `printer`, with _VO_CHUTE_MOVES inlined."""
        common = PRINTER_MACRO_ROOT.parent / "macros/motion.cfg"
        chute = self._section_gcode(common, f"gcode_macro {name}").replace(
            "_VO_CHUTE_MOVES", self._section_gcode(common, "gcode_macro _VO_CHUTE_MOVES"))
        return re.sub(r"\{(-?[\d.]+)\}", r"\1", self._fill_profile(printer, chute))

    def _section_gcode(self, path, name: str) -> str:
        lines = path.read_text(encoding="utf-8").splitlines()
        for section_name, header_index, end_index in iter_sections(lines):
            if section_name.lower() == name.lower():
                return "\n".join(line for _, line in extract_gcode_lines(lines, header_index + 1, end_index))
        self.fail(f"Missing section [{name}] in {path}")


class _MacroRun:
    """Runs G-code through a printer's installed macros as Klipper does: a macro renders when it runs, against the
    state left by the commands before it. Commands written here and macros named in `expand` run; every other
    command is recorded, and the few that change the state these checks read are applied."""

    def __init__(self, printer, status, expand=()):
        firmware = next(item for item in load_package_manifest().printers if item.id == printer).firmware[0]
        files, deleted, texts = stock_and_installed_files(printer, firmware)
        self.macros, _ = parse_macro_definitions(files, excluded_sections=deleted, texts=texts)
        self.status = status
        self.expand = {name.upper() for name in expand}
        self.variables = {}
        self.output = []
        self.env = jinja2.Environment("{%", "%}", "{", "}", extensions=["jinja2.ext.do"])
        run = self

        class Printer(dict):
            def __getitem__(self, name):
                if name.lower().startswith("gcode_macro "):
                    return run.macro_variables(name.split(None, 1)[1])
                return run.status[name]

        self.printer = Printer()

    def macro_variables(self, name):
        key = name.upper()
        if key not in self.variables:
            self.variables[key] = {
                option[len("variable_"):]: self._literal(value)
                for option, value in self.macros[key].options
                if option.startswith("variable_")
            }
        return self.variables[key]

    @staticmethod
    def _literal(value):
        try:
            return ast.literal_eval(value)
        except (SyntaxError, ValueError):
            return value

    @staticmethod
    def _params(command, raw):
        if re.fullmatch(r"[A-Z]\d+(\.\d+)?", command):
            return {word[0].upper(): word[1:] for word in raw.split()}
        return {key.upper(): value for key, _, value in (word.partition("=") for word in shlex.split(raw))}

    def run(self, script, top=True):
        for line in script.splitlines():
            line = strip_gcode_comment(line).strip()
            if not line:
                continue
            command, _, raw = line.partition(" ")
            key, params = command.upper(), self._params(command.upper(), raw)
            if key in self.macros and (top or key in self.expand):
                self._run_macro(key, params, raw)
            else:
                self.output.append(line)
                self._apply(key, params)
        return self

    def _run_macro(self, key, params, raw):
        body = "\n".join(strip_gcode_comment(line).strip() for _, line in self.macros[key].gcode_lines)
        context = dict(self.macro_variables(key))
        context.update(
            printer=self.printer,
            params=params,
            rawparams=raw,
            action_respond_info=lambda message: self.output.append(f"// {message}") or "",
            action_raise_error=lambda message: (_ for _ in ()).throw(AssertionError(message)),
        )
        self.run(self.env.from_string(body).render(context), top=False)

    def _apply(self, key, params):
        if key == "SET_GCODE_VARIABLE":
            variables = self.macro_variables(params["MACRO"])
            # Klipper refuses a variable the macro does not declare.
            if params["VARIABLE"].lower() not in variables:
                raise AssertionError(f"{params['MACRO']} has no variable {params['VARIABLE']}")
            variables[params["VARIABLE"].lower()] = ast.literal_eval(params["VALUE"])
        elif key == "SET_GCODE_OFFSET":
            origin = self.status["gcode_move"]["homing_origin"]
            if "Z" in params:
                origin["z"] = float(params["Z"])
            origin["z"] += float(params.get("Z_ADJUST", 0))
        elif key in ("SAVE_VARIABLE", "_VO_SAVE_VARIABLE_BASE"):
            self.status["save_variables"]["variables"][params["VARIABLE"]] = ast.literal_eval(params["VALUE"])
        elif key == "SET_HEATER_TEMPERATURE":
            heater = params["HEATER"] if params["HEATER"] in ("extruder", "heater_bed") else f"heater_generic {params['HEATER']}"
            self.status[heater]["target"] = float(params["TARGET"])

    def commands(self, name):
        return [self._params(name, line.partition(" ")[2]) for line in self.output if line.split(" ")[0] == name]


def _top_speed(printer):
    """The printer's max_velocity, mm/s, as Valve Oil's patch sets it on its first listed firmware."""
    manifest = load_package_manifest()
    firmware = next(item for item in manifest.printers if item.id == printer).firmware[0]
    patch = next(item for item in manifest.patches.set_options if item.id == "printer_max_velocity")
    return float(next(variant for variant in patch.variants if firmware in variant.firmwares).desired)


def _q2_status(z_offset=-0.05, **heaters):
    status = {
        "toolhead": {"extruder": "extruder", "homed_axes": "xyz", "estimated_print_time": 0.0,
                     "axis_maximum": {"x": 275.0, "y": 295.0, "z": 265.0},
                     "position": {"x": 135.0, "y": 135.0, "z": 10.0, "e": 0.0}},
        "gcode_move": {"homing_origin": {"z": 0.0}, "position": {"x": 135.0, "y": 135.0, "z": 10.0}},
        "save_variables": {"variables": {"z_offset": z_offset, "box_count": 0, "enable_box": 0}},
        "configfile": {"settings": {"idle_timeout": {"timeout": 43200}}},
        "pause_resume": {"is_paused": False},
        "print_stats": {"state": "printing", "filename": "test.gcode"},
        "heaters": {"available_heaters": ["heater_bed", "extruder", "heater_generic chamber"]},
        "fan_generic chamber_circulation_fan": {"speed": 0.0},
        "vo_print_offset": {"file_z_adjust": 0.0},
    }
    for heater in ("extruder", "heater_bed", "heater_generic chamber"):
        target, temperature = heaters.get(heater.split()[-1], (0.0, 25.0))
        status[heater] = {"target": target, "temperature": temperature}
    return status


@unittest.skipIf(jinja2 is None, "Jinja2 is not installed")
class RetainedFilamentReuseTest(unittest.TestCase):
    """A print start reuses the loaded filament only when the slot still holds the filament the last print left."""

    def start(self, slot_filament, retained):
        status = _q2_status()
        status["vo_macro_status"] = {"box_available": True}
        status["vo_load_alert"] = {"pauses": 0}
        status["box_extras"] = {}
        status["filament_switch_sensor filament_switch_sensor"] = {"filament_detected": True}
        status.setdefault("save_variables", {}).setdefault("variables", {}).update(
            vo_keep_loaded_between_prints=1, enable_box=1, box_count=1, retained_tool_ready=1, retained_slot="slot0",
            retained_filament_id=retained, retained_vendor_id=0, filament_slot0=slot_filament, vendor_slot0=0,
            slot_sync="slot0", value_t0="slot0")
        run = _MacroRun("q2", status)
        return run.run("OPTIMIZED_START_PRINT_FILAMENT_PREP EXTRUDER=0 FIRSTLAYERTEMP=250 PURGETEMP=270 BEDTEMP=80").output

    def test_same_filament_is_reused_whether_its_id_is_a_name_or_a_number(self):
        for slot_filament, retained in (("QFG90", "QFG90"), (18, "18")):
            with self.subTest(slot_filament=slot_filament, retained=retained):
                output = self.start(slot_filament, retained)
                self.assertFalse([line for line in output if line.startswith("BOX_PRINT_START")])
                self.assertIn(f"SAVE_VARIABLE VARIABLE=retained_filament_id VALUE='\"{slot_filament}\"'", output)

    def test_a_different_filament_in_the_slot_is_loaded_fresh(self):
        # A retained id saved as a number, as releases before 26.11.22.3 saved it, is loaded fresh once.
        for slot_filament, retained in (("QFG90", "QFA90"), ("QFG90", 0), (18, 19), (18, 18)):
            with self.subTest(slot_filament=slot_filament, retained=retained):
                self.assertTrue([line for line in self.start(slot_filament, retained) if line.startswith("BOX_PRINT_START")])


def _leaves_absolute(gcode):
    """Where gcode leaves the chute through the shared exit in absolute mode: a home may run in relative mode."""
    commands = _commands(gcode)
    start = commands.index("_VO_LEAVE_CHUTE")
    assert commands[start - 1] == "G90", commands[start - 1:start + 1]
    return start


@unittest.skipIf(jinja2 is None, "Jinja2 is not installed")
class ChuteExitTest(unittest.TestCase):
    """The Q2's chute is a pocket behind the bed that the toolhead leaves only straight forward."""

    def leave(self, printer, x, y, homed="xyz"):
        status = _q2_status()
        status["toolhead"]["homed_axes"] = homed
        status["gcode_move"]["position"].update(x=x, y=y)
        return _MacroRun(printer, status).run("_VO_LEAVE_CHUTE").output

    def test_nothing_moves_in_front_of_the_chute(self):
        self.assertEqual(self.leave("q2", 85.0, 270.0), [])

    def test_every_printer_comes_forward_to_the_beds_rear_edge(self):
        for printer in ("max4", "plus5", "smart5", "q2"):
            with self.subTest(printer=printer):
                km = _MacroRun(printer, _q2_status()).macro_variables("_km_globals")
                self.assertEqual(self.leave(printer, 85.0, 400.0),
                                 [f"G1 Y{km['print_max'][1]:g} F{km['travel_speed_xy']:g}"])

    def test_z_home_travel_leaves_the_chute_first(self):
        homing = (REPO_ROOT / "installer/klipper/printers/q2/homing.cfg").read_text(encoding="utf-8")
        z_raw = homing.split("[gcode_macro _VO_HOME_Z_FROM_SAFE_POINT_RAW]")[1].split("\n[")[0]
        self.assertLess(_leaves_absolute(z_raw), _commands(z_raw).index("_VO_MOVE_TO_Z_HOME_POINT"))

    def test_a_lone_x_home_leaves_the_chute_first(self):
        # The Max 4 homes Y with X, Y first, since its X/Y prep makes Y's position up too.
        for printer in ("plus5", "smart5", "q2"):
            with self.subTest(printer=printer):
                homing = (REPO_ROOT / f"installer/klipper/printers/{printer}/homing.cfg").read_text(encoding="utf-8")
                x_only = homing.split("{% if x_only %}")[1].split("{% endif %}")[0]
                self.assertLess(_leaves_absolute(x_only), _commands(x_only).index("_VO_HOME_X_AND_BACKOFF"))


@unittest.skipIf(jinja2 is None, "Jinja2 is not installed")
class Q2StockCompatibilityRunTest(unittest.TestCase):
    """The Q2's stock config lacks the macro library the common macros and QIDI's own Q2 macros meet in, so its
    compatibility file stands in for it. These run both through it."""

    WAIT = ("_GCODE_WAIT_WRAPPER", "_GCODE_WAIT_WRAPPER_INNER", "SET_HEATER_TEMPERATURE_SCALED")
    OFFSET = ("SET_ZOFFSET", "SAVE_ZOFFSET", "_KM_APPLY_PRINT_OFFSET", "M1002", "SAVE_VARIABLE", "PRINT_END",
              "CANCEL_PRINT")
    # A Valve Oil print captures the saved offset, applies it, is baby-stepped, and ends in QIDI's PRINT_END.
    VALVE_OIL_PRINT = "M1002 R1\nM1002 A1\nSET_GCODE_OFFSET Z_ADJUST=-0.02\nPRINT_END"
    # QIDI's PRINT_START zeroes the offset well before it applies the saved one.
    QIDI_PRINT_CANCELLED_EARLY = "SET_GCODE_OFFSET Z=0 MOVE=0\nCANCEL_PRINT"

    def test_heating_waits_for_a_target_set_in_the_same_command(self):
        run = _MacroRun("q2", _q2_status(), self.WAIT).run('VO_WAIT_HOTEND S=220')
        self.assertEqual(run.status["extruder"]["target"], 220.0)
        waits = run.commands("TEMPERATURE_WAIT")
        self.assertEqual(len(waits), 1, run.output)
        self.assertEqual((waits[0]["SENSOR"], float(waits[0]["MINIMUM"])), ("extruder", 219.0))

    def test_lowering_a_target_does_not_wait(self):
        run = _MacroRun("q2", _q2_status(extruder=(250.0, 250.0)), self.WAIT).run("VO_WAIT_HOTEND S=220")
        self.assertEqual(run.status["extruder"]["target"], 220.0)
        self.assertEqual(run.commands("TEMPERATURE_WAIT"), [])

    def test_chamber_request_above_qidis_limit_heats_and_waits_within_it(self):
        run = _MacroRun("q2", _q2_status(), self.WAIT).run("VO_WAIT_CHAMBER S=70")
        self.assertEqual(run.status["heater_generic chamber"]["target"], 65.0)
        waits = run.commands("TEMPERATURE_WAIT")
        self.assertEqual(len(waits), 1, run.output)
        self.assertLessEqual(float(waits[0]["MINIMUM"]), 63.0)

    def test_valve_oil_print_offset_is_applied_by_the_next_qidi_print(self):
        run = _MacroRun("q2", _q2_status(z_offset=-0.05), self.OFFSET).run(self.VALVE_OIL_PRINT)
        self.assertAlmostEqual(run.status["save_variables"]["variables"]["z_offset"], -0.07)
        run.run("PRINT_START BED=60 HOTEND=220")
        self.assertAlmostEqual(run.status["gcode_move"]["homing_origin"]["z"], -0.07)
        self.assertEqual(run.macro_variables("_km_apply_print_offset")["print_offset_applied"], 1)

    def test_touchscreen_rezero_is_applied_by_the_next_qidi_print(self):
        run = _MacroRun("q2", _q2_status(z_offset=-0.05), self.OFFSET).run(self.VALVE_OIL_PRINT)
        run.run("M4029")
        self.assertEqual(run.status["save_variables"]["variables"]["z_offset"], 0)
        run.run("PRINT_START BED=60 HOTEND=220")
        self.assertEqual(run.status["gcode_move"]["homing_origin"]["z"], 0.0)
        self.assertEqual(run.macro_variables("_km_apply_print_offset")["print_offset_applied"], 1)

    def test_qidi_print_cancelled_before_its_offset_is_applied_keeps_the_saved_offset(self):
        for end in ("PRINT_END", "CANCEL_PRINT", "VO_CANCEL_PRINT_ON_ERROR"):
            with self.subTest(end=end):
                run = _MacroRun("q2", _q2_status(z_offset=-0.05), self.OFFSET)
                run.run("PRINT_START BED=60 HOTEND=220\nSET_GCODE_OFFSET Z_ADJUST=-0.02")
                ended = len(run.output)
                run.run(end)
                saved = run.status["save_variables"]["variables"]["z_offset"]
                # An error cancel saves nothing and only drops the bed, as on the other printers.
                self.assertAlmostEqual(saved, -0.05 if end == "VO_CANCEL_PRINT_ON_ERROR" else -0.07)
                if end == "VO_CANCEL_PRINT_ON_ERROR":
                    self.assertEqual([line for line in run.output[ended:] if line.split()[0] in ("G0", "G1")],
                                     ["G1 Z50.0 F600"])
                run.run(self.QIDI_PRINT_CANCELLED_EARLY)
                self.assertAlmostEqual(run.status["save_variables"]["variables"]["z_offset"], saved)
