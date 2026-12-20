"""The Q2's Box buffer monitoring around print start and filament changes. QIDI's Q2 Box keeps the loaded slot's motor
synced to the extruder and feeds faster while the buffer asks for filament, but only while BUFFER_MONITORING is on
(qidi.Vendor.cmd_BUFFER_MONITORING). QIDI's Q2 PRINT_START turns it off before the Box load and on before printing.
Its change G-code turns it off after TOOL_CHANGE_START, and before TOOL_CHANGE_END sends INIT_SYNC_BUFFER_STATE, which
gears the loaded slot to the extruder again, and turns it on. TOOL_CHANGE_END run with it off resets the buffer and
leaves the slot off the extruder (qidi.Vendor.cmd_TOOL_CHANGE_END), so the Box fed nothing after Valve Oil's change and
the new filament stalled (issue #795), or with monitoring on QIDI paused with QDE_004_013 (issue #809)."""
from __future__ import annotations

import unittest

from installer.tests.gcode_flow import checks, slicer
from installer.tests.gcode_flow.printer import FIRMWARE, FlowPrinter
from installer.tests.gcode_flow.qidi import BoxSetup

ONE_SLOT = dict(boxes=1, enable_box=1, tools={0: "slot0", 1: "slot1"}, loaded_slot="slot0", current_tool=0)
# Keep filament loaded between prints, with the last print's tool, slot, and filament still at the toolhead.
KEPT = {"vo_keep_loaded_between_prints": 1, "retained_tool_ready": 1, "retained_slot": "slot0",
        "slot_sync": "slot0", "filament_slot0": "QFA94", "retained_filament_id": "QFA94",
        "vendor_slot0": 1, "retained_vendor_id": 1}


def names(printer):
    return [command.name for command in printer.trace]


def geared(printer):
    """The slots geared to the extruder, which the Box feeds as the extruder takes."""
    return [slot for slot, stepper in printer.vendor.steppers.items() if stepper.extruder_stepper.synced == "extruder"]


def monitoring(printer):
    return [command.line for command in printer.trace if command.name == "BUFFER_MONITORING"]


