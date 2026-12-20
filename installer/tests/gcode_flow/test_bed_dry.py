"""Filament drying on the bed (bed_dry, installed as vo_bed_dry) on every printer: the moves before it heats, its
heaters and fans, how it ends, and the homing and print starts it refuses.

Operators dried filament on the bed from QIDI's touchscreen, and Valve Oil UI and the VO screen had no way to (issue
#704). Spools sit on the bed for up to 24 hours, so a home or print start during a dry would drive the bed into them,
and a dry that outlived Klipper's 12-hour idle timeout, or a restart, mustn't leave heaters on or off unexpectedly."""
from __future__ import annotations

import time
import unittest
from unittest import mock

from installer.runtime.locking import acquire
from installer.tests.gcode_flow import checks, printer as flow_printer, slicer
from installer.tests.gcode_flow.printer import FIRMWARE, FlowPrinter
from installer.tests.gcode_flow.qidi import BoxSetup
from installer.tests.klipper_fakes import load_extra

PRINTERS = (*FIRMWARE, "q2")
HOUR = 3600.
REFUSAL = "Filament is drying on the bed. Stop the dry first"
AUX = "fan_generic auxiliary_cooling_fan"
EXHAUST = "fan_generic chamber_circulation_fan"
# Where the bed waits on printers whose chamber heater's outlet a lower bed blocks (Z max 342, 310, and 265).
DRY_Z = {"max4": 302., "plus5": 142., "q2": 217.}


