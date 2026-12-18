"""The ordering check (installer/tests/safety/ordering/): it finds a background actor that moves the toolhead while a
probe runs and names its source line, it offers events at every point of a flow, a counterexample it prints replays
alone by its id, and a run judges every case the same with any number of jobs and as its replay does."""
from __future__ import annotations

import inspect
import io
import logging
import random
import time
import unittest
from contextlib import redirect_stdout

from installer.tests.safety.ordering import cli, events, explore, flows, observe

PRINTER = "max4"


def scratch_mover(printer):
    """A Valve Oil-style timer, armed far ahead, that moves X on the toolhead when it fires, without the G-code
    lock."""
    def vo_scratch_move(eventtime):
        printer.toolhead.manual_move([60., None, None], 100.)
        return printer.reactor.NEVER
    vo_scratch_move.ordering_actor = "vo_scratch"
    printer.reactor.register_timer(vo_scratch_move, printer.reactor.monotonic() + 100000.)
    return vo_scratch_move


def _homed(printer):
    printer.idle(at=(150., 150., 10.))
    scratch_mover(printer)


SCRATCH_START = flows.StartState("scratch", flows.START_STATES["no_box"].box, prepare=_homed)
SCRATCH_FLOW = flows.Flow("scratch probe", lambda run: [flows.command("BED_MESH_CALIBRATE")], ("scratch",))