class Q2BufferMonitoringTests(checks.FlowTestCase):
    def test_print_start_turns_monitoring_off_for_the_box_load_and_on_before_the_prime_line(self):
        cases = (("Box load", {}, ["BUFFER_MONITORING ENABLE=0", "BUFFER_MONITORING ENABLE=1"], [False, True]),
                 ("kept loaded", KEPT, ["BUFFER_MONITORING ENABLE=1"], [True]))
        for slicer_name in slicer.PACKS:
            for name, variables, lines, settings in cases:
                with self.subTest(slicer=slicer_name, case=name):
                    printer = FlowPrinter("q2", box=BoxSetup(**ONE_SLOT), variables=variables)
                    printer.set_filament_detected(True)
                    job = slicer.print_from_start(slicer_name, "q2", filaments=[slicer.Filament()] * 2, tool=0)
                    printer.print_file(job.text)
                    checks.assert_no_errors(self, printer)
                    self.assertEqual(printer.status("print_stats")["state"], "complete")
                    self.assertEqual(monitoring(printer), lines)
                    self.assertEqual(printer.vendor.buffer_monitoring, settings)
                    trace = names(printer)
                    on = trace.index("BUFFER_MONITORING", trace.index("BOX_PRINT_START") if not variables else 0)
                    if not variables:
                        self.assertLess(trace.index("BUFFER_MONITORING"), trace.index("BOX_PRINT_START"))
                    # On before anything extrudes on the prime line.
                    self.assertLess(on, trace.index("_VO_PRIME_LINE_DRAW"))

    def test_a_filament_change_turns_monitoring_off_for_the_change_and_on_after_it(self):
        filaments = [slicer.Filament(temperature=220), slicer.Filament(temperature=230, range_high=250)]
        for slicer_name in slicer.PACKS:
            with self.subTest(slicer=slicer_name):
                printer = FlowPrinter("q2", box=BoxSetup(**ONE_SLOT))
                job = slicer.print_with_change(slicer_name, "q2", filaments=filaments, current=0, following=1)
                printer.start_print(job.text)
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.status("print_stats")["state"], "complete")
                self.assertEqual(printer.vendor.buffer_monitoring, [False, True])
                # The Box feeds the new slot as the extruder takes it.
                self.assertEqual(geared(printer), ["slot1"])
                trace = names(printer)
                start, end = trace.index("TOOL_CHANGE_START"), trace.index("TOOL_CHANGE_END")
                off, on = [i for i, name in enumerate(trace) if name == "BUFFER_MONITORING"]
                self.assertLess(start, off)
                self.assertLess(off, trace.index("T_MANAGER"))
                # Valve Oil's TOOL_CHANGE_END resets the buffer, which gears the new slot to the extruder, and turns
                # monitoring on before QIDI's TOOL_CHANGE_END, whose own reset would ungear it.
                self.assertLess(end, trace.index("INIT_SYNC_BUFFER_STATE"))
                self.assertLess(trace.index("INIT_SYNC_BUFFER_STATE"), on)
                # On before the print's next extrusion.
                lines = [command.line for command in printer.trace]
                self.assertLess(on, lines.index("G1 E0.8 F2100", end))

    def test_a_change_from_qidis_change_g_code_is_left_as_it_was(self):
        """QIDI's Q2 change G-code sends INIT_SYNC_BUFFER_STATE and turns monitoring on itself, so Valve Oil adds
        neither again."""
        filaments = [slicer.Filament(temperature=220), slicer.Filament(temperature=230, range_high=250)]
        printer = FlowPrinter("q2", box=BoxSetup(**ONE_SLOT))
        job = slicer.print_with_change("orca", "q2", filaments=filaments, current=0, following=1)
        text = job.text.replace("TOOL_CHANGE_END", "INIT_SYNC_BUFFER_STATE\nBUFFER_MONITORING ENABLE=1\nTOOL_CHANGE_END", 1)
        printer.start_print(text)
        checks.assert_no_errors(self, printer)
        self.assertEqual(printer.status("print_stats")["state"], "complete")
        self.assertEqual(printer.vendor.buffer_monitoring, [False, True])
        self.assertEqual(names(printer).count("INIT_SYNC_BUFFER_STATE"), 1)
        self.assertEqual(geared(printer), ["slot1"])

    def test_a_pause_turns_monitoring_off_and_the_resume_turns_it_back_on(self):
        """QIDI's Q2 PAUSE turns it off and its RESUME_PRINT on again, which Valve Oil's RESUME reaches through
        QIDI's TRY_RESUME_PRINT with the Box on."""
        printer = FlowPrinter("q2", box=BoxSetup(**ONE_SLOT))
        printer.start_print(slicer.print_with_pause("orca", "q2").text)
        self.assertEqual(printer.status("print_stats")["state"], "paused")
        self.assertEqual(printer.vendor.buffer_monitoring, [False])
        printer.command("RESUME")
        checks.assert_no_errors(self, printer)
        self.assertEqual(printer.status("print_stats")["state"], "complete")
        self.assertEqual(printer.vendor.buffer_monitoring, [False, True])

    def test_nothing_turns_monitoring_on_with_the_box_off_or_on_other_printers(self):
        filaments = [slicer.Filament(temperature=220), slicer.Filament(temperature=230, range_high=250)]
        box_off = dict(ONE_SLOT, enable_box=0)
        cases = [("q2", "Box off", box_off)] + [(printer_id, "Box on", ONE_SLOT) for printer_id in FIRMWARE]
        for printer_id, name, box in cases:
            with self.subTest(printer=printer_id, case=name):
                printer = FlowPrinter(printer_id, box=BoxSetup(**box))
                printer.set_filament_detected(True)
                start = slicer.print_from_start("orca", printer_id, filaments=filaments, tool=0)
                change = slicer.print_with_change("orca", printer_id, filaments=filaments, current=0, following=1)
                printer.print_file(start.text + "\n" + change.text)
                checks.assert_no_errors(self, printer)
                self.assertEqual(printer.status("print_stats")["state"], "complete")
                self.assertEqual(monitoring(printer), [])


if __name__ == "__main__":
    unittest.main()