class BedDryTests(checks.FlowTestCase):
    def printer(self, printer_id, *, variables=None, homed="xyz", at=None):
        printer = FlowPrinter(printer_id, box=BoxSetup(), variables=variables)
        printer.idle(at=at or (150., 150., 20.))
        printer.toolhead.homed.intersection_update(homed)
        printer.responses.lines.clear()
        return printer

    def profile(self, printer):
        return printer.lookup_object("gcode_macro _vo_printer").variables

    def park(self, printer):
        """Where the dry leaves the toolhead: X at the chute's entrance, Y at chute_clear_y or chute_leave_y, and the
        bed at DRY_Z, above the chamber heater's outlet, else 10 mm above the bottom of Z's travel."""
        p = self.profile(printer)
        z_max = printer.status("toolhead")["axis_maximum"][2]
        return (float(p["chute_entrance_x"]), float(p.get("chute_clear_y", p["chute_leave_y"])),
                DRY_Z.get(printer.printer_id, z_max - 10.))

    def target(self, printer, name):
        obj = printer.lookup_object(name, None)
        return None if obj is None else printer.status(name)["target"]

    def heaters(self, printer):
        return self.target(printer, "heater_bed"), self.target(printer, "heater_generic chamber")

    def fan(self, printer, name):
        obj = printer.lookup_object(name, None)
        return None if obj is None else round(printer.status(name)["speed"], 2)

    def dry(self, printer):
        return printer.status("vo_bed_dry")

    def chamber_cap(self, printer_id):
        """65 °C on every printer with a chamber: the Q2 profile's chamber_max_temp, and 3 °C under the Max 4's and
        Plus 5's 68 °C chamber heater max_temp."""
        return None if printer_id == "smart5" else 65.

    def assert_drying(self, printer, temp, bed=None):
        chamber = self.chamber_cap(printer.printer_id)
        expected_bed = temp if bed is None else bed
        self.assertEqual(self.heaters(printer),
                         (expected_bed, None if chamber is None else min(temp, chamber)))
        self.assertEqual(self.dry(printer)["temperature"], expected_bed)
        self.assertIsNotNone(self.dry(printer)["end_time"])

    def assert_ended(self, printer, aux_before=0.):
        """Ended with the auxiliary fan at aux_before, on a printer that has one."""
        if printer.lookup_object(AUX, None) is None:
            aux_before = None
        self.assertEqual(self.dry(printer), {"temperature": None, "end_time": None})
        bed, chamber = self.heaters(printer)
        self.assertEqual(bed, 0.)
        self.assertIn(chamber, (None, 0.))
        self.assertEqual(self.fan(printer, AUX), aux_before)

    # ------------------------------------------------------------ starting
    def test_a_dry_homes_what_isnt_homed_parks_in_front_of_the_chute_and_heats_after_the_moves(self):
        """The spec's dry: X and Y homed and Z not on a Max 4 homes Z alone. Nothing homed homes X and Y together, then
        Z. From the chute the toolhead comes straight forward before crossing behind the bed, never entering the
        chute. The bed and chamber heat only once the moves have finished, so the operator places spools on a bed that
        has stopped."""
        for printer_id in PRINTERS:
            km = None
            for homed, at, homes in (("xy", None, ["G28 Z"]), ("", None, ["G28 X Y", "G28 Z"]),
                                     ("xyz", "chute", []), ("z", "chute", ["G28 X Y"])):
                with self.subTest(printer=printer_id, homed=homed, at=at):
                    printer = self.printer(printer_id, homed=homed)
                    km = printer.lookup_object("gcode_macro _km_globals").variables
                    if at == "chute":
                        printer.toolhead.set_position([km["park_x"], km["park_y"], 20., 0.])
                    printer.lookup_object(EXHAUST).set_speed_from_command(.4)
                    heated_at = []
                    bed = printer.lookup_object("heaters").lookup_heater("heater_bed")
                    set_temp = bed.set_temp

                    def record(degrees, bed=bed, set_temp=set_temp, printer=printer):
                        heated_at.append((tuple(round(v, 3) for v in printer.toolhead.get_position()[:3]),
                                          printer.toolhead.print_time <= printer.reactor.monotonic()))
                        set_temp(degrees)
                    bed.set_temp = record
                    since = len(printer.toolhead.moves)
                    printer.command("VO_BED_DRY TEMP=70 HOURS=12")
                    checks.assert_no_errors(self, printer)
                    self.assertEqual([c.line for c in printer.trace if c.name == "G28"], homes)
                    park = self.park(printer)
                    self.assertEqual(tuple(round(v, 3) for v in printer.toolhead.get_position()[:3]), park)
                    self.assertEqual(heated_at, [(park, True)])
                    checks.assert_rear_moves_around_the_chute(self, printer)
                    for move in printer.toolhead.moves[since:]:
                        self.assertFalse(checks.at_chute(printer, move.end[:2]) and move.start[:2] != move.end[:2],
                                         "the dry moved into the chute")
                    self.assert_drying(printer, 70.)
                    self.assertAlmostEqual(self.dry(printer)["end_time"], time.time() + 12 * HOUR, delta=60)
                    self.assertEqual(self.fan(printer, EXHAUST), 0.)
                    self.assertEqual(self.fan(printer, AUX), None if printer_id == "smart5" else .5)
                    self.assertTrue(any("Filament dries on the bed at 70 °C for 12 hours" in line
                                        for line in printer.responses.lines))

    def test_out_of_range_or_missing_values_are_refused_before_anything_moves_or_heats(self):
        for printer_id in PRINTERS:
            printer = self.printer(printer_id, homed="")
            for line, message in (("VO_BED_DRY TEMP=120 HOURS=12", "from 40 to 100 °C"),
                                  ("VO_BED_DRY TEMP=39 HOURS=12", "from 40 to 100 °C"),
                                  ("VO_BED_DRY HOURS=12", "from 40 to 100 °C"),
                                  ("VO_BED_DRY TEMP=70 HOURS=30", "from 1 to 24 hours"),
                                  ("VO_BED_DRY TEMP=70 HOURS=0.5", "from 1 to 24 hours"),
                                  ("VO_BED_DRY TEMP=70", "from 1 to 24 hours")):
                with self.subTest(printer=printer_id, line=line):
                    with self.assertRaisesRegex(printer.command_error, message):
                        printer.run(line)
                    self.assertEqual((printer.toolhead.moves, printer.status("toolhead")["homed_axes"]), ([], ""))
                    self.assertIn(self.heaters(printer), ((0., 0.), (0., None)))
                    self.assertIsNone(self.dry(printer)["end_time"])

    def test_hours_may_have_decimals(self):
        printer = self.printer("max4")
        printer.command("VO_BED_DRY TEMP=40 HOURS=1.5")
        self.assertAlmostEqual(self.dry(printer)["end_time"], time.time() + 1.5 * HOUR, delta=60)
        printer.reactor.advance(printer.reactor.monotonic() + 1.4 * HOUR)
        self.assert_drying(printer, 40.)
        printer.reactor.advance(printer.reactor.monotonic() + .2 * HOUR)
        self.assert_ended(printer)

    def test_a_dry_is_refused_during_a_print_or_pause_and_while_the_installer_runs(self):
        for printer_id in PRINTERS:
            with self.subTest(printer=printer_id, during="pause"):
                printer = self.printer(printer_id)
                printer.start_print(slicer.print_with_pause("orca", printer_id).text, nozzle=220.)
                self.assertEqual(printer.status("print_stats")["state"], "paused")
                moves = len(printer.toolhead.moves)
                with self.assertRaisesRegex(printer.command_error, "while a print is printing or paused"):
                    printer.run("VO_BED_DRY TEMP=70 HOURS=12")
                self.assertEqual(len(printer.toolhead.moves), moves)
                self.assertIsNone(self.dry(printer)["end_time"])
            with self.subTest(printer=printer_id, during="print"):
                printer = self.printer(printer_id)
                printer.print_file("VO_BED_DRY TEMP=70 HOURS=12\n")
                self.assertNotEqual(printer.status("print_stats")["state"], "complete")
                self.assertTrue(any("while a print is printing or paused" in line for line in printer.responses.errors))
                self.assertIsNone(self.dry(printer)["end_time"])
            with self.subTest(printer=printer_id, during="installer"):
                printer = self.printer(printer_id, homed="")
                with acquire(printer.root / ".vo_installer.lock"), \
                        self.assertRaisesRegex(printer.command_error, "installer is running"):
                    printer.run("VO_BED_DRY TEMP=70 HOURS=12")
                self.assertEqual(printer.toolhead.moves, [])
                self.assertEqual(self.dry(printer)["end_time"], None)

    def test_the_chamber_holds_within_the_printers_cap_and_a_printer_without_one_heats_only_the_bed(self):
        """A 90 °C dry heats the Max 4's, Plus 5's, and Q2's chamber to 65 °C. The Smart 5 has no chamber heater or
        auxiliary fan, and its bed holds at the 80 °C QIDI advertises for it."""
        for printer_id in PRINTERS:
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                printer.command("VO_BED_DRY TEMP=90 HOURS=12")
                checks.assert_no_errors(self, printer)
                self.assert_drying(printer, 90., bed=80. if printer_id == "smart5" else 90.)
                self.assertEqual(self.fan(printer, EXHAUST), 0.)

    # ------------------------------------------------------------- the fan
    def test_the_auxiliary_fan_runs_at_the_saved_speed_without_slowing_a_faster_fan_and_goes_back_at_the_end(self):
        for printer_id in ("max4", "plus5", "q2"):
            for saved, before, during in ((None, 0., .5), (75, .2, .75), (50, 1., 1.), (0, .3, .3)):
                with self.subTest(printer=printer_id, saved=saved, before=before):
                    variables = {} if saved is None else {"vo_chamber_heat_aux_fan": saved}
                    printer = self.printer(printer_id, variables=variables)
                    printer.command("M106 P2 S%d" % round(before * 255))
                    before = self.fan(printer, AUX)
                    printer.command("VO_BED_DRY TEMP=70 HOURS=2")
                    self.assertEqual(self.fan(printer, AUX), during)
                    printer.command("VO_BED_DRY_STOP")
                    self.assert_ended(printer, before)

    # ------------------------------------------------------------ ending
    def test_the_dry_ends_on_time_on_stop_and_when_the_bed_is_turned_off_and_nothing_moves(self):
        for printer_id in PRINTERS:
            for how in ("time", "stop", "M140 S0", "TURN_OFF_HEATERS"):
                with self.subTest(printer=printer_id, how=how):
                    printer = self.printer(printer_id)
                    printer.command("VO_BED_DRY TEMP=70 HOURS=12")
                    moves = len(printer.toolhead.moves)
                    printer.responses.lines.clear()
                    if how == "time":
                        printer.reactor.advance(printer.reactor.monotonic() + 12 * HOUR - 60)
                        self.assert_drying(printer, 70.)
                        printer.reactor.advance(printer.reactor.monotonic() + 61)
                        message = "The bed dry has finished"
                    elif how == "stop":
                        printer.command("VO_BED_DRY_STOP")
                        message = "The bed dry stopped"
                    else:
                        printer.command(how)
                        printer.reactor.advance(printer.reactor.monotonic() + 2)
                        message = "The bed dry ended as the bed was turned off"
                    self.assert_ended(printer)
                    self.assertEqual(len(printer.toolhead.moves), moves)
                    self.assertTrue(any(message in line for line in printer.responses.lines), printer.responses.lines)
                    checks.assert_no_errors(self, printer)
                    # Once it has ended, homing runs again.
                    printer.command("G28")
                    checks.assert_no_errors(self, printer)

    def test_another_bed_temperature_keeps_the_dry_running(self):
        for printer_id in PRINTERS:
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                printer.command("VO_BED_DRY TEMP=70 HOURS=12")
                end = self.dry(printer)["end_time"]
                printer.command("M140 S80")
                printer.reactor.advance(printer.reactor.monotonic() + 10)
                self.assertEqual(self.dry(printer), {"temperature": 70., "end_time": end})
                self.assertEqual(self.target(printer, "heater_bed"), 80.)
                printer.reactor.advance(printer.reactor.monotonic() + 12 * HOUR)
                self.assert_ended(printer)

    def test_the_idle_timeout_leaves_a_24_hour_dry_heating(self):
        """Klipper's 12-hour idle timeout runs [idle_timeout] gcode, whose M140 S0, M141 S0, and _KM_IDLE_TIMEOUT turn
        every heater off, and then reports idle. The dry keeps the bed and chamber through it, even if its once-a-second
        check runs while the script is in progress, and ends after its 24 hours."""
        for printer_id in PRINTERS:
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                printer.command("VO_BED_DRY TEMP=70 HOURS=24")
                end = self.dry(printer)["end_time"]
                printer.reactor.advance(printer.reactor.monotonic() + 12 * HOUR)
                idle = printer.lookup_object("idle_timeout")
                script = printer.config.getsection("idle_timeout").get("gcode")
                with mock.patch.object(idle, "get_status", return_value={"state": "Printing", "printing_time": 0.}):
                    printer.run(script)
                    self.assertEqual(self.target(printer, "heater_bed"), 0.)
                    printer.reactor.advance(printer.reactor.monotonic() + 3)
                printer.send_event("idle_timeout:idle", printer.toolhead.get_last_move_time())
                printer.reactor.advance(printer.reactor.monotonic() + 3)
                self.assert_drying(printer, 70.)
                self.assertEqual(self.dry(printer)["end_time"], end)
                printer.reactor.advance(printer.reactor.monotonic() + 12 * HOUR)
                self.assert_ended(printer)

    def test_a_restart_during_a_dry_leaves_nothing_heating_and_no_dry(self):
        """Nothing is saved: a Klipper restart or power cut starts every heater at 0, and no dry is reported."""
        for printer_id in PRINTERS:
            with self.subTest(printer=printer_id):
                printer = self.printer(printer_id)
                saved = (printer.config_root / "saved_variables.cfg").read_text()
                printer.command("VO_BED_DRY TEMP=70 HOURS=12")
                self.assertEqual((printer.config_root / "saved_variables.cfg").read_text(), saved)
                with mock.patch.object(flow_printer, "installed_printer_data", return_value=printer.root):
                    restarted = FlowPrinter(printer_id, box=BoxSetup())
                self.assertEqual(self.dry(restarted), {"temperature": None, "end_time": None})
                self.assertIn(self.heaters(restarted), ((0., 0.), (0., None)))
                restarted.reactor.advance(restarted.reactor.monotonic() + 13 * HOUR)
                self.assertIn(self.heaters(restarted), ((0., 0.), (0., None)))

    # ------------------------------------------------------------ refusals
    def test_homing_and_print_starts_are_refused_during_a_dry_and_leave_it_alone(self):
        """Spools sit on the bed. G28, the commands that home through it, the slicer's and touchscreen's print starts,
        and QIDI's power-loss resume stop with the same message, nothing moves, and the dry, heaters, and fans carry
        on. Once the dry ends a print starts as it would have."""
        print_guard = load_extra("print_guard")
        for printer_id in PRINTERS:
            printer = self.printer(printer_id)
            printer.command("VO_BED_DRY TEMP=70 HOURS=12")
            dry = self.dry(printer)
            heaters = self.heaters(printer)
            fans = self.fan(printer, AUX), self.fan(printer, EXHAUST)
            (printer.root / ".cache" / "job.gcode").write_text("M118 MSG=print_pass\n")
            commands = ["G28", "G28 X Y", "G28 Z", "G28 O X Y", "VO_PROBE_ACCURACY_CENTER",
                        "VO_BED_DRY TEMP=80 HOURS=2", "SDCARD_PRINT_FILE FILENAME=job.gcode"]
            commands += [name for name in print_guard.PRINT_COMMANDS
                         if name != "SDCARD_PRINT_FILE" and name in printer.gcode.ready_gcode_handlers]
            for command in commands:
                with self.subTest(printer=printer_id, command=command):
                    moves = len(printer.toolhead.moves)
                    with self.assertRaisesRegex(printer.command_error, REFUSAL):
                        printer.run(command)
                    printer.reactor.advance(printer.reactor.monotonic() + 2)
                    self.assertEqual(len(printer.toolhead.moves), moves)
                    self.assertFalse(printer.status("virtual_sdcard")["is_active"])
                    self.assertEqual(self.dry(printer), dry)
                    self.assertEqual(self.heaters(printer), heaters)
                    self.assertEqual((self.fan(printer, AUX), self.fan(printer, EXHAUST)), fans)
            with self.subTest(printer=printer_id, after="stop"):
                printer.command("VO_BED_DRY_STOP")
                printer.print_file("M118 MSG=print_pass\n")
                self.assertEqual(printer.status("print_stats")["state"], "complete")