class OrderingCheckTests(unittest.TestCase):
    # Per test, not per class, so the runner can spread the tests over its workers.
    def setUp(self):
        logging.disable(logging.CRITICAL)
        self.addCleanup(logging.disable, logging.NOTSET)
        self.addCleanup(explore.close_printers)

    def explore(self, flow, start):
        explorer = explore.Explorer(jobs=4)
        explorer.operator_commands[PRINTER] = []
        explorer.run_flow(PRINTER, flow, start)
        explorer._reap(0)
        return explorer

    def test_a_timer_that_moves_x_during_a_probe_fails_one_mover_with_its_source_line(self):
        flows.START_STATES[SCRATCH_START.name] = SCRATCH_START
        flows.FLOWS[SCRATCH_FLOW.name] = SCRATCH_FLOW
        self.addCleanup(flows.START_STATES.pop, SCRATCH_START.name)
        self.addCleanup(flows.FLOWS.pop, SCRATCH_FLOW.name)
        explorer = self.explore(SCRATCH_FLOW, SCRATCH_START)
        failures = [(result, violation) for result in explorer.results if result.status == "fail"
                    for violation in result.violations if violation["property"] == "S2.1"]
        self.assertTrue(failures, [r.__dict__ for r in explorer.results if r.status != "pass"][:3])
        result, violation = failures[0]
        self.assertEqual(violation["message"], "vo_scratch (no command) moved the toolhead while flow ran "
                                               "BED_MESH_CALIBRATE")
        line = inspect.getsourcelines(scratch_mover)[1] + 3
        self.assertEqual(result.source, "installer/tests/safety/test_ordering.py:%d" % (line,))
        text = cli.format_failure(result, violation)
        for part in ("S2.1 One mover:", "printer: max4; flow: scratch probe; start state: scratch", "injected:",
                     "broke at:", "replay: python3 scripts/check_safety.py --replay '%s'" % (result.replay,),
                     "Fix the code so the property holds."):
            self.assertIn(part, text)

        # The same case replays alone by its id.
        out = io.StringIO()
        with redirect_stdout(out):
            code = cli.run(["--replay", result.replay])
        self.assertEqual(code, 1)
        self.assertIn("%s: fail" % (result.replay,), out.getvalue())
        self.assertIn("vo_scratch (no command) moved the toolhead while", out.getvalue())

    def test_every_max_4_flow_has_points_with_events(self):
        """Each flow that runs on the Max 4 reaches points, and each point offers events to inject."""
        for flow in flows.FLOWS.values():
            if flow.deep_only or PRINTER not in flow.printers:
                continue
            start = flows.START_STATES[flow.starts[0]]
            with self.subTest(flow=flow.name):
                counted = {"points": 0, "events": 0}

                class Counting(explore.Explorer):
                    def at_point(self, run, point):
                        counted["points"] += 1
                        counted["events"] += len(explore.event_sources.events_at(self, run, point))

                explorer = Counting(jobs=1)
                explorer.operator_commands[PRINTER] = ["M104"]
                run = explore.Run(PRINTER, flow, start, explorer)
                run.drive()
                self.assertGreater(counted["points"], 0)
                self.assertGreaterEqual(counted["events"], counted["points"])
                self.assertFalse(run.checker.found, [v.message for v in run.checker.found])

    def test_a_run_judges_each_case_the_same_with_any_number_of_jobs_and_as_its_replay_does(self):
        """A print the operator cancels, with G92, M104, and TRY_INTO_EXTRUDER for operator commands: the children it
        forks, their verdicts, and the properties each breaks are the same with one job and with three, and each case's
        verdict is its replay's. QIDI's TRY_INTO_EXTRUDER on the idle printer before the print pushes filament out over
        the bed (known.yaml), so some cases fail."""
        flow, start = flows.FLOWS["cancel"], flows.START_STATES["no_box"]
        commands = ["G92", "M104", "TRY_INTO_EXTRUDER"]

        def run(jobs):
            explorer = explore.Explorer(jobs=jobs)
            explorer.operator_commands[PRINTER] = commands
            explorer.run_flow(PRINTER, flow, start)
            explorer._reap(0)
            return {result.replay: (result.status, sorted((v["property"], v["message"]) for v in result.violations))
                    for result in explorer.results}

        one, three = run(1), run(3)
        self.assertEqual(one, three)
        self.assertIn("fail", {status for status, _ in one.values()})
        # Every failure, and the first passes and gaps by id, replay alone to the same verdict.
        cases = sorted(replay for replay, (status, _) in one.items() if status == "fail")
        for status in ("pass", "gap"):
            cases += sorted(replay for replay, (other, _) in one.items() if other == status)[:4]
        for replay in cases:
            with self.subTest(replay=replay):
                replayer = explore.Replayer(replay)
                replayer.operator_commands[PRINTER] = commands
                result = replayer.replay()
                self.assertEqual((result.status, sorted((v["property"], v["message"]) for v in result.violations)),
                                 one[replay])

    def test_a_deep_case_replays_with_a_command_the_pr_depth_phases_leave_out(self):
        """The deep run sends every operator command at every boundary, not only in the phases it changes something
        in, and its cases replay alone to the same verdict."""
        flow = flows.Flow("two lines", lambda run: [
            ("start position", flows._ready_to_print),
            flows.print_text("two lines", "G1 X155 Y150 E0.5 F3000\nG1 X160 Y150 E0.5 F3000\n")], ("no_box",))
        flows.FLOWS[flow.name] = flow
        self.addCleanup(flows.FLOWS.pop, flow.name)
        # M104 changes something only on an idle printer, so PR depth wouldn't send it during the print.
        commands = {"M104": ["idle"]}
        explorer = explore.Explorer(deep=True, jobs=4)
        explorer.operator_commands[PRINTER] = commands
        explorer.run_flow(PRINTER, flow, flows.START_STATES["no_box"])
        explorer._reap(0)
        printing = sorted((result.replay, result.status) for result in explorer.results
                          if result.event == "operator sends M104" and result.point.startswith("L."))
        self.assertTrue(printing)
        for replay, status in printing[:3]:
            with self.subTest(replay=replay):
                replayer = explore.Replayer(replay)
                replayer.operator_commands[PRINTER] = commands
                self.assertEqual(replayer.replay().status, status)

    def test_the_wall_clock_runs_on_the_simulated_clock(self):
        """While the check runs a flow, time.time() is a fixed epoch plus the printer's clock, so a module that reads
        it, such as box_heat for its end times, reads the same in every run."""
        start = flows.START_STATES["box"]
        real = time.time
        ends = []
        for _ in range(2):
            with events.simulated_wall_clock():
                run = explore.Run(PRINTER, None, start)
                printer = run.printer
                self.assertEqual(time.time(), events.WALL_EPOCH + printer.reactor.monotonic())
                printer.reactor.advance(printer.reactor.monotonic() + 1.5)
                now = printer.reactor.monotonic()
                self.assertEqual(time.time(), events.WALL_EPOCH + now)
                printer.command("BOX_START_DRYING BOX=1 TEMP=50 TIME=1")
                ends.append((printer.status("vo_box_heat")["end_times"][0], round(events.WALL_EPOCH + now + 3600.)))
            self.assertIs(time.time, real)
            # Long enough that the real clock's whole second would differ.
            time.sleep(1.1)
        self.assertEqual(ends[0], ends[1])
        self.assertEqual(ends[0][0], ends[0][1])

    def test_a_clock_taken_during_a_run_reads_the_real_time_after_it(self):
        """A module first imported while a flow runs keeps the stand-in clock wherever it took time.time as a default
        argument, as qidi_package.free_up_space does, and the test worker goes on to run other tests with it."""
        # A Run built outside a block, as an earlier test in this worker may have built one, doesn't move the clock of
        # the next block.
        explore.Run(PRINTER, None, flows.START_STATES["no_box"]).printer.reactor.advance(1010.)
        with events.simulated_wall_clock():
            taken = time.time
            self.assertEqual(taken(), events.WALL_EPOCH)
        self.assertLess(abs(taken() - time.time()), 60.)

    def test_each_run_draws_the_same_random_numbers(self):
        """Valve Oil's Z home draws its point with Jinja's random filter, so each run starts the random numbers
        afresh, and a child and its replay draw the same."""
        draws = []
        for _ in range(2):
            explore.Run(PRINTER, None, flows.START_STATES["no_box"])
            draws.append(random.random())
        self.assertEqual(draws[0], draws[1])

    def test_background_actor_names(self):
        self.assertTrue(observe.is_background("vo_box_rfid"))
        self.assertTrue(observe.is_background("qidi:Vendor.heating_handler"))
        self.assertFalse(observe.is_background(observe.FLOW))
        self.assertFalse(observe.is_background(observe.PRINT))
        self.assertFalse(observe.is_background(observe.OPERATOR + "PAUSE"))


if __name__ == "__main__":
    unittest.main()