class _Section:
    def __init__(self, options):
        self.options = options

    def get(self, option, default=None):
        return self.options.get(option, default)


class _Config:
    """The few sections vo_bed_dry's load_config reads, and nothing else."""

    def __init__(self, sections):
        self.sections = sections

    def has_section(self, name):
        return name in self.sections

    def getsection(self, name):
        return _Section(self.sections[name])


class EnclosureTests(unittest.TestCase):
    def test_only_a_printer_with_a_chamber_heater_or_an_enclosed_profile_dries_filament(self):
        """The Q2C is a Q2 without the chamber: it runs the Q2's profile and has no chamber heater, so it gets no
        commands and no status, and neither Valve Oil UI nor the VO screen offers Dry."""
        bed_dry = load_extra("bed_dry")
        q2_profile = {"variable_chamber_max_temp": "65"}
        self.assertTrue(bed_dry.enclosed(_Config({"heater_generic chamber": {}, "gcode_macro _vo_printer": q2_profile})))
        self.assertTrue(bed_dry.enclosed(_Config({"gcode_macro _vo_printer": {"variable_enclosed": "True"}})))
        q2c = _Config({"gcode_macro _vo_printer": q2_profile})
        self.assertFalse(bed_dry.enclosed(q2c))
        inert = bed_dry.load_config(q2c)
        self.assertFalse(hasattr(inert, "get_status"))
        self.assertFalse(inert.drying())

    def test_every_supported_printer_but_the_q2c_dries_filament(self):
        for printer_id in PRINTERS:
            with self.subTest(printer=printer_id):
                printer = FlowPrinter(printer_id, box=BoxSetup())
                self.assertIn("VO_BED_DRY", printer.gcode.ready_gcode_handlers)
                self.assertIn("temperature", printer.status("vo_bed_dry"))


if __name__ == "__main__":
    unittest.main()
