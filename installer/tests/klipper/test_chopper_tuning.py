"""vo_chopper_tuning (installer/klipper/extras/chopper_tuning.py), X/Y chopper register tuning.

The module writes candidate chopper registers to the X/Y drivers while it measures. A register left behind changes
how every later print runs, a register on the driver during a sensorless home changes where StallGuard stops the
motor, TOFF 0 switches a driver off under a moving toolhead, and a stroke outside the calibration area can hit the
Plus 5's rear frame behind Y320. Upstream re-homes on candidate registers and saves by restarting Klipper. These tests
build each printer from its stock printer.cfg and Valve Oil's printer profile, with Klipper's own TMC field helper
and register layout for its X/Y drivers, run the module beside phase correction against a scripted vo-services
chopper-tuning, and check what the drivers were sent and when, what moved, what each capture holds, and what the
printer and printer.cfg are left with."""
from __future__ import annotations

import ast
import configparser
import contextlib
import importlib
import json
import math
import os
import re
import sys
import types
import unittest
from pathlib import Path

from installer.tests.helpers import REPO_ROOT, temp_path
from installer.tests.klipper import test_phase_correction as pcfakes
from installer.tests.klipper_fakes import CommandError, load_extra

chopper = load_extra("chopper_tuning")
phase_correction = pcfakes.phase_correction

KLIPPY = REPO_ROOT / "klipper/klippy"
PACKAGE = "vo_test_klippy_extras"
FIELDS = ("tbl", "toff", "hstrt", "hend", "tpfd")
# Klipper's TMC2240 defaults, which QIDI's config leaves in place on the Plus 5 and Q2.
STOCK = {"tbl": 2, "toff": 3, "hstrt": 5, "hend": 2, "tpfd": 4}
TUNED = {"tbl": 1, "toff": 4, "hstrt": 3, "hend": 2, "tpfd": 4}
OTHER = {"tbl": 3, "toff": 5, "hstrt": 4, "hend": 1, "tpfd": 2}
TRAVEL = (150., 10.)


def klipper_driver(driver: str):
    """Klipper's own extras/<driver>.py from this tree, imported as part of a package so its relative imports work.
    Its FieldHelper and register layout are the ones the module meets on a printer."""
    name = f"{PACKAGE}.{driver}"
    if name not in sys.modules:
        if PACKAGE not in sys.modules:
            package = types.ModuleType(PACKAGE)
            package.__path__ = [str(KLIPPY / "extras")]
            sys.modules[PACKAGE] = package
        stand_ins = [n for n in ("mcu", "stepper", "chelper", "vo_klippy") if n not in sys.modules]
        for n in stand_ins:
            sys.modules[n] = types.ModuleType(n)
        try:
            importlib.import_module(name)
        finally:
            for n in stand_ins:
                sys.modules.pop(n, None)
    return sys.modules[name]


def config_defaults(module) -> dict:
    """Every register default the driver module sets from the config, as Klipper does without a driver_ option."""
    text = Path(module.__file__).read_text(encoding="utf-8")
    return {name: int(ast.literal_eval(value)) for name, value in
            re.findall(r'set_config_field\(config, "(\w+)", ([^)]+)\)', text)}


def read_cfg(text: str) -> configparser.RawConfigParser:
    parser = configparser.RawConfigParser(strict=False, inline_comment_prefixes=("#", ";"))
    parser.read_string(text.split("#*# <---")[0])
    return parser


def printer_config(printer_id: str):
    """The newest stock printer.cfg of a printer, and Valve Oil's printer profile for it."""
    firmware = sorted((REPO_ROOT / f"installer/stock/qidi-{printer_id}-defaults/firmwares").iterdir())[-1]
    stock = read_cfg((firmware / "config/printer.cfg").read_text(encoding="utf-8"))
    profile = read_cfg((REPO_ROOT / f"installer/klipper/printers/{printer_id}/printer_profile.cfg")
                       .read_text(encoding="utf-8"))
    return stock, profile


def value(parser, section, option, default=None):
    if not parser.has_option(section, option):
        return default
    return parser.get(section, option).split("#")[0].strip()


# ---------------------------------------------------------------------------------------------- the drivers
class McuTmc:
    """The driver chip behind Klipper's MCU_TMC_SPI: what it was sent, in order, and what it reports."""

    def __init__(self, printer, name, module, fields):
        self.printer, self.name, self.module, self.fields = printer, name, module, fields
        # The chip's registers, as Klipper's start sends its cache.
        self.chip = dict(fields.registers)
        self.flags: list[str] = []
        self.temperature = 50.
        self.fail_writes = False

    def set_register(self, reg, val, print_time=None):
        if self.fail_writes:
            raise CommandError("Unable to write tmc spi '%s' register %s" % (self.name, reg))
        self.chip[reg] = val
        self.printer.events.append(("write", self.name, reg, val, print_time))

    def get_register(self, reg):
        if reg == "DRV_STATUS":
            out = 0
            for flag in self.flags:
                out |= self.module.Fields["DRV_STATUS"][flag]
            return out
        if reg == "ADC_TEMP":
            return int(round(self.temperature * 7.7 + 2038))
        if reg == "MSCNT":
            stepper = self.printer.stepper(self.name)
            sign = 1 if stepper.inverted else -1
            return (4 + sign * 8 * stepper.get_mcu_position()) % 1024
        return self.chip.get(reg, 0)

    def chopper(self):
        """The chopper registers the chip holds."""
        return {f: self.fields.get_field(f, self.chip["CHOPCONF"], "CHOPCONF") for f in FIELDS
                if f in self.fields.all_fields["CHOPCONF"]}


class Helper:
    """Klipper's TMCCommandHelper, which the driver object's get_status belongs to."""

    def __init__(self, module):
        self.run_current = 1.07
        self.toff = None
        self.read_registers = module.ReadRegisters
        self.echeck_helper = types.SimpleNamespace(temp_from_adc=getattr(module, "_adc_to_celsius", None))

    def get_status(self, eventtime=None):
        return {"run_current": self.run_current}

    def get_phase_offset(self):
        return None, 128


def make_driver(printer, name, driver, stock_cfg, profile_cfg):
    """Klipper's [tmcXXXX stepper_x] object as other modules see it, with the register cache its config gives."""
    module = klipper_driver(driver)
    fields = module.tmc.FieldHelper(module.Fields, getattr(module, "SignedFields", []),
                                    getattr(module, "FieldFormatters", {}))
    for field, default in config_defaults(module).items():
        fields.set_field(field, default)
    section = f"{driver} {name}"
    for parser in (stock_cfg, profile_cfg):
        if parser.has_section(section):
            for option in parser.options(section):
                if option.startswith("driver_"):
                    fields.set_field(option[len("driver_"):], int(value(parser, section, option)))
    microsteps = int(value(stock_cfg, name, "microsteps", "16"))
    fields.set_field("mres", {256: 0, 128: 1, 64: 2, 32: 3, 16: 4, 8: 5}[microsteps])
    fields.set_field("intpol", 1)
    helper = Helper(module)
    cls = type(driver.upper(), (), {"__module__": module.__name__})
    tmc = cls()
    tmc.fields = fields
    tmc.mcu_tmc = McuTmc(printer, name, module, fields)
    tmc.get_status = helper.get_status
    tmc.get_phase_offset = helper.get_phase_offset
    tmc.helper = helper
    return tmc


class Endstop:
    def __init__(self, steppers):
        self.steppers = steppers

    def get_steppers(self):
        return list(self.steppers)


class Stepper(pcfakes.Stepper):
    rotation_distance = 39.

    def get_rotation_distance(self):
        return self.rotation_distance, 200


class ToolHead(pcfakes.ToolHead):
    def wait_moves(self):
        super().wait_moves()
        self.printer.events.append(("wait",))


# ------------------------------------------------------------------------------- vo-services chopper-tuning
class Process:
    """vo-services chopper-tuning start|next: the printer's plan answers, one action a call."""

    def __init__(self, printer, argv, stdout, stderr, **kw):
        assert argv[:2] == ["/fake/vo-services", "chopper-tuning"], argv
        self.returncode = None
        self.polls = 0
        printer.analyses.append(argv[2:])
        if argv[2] == "start":
            printer.setup = json.loads((Path(argv[3]) / "setup.json").read_text(encoding="utf-8"))
            printer.session_dirs.append(argv[3])
            printer.plan_steps = printer.plan(printer.setup)
            action = next(printer.plan_steps)
        else:
            capture = pcfakes.parse_capture(argv[4])
            printer.captures.append(capture)
            os.remove(argv[4])
            action = printer.plan_steps.send(capture)
        if action == "crash":
            stderr.write(b"state.json is unreadable\n")
            self.code = 1
        else:
            stdout.write(json.dumps(action).encode() + b"\n")
            self.code = 0

    def poll(self):
        self.polls += 1
        if self.polls < 3:
            return None
        self.returncode = self.code
        return self.returncode

    def kill(self):
        self.returncode = -9

    def wait(self):
        return self.returncode


def motor_u(setup, motor):
    return next(m for m in setup["motors"] if m["name"] == motor)["u"]


def stroke(setup, run, motor="stepper_x", registers=STOCK, speed=40., direction=1, stage="search", length=30.,
           accel=2000.):
    """A stroke action as the analysis writes it: the motor alone through the centre."""
    u = motor_u(setup, motor)
    norm = math.hypot(u[0], u[1])
    cx, cy = setup["center"]
    half = direction * length / 2.
    return {"action": "run", "run": run, "motor": motor, "stage": stage, "kind": "stroke", "speed": speed,
            "dir": direction, "registers": dict(registers), "start": [cx - u[0] * half, cy - u[1] * half],
            "end": [cx + u[0] * half, cy + u[1] * half], "toolhead_speed": speed * norm, "accel": accel * norm,
            "dwell": None, "settle": [.1, .1, .05], "progress": {"done": run - 1, "total": 6, "eta_s": 90},
            "messages": ["run %d" % run]}


def rest(setup, run):
    # vo-services' rest: every motor on its starting registers, so no motor and no registers.
    return {"action": "run", "run": run, "motor": None, "stage": "rest", "kind": "rest", "speed": None, "dir": None,
            "registers": None, "start": list(setup["center"]), "end": list(setup["center"]),
            "toolhead_speed": None, "accel": None, "dwell": 1., "settle": [.1, 0., 0.],
            "progress": {"done": run - 1, "total": 6, "eta_s": 100}, "messages": []}


def done(setup, save=None, kept=(), peak=64., checkpoints=(104.,), outcomes=None):
    mode = setup["mode"]
    report = Path(setup["results_dir"]) / ("%s-%s.json" % (mode, setup["session"]))
    outcomes = outcomes or {}
    report.write_text(json.dumps({"format": "vo-chopper-tuning-" + mode, "motors": {
        m["name"]: {"outcome": outcomes.get(m["name"], "saved" if m["name"] in (save or {}) else "kept"),
                    "scan": {"peak": peak, "checkpoints": list(checkpoints)}} for m in setup["motors"]}}),
        encoding="utf-8")
    return {"action": "done", "report": str(report), "save": save, "kept": list(kept),
            "summary": ["stepper_x: -31 %"], "messages": [], "progress": {"done": 6, "total": 6, "eta_s": 0}}


def script(*steps):
    def plan(setup):
        for step in steps:
            yield step(setup)
    return plan


# --------------------------------------------------------------------------------------------- the printer
class Config:
    error = CommandError

    def __init__(self, printer, name, options):
        self.printer, self.name, self.options = printer, name, options

    def get_printer(self):
        return self.printer

    def get_name(self):
        return self.name

    def get(self, name, default=None):
        return self.options.get(name, default)

    def getfloat(self, name, default=None, **kw):
        return float(self.options[name]) if name in self.options else default


class ConfigFile:
    """Klipper's configfile: the values set for SAVE_CONFIG, and printer.cfg's SAVE_CONFIG block as saved."""

    def __init__(self, raw):
        self.status_raw_config = raw
        self.pending: dict = {}
        self.block: dict = {}

    def set(self, section, option, value):
        self.pending.setdefault(section, {})[option.lower()] = str(value)


class Printer:
    def __init__(self, printer_id="plus5", *, prepare=None, registers=None, results=None, phase_profile=False):
        self.config_dir = temp_path("vo-chopper-tuning-")
        self.events: list = []
        self.cl = None
        self.on_move = None
        self.mcu = pcfakes.Mcu()
        self.reactor = pcfakes.TestReactor(self)
        self.toolhead = ToolHead(self)
        self.chip = pcfakes.Chip(self)
        self.steppers = [Stepper(self, "stepper_x", lambda c: c[0] + c[1]),
                         Stepper(self, "stepper_y", lambda c: c[0] - c[1], inverted=True, offset=-.5),
                         Stepper(self, "stepper_z", lambda c: c[2])]
        self.x, self.y = self.steppers[0], self.steppers[1]
        stock_cfg, profile_cfg = printer_config(printer_id)
        for stepper in (self.x, self.y):
            stepper.rotation_distance = float(value(stock_cfg, stepper.name, "rotation_distance"))
        self.input_shaper = types.SimpleNamespace(enabled=True)
        self.input_shaper.disable_shaping = lambda: setattr(self.input_shaper, "enabled", False)
        self.input_shaper.enable_shaping = lambda: setattr(self.input_shaper, "enabled", True)
        self.print_state = "standby"
        self.scripts, self.console, self.commands, self.endpoints = [], [], {}, {}
        self.handlers: dict = {}
        self.enable_lines = {name: pcfakes.EnableLine() for name in ("stepper_x", "stepper_y")}
        self.analyses, self.captures, self.session_dirs = [], [], []
        self.setup = None
        self.plan = script(lambda setup: {"action": "fail", "message": "no plan"})
        self.save_error = None
        raw = {s: dict(stock_cfg.items(s)) for s in stock_cfg.sections()}
        self.configfile = ConfigFile(raw)
        self.gcode = types.SimpleNamespace(
            register_command=self._register, run_script_from_command=self._script,
            respond_info=self.console.append, get_mutex=contextlib.nullcontext, ready_gcode_handlers=self.commands)
        accel = value(stock_cfg, "resonance_tester", "accel_chip")
        self.objects = {
            "toolhead": self.toolhead, "gcode": self.gcode, "input_shaper": self.input_shaper, accel: self.chip,
            "configfile": self.configfile,
            "webhooks": types.SimpleNamespace(register_endpoint=self.endpoints.__setitem__),
            "save_variables": types.SimpleNamespace(allVariables={"vo_phase_correction": 1}),
            "print_stats": type("PrintStats", (), {"state": property(lambda stats: self.print_state)})(),
            "idle_timeout": types.SimpleNamespace(get_status=lambda e: {"state": "Idle"}),
            "stepper_enable": types.SimpleNamespace(lookup_enable=self.enable_lines.__getitem__),
            "resonance_tester": types.SimpleNamespace(accel_chip_names=[("xy", accel)],
                                                      probe_points=[(162., 162., 10.)]),
            "vo_background_save_config": types.SimpleNamespace(),
        }
        # The X/Y drivers the printer's config has, and the TMC virtual endstops its X/Y home on (both CoreXY motors).
        self.drivers, chips, self.endstops = {}, {}, {}
        for name in ("stepper_x", "stepper_y"):
            for section in stock_cfg.sections():
                if section.startswith("tmc") and section.endswith(" " + name):
                    driver = section.split()[0]
                    tmc = self.drivers[name] = make_driver(self, name, driver, stock_cfg, profile_cfg)
                    self.objects[section] = tmc
            pin = value(stock_cfg, name, "endstop_pin", "")
            match = re.match(r"(tmc\w+)_(stepper_[xy]):virtual_endstop$", pin)
            if match:
                endstop = self.endstops[name[-1]] = Endstop([self.x, self.y])
                chips[f"{match.group(1)}_{match.group(2)}"] = types.SimpleNamespace(mcu_endstop=endstop)
        self.objects["pins"] = types.SimpleNamespace(chips=chips)
        if prepare is not None:
            prepare(self)
        for name, regs in (registers or {}).items():
            tmc = self.drivers[name]
            for field, val in regs.items():
                tmc.fields.set_field(field, val)
            tmc.mcu_tmc.chip = dict(tmc.fields.registers)
        if results is not None:
            folder = self.config_dir / "vo_chopper_tuning"
            folder.mkdir()
            (folder / "registers.json").write_text(json.dumps(
                {"format": "vo-chopper-tuning-registers", "version": 1, "motors": results}), encoding="utf-8")
        self.command_error = CommandError
        # [vo_chopper_tuning] loads before [vo_phase_correction], as their files sort in vo-macros/.
        self.module = chopper.ChopperTuning(Config(self, "vo_chopper_tuning", {
            "analyzer": "/fake/vo-services", "session_folder": str(self.config_dir / "sessions")}))
        self.module.popen = lambda argv, **kw: Process(self, argv, **kw)
        options = {name: value(profile_cfg, "vo_phase_correction", name)
                   for name in (profile_cfg.options("vo_phase_correction")
                                if profile_cfg.has_section("vo_phase_correction") else ())}
        if phase_profile:
            results_dir = self.config_dir / "vo_phase_correction"
            results_dir.mkdir()
            fingerprints = {name: phase_correction.TmcAngle(self.stepper(name), tmc, "tmc2240").fingerprint()
                            for name, tmc in self.drivers.items()}
            (results_dir / "profile.json").write_text(json.dumps(pcfakes.profile(fingerprints)), encoding="utf-8")
        self.phase = phase_correction.PhaseCorrection(pcfakes.Config(self, dict(options, **{
            "analyzer": "/fake/vo-services", "session_folder": str(self.config_dir / "pc-sessions")})))
        self.phase._get_ffi = lambda: (pcfakes.FFI(), pcfakes.Lib(self))
        self.objects["vo_phase_correction"] = self.phase
        self.send("klippy:connect")
        self.send("klippy:ready")
        self.settle()

    def stepper(self, name):
        return next(s for s in self.steppers if s.name == name)

    def settle(self):
        for _ in range(100):
            due = [t for t in self.reactor.timers if t.waketime <= self.reactor.now]
            if not due and not self.reactor.callbacks:
                return
            for timer in due:
                timer.waketime = timer.callback(self.reactor.now)
            while self.reactor.callbacks:
                self.reactor.callbacks.pop(0)(self.reactor.now)
        raise AssertionError("the reactor never settled")

    def tick(self):
        """Phase correction's 5 s idle timer."""
        self.reactor.now += 5.
        for timer in list(self.reactor.timers):
            if timer.waketime <= self.reactor.now:
                timer.waketime = timer.callback(self.reactor.now)

    def send(self, event, *args):
        for handler in self.handlers.get(event, ()):
            handler(*args)

    def register_event_handler(self, event, callback):
        self.handlers.setdefault(event, []).append(callback)

    def _register(self, name, handler, desc=None):
        self.commands[name] = handler

    def _script(self, script):
        self.scripts.append(script)
        words = script.split()
        if words[0] == "SET_VELOCITY_LIMIT":
            for word in words[1:]:
                key, val = word.split("=")
                attr = {"VELOCITY": "max_velocity", "ACCEL": "max_accel", "MINIMUM_CRUISE_RATIO":
                        "minimum_cruise_ratio", "SQUARE_CORNER_VELOCITY": "square_corner_velocity"}[key]
                setattr(self.toolhead, attr, float(val))
        elif words[0] == "SAVE_CONFIG":
            # vo_background_save_config's SAVE_CONFIG RESTART=0 writes the block and doesn't restart Klipper.
            assert words[1:] == ["RESTART=0"], script
            if self.save_error:
                raise CommandError(self.save_error)
            for section, options in self.configfile.pending.items():
                self.configfile.block.setdefault(section, {}).update(options)
            self.configfile.pending = {}
            self.events.append(("save_config",))

    def lookup_object(self, name, default=None):
        return self.objects.get(name, default)

    def get_reactor(self):
        return self.reactor

    def get_start_args(self):
        return {"config_file": str(self.config_dir / "printer.cfg"), "software_version": "v0.14.0-valve-oil"}

    def run(self, command, **params):
        gcmd = pcfakes.GCmd(**params)
        self.commands["VO_CHOPPER_TUNING_" + command](gcmd)
        return gcmd

    def status(self):
        return self.module.get_status(self.reactor.now)

    def chopper(self, name):
        """The chopper registers the driver chip holds."""
        return self.drivers[name].mcu_tmc.chopper()

    def cache(self, name):
        return self.module.home_motors[[m.name for m in self.module.home_motors].index(name)].live()

    def writes(self, since=0, indexed=False):
        """(driver, field, value, print_time) for each chopper field each CHOPCONF write changed, in order, with
        the event's index first when indexed."""
        out, chip = [], {}
        for event in self.events[:since] if since else ():
            if event[0] == "write" and event[2] == "CHOPCONF":
                chip[event[1]] = event[3]
        for index, event in enumerate(self.events[since:], since):
            if event[0] != "write" or event[2] != "CHOPCONF":
                continue
            fields = self.drivers[event[1]].fields
            before = chip.get(event[1], self.drivers[event[1]].mcu_tmc.chip_at_start)
            changed = [f for f in FIELDS if f in fields.all_fields["CHOPCONF"]
                       and fields.get_field(f, before, "CHOPCONF") != fields.get_field(f, event[3], "CHOPCONF")]
            out.extend(((index,) if indexed else ()) + (event[1], f, fields.get_field(f, event[3], "CHOPCONF"),
                                                         event[4]) for f in changed)
            chip[event[1]] = event[3]
        return out

    def home(self, axis, *, fail=False, abort=False):
        """homing.py's homing_move for X or Y: the begin event, the flushed homing move, the end event (sent for a
        failed move too), then the move's error. abort is another module's begin handler failing, so the move and
        its end never come and the command fails."""
        endstop = self.endstops[axis]
        hmove = types.SimpleNamespace(get_mcu_endstops=lambda: [endstop])
        try:
            self.send("homing:homing_move_begin", hmove)
            if abort:
                raise CommandError("TMC 'stepper_x' reports error")
            self.toolhead.flush_step_generation()
            self.events.append(("homing move", axis, self.toolhead.print_time))
            self.toolhead.dwell(1.)
            for stepper in (self.x, self.y):
                self.send("stepper:sync_mcu_position", stepper)
            self.toolhead.flush_step_generation()
            self.send("homing:homing_move_end", hmove)
            if fail:
                raise CommandError("No trigger on %s after full movement" % (axis,))
        except CommandError:
            self.events.append(("error",))
            self.send("gcode:command_error")
            raise


def mark_chip_start(printer):
    for tmc in printer.drivers.values():
        tmc.mcu_tmc.chip_at_start = tmc.mcu_tmc.chip.get("CHOPCONF", 0)


def new_printer(printer_id="plus5", **kw):
    printer = Printer(printer_id, **kw)
    mark_chip_start(printer)
    return printer


class ChopperTuningTest(unittest.TestCase):
    def assert_restored(self, printer):
        head = printer.toolhead
        self.assertEqual((head.max_velocity, head.max_accel, head.minimum_cruise_ratio, head.square_corner_velocity),
                         (600., 20000., .5, 8.))
        self.assertTrue(printer.input_shaper.enabled)
        self.assertFalse(printer.chip.running)
        status = printer.status()
        self.assertEqual((status["phase"], status["stage"], status["motor"], status["progress"]),
                         (None, None, None, None))
        self.assertEqual(printer.phase.suspended, set())
        for folder in printer.session_dirs:
            self.assertFalse(os.path.exists(folder))

    def assert_registers(self, printer, expected):
        for name, regs in expected.items():
            self.assertEqual(printer.chopper(name), regs, name)
            self.assertEqual(printer.cache(name), regs, name)

    def assert_inside_area(self, printer, area):
        for move in printer.toolhead.moves:
            x, y = move.end[:2]
            self.assertTrue(area[0] <= x <= area[2] and area[1] <= y <= area[3], move.end)

    def assert_writes_at_standstill(self, printer):
        """Each register write in a session comes after a wait for the moves queued before it, and none is TOFF 0."""
        since_move = []
        for event in printer.events:
            if event[0] == "move":
                since_move = []
            elif event[0] in ("wait", "write"):
                since_move.append(event[0])
                if event[0] == "write":
                    self.assertIn("wait", since_move, "a write while the toolhead may move")
        for event in printer.events:
            if event[0] == "write" and event[2] == "CHOPCONF":
                self.assertNotEqual(printer.drivers[event[1]].fields.get_field("toff", event[3], "CHOPCONF"), 0)

    def assert_one_write_per_change(self, printer, since=0):
        """Each change of a driver's chopper registers is one CHOPCONF write: a burst of writes holds one per driver,
        and only chopper registers are written."""
        burst = []
        for event in printer.events[since:]:
            if event[0] != "write":
                burst = []
                continue
            self.assertEqual(event[2], "CHOPCONF")
            self.assertNotIn(event[1], burst, "a change sent in more than one write")
            burst.append(event[1])

    # ------------------------------------------------------------------------------- where it can work
    def test_where_it_cant_work_it_refuses_before_any_motion(self) -> None:
        def autotune(printer):
            printer.configfile.status_raw_config["autotune_tmc stepper_y"] = {"motor": "ldo"}

        def upstream(printer):
            printer.commands["CHOPPER_TUNE"] = lambda gcmd: None

        def printing(printer):
            printer.print_state = "printing"

        def paused(printer):
            printer.print_state = "paused"

        def homed_xy(printer):
            printer.toolhead.homed_axes = "xy"

        def no_accelerometer(printer):
            printer.objects["resonance_tester"].accel_chip_names = []

        def phase_session(printer):
            printer.phase.session = {"mode": "calibrate"}

        def shaketune(printer):
            printer.objects["vo_shaketune"] = types.SimpleNamespace(status={"active": True}, hold=None)
        every = ("CALIBRATE", "VERIFY", "RESTORE", "STATUS")
        idle = ("CALIBRATE", "VERIFY", "RESTORE")
        cases = [
            # (printer, case, prepared before Klipper starts, after, message, supported, the commands refused)
            ("max4", "closed-loop X/Y", None, None, "stepper_x has no Trinamic driver with chopper registers", False,
             every),
            ("smart5", "no TMC on X/Y", None, None, "stepper_x has no Trinamic driver with chopper registers", False,
             every),
            ("plus5", "no accelerometer", no_accelerometer, None, "needs a toolhead accelerometer", False, every),
            ("plus5", "autotune_tmc", None, autotune, r"\[autotune_tmc stepper_y\] sets stepper_y's chopper", True,
             every),
            ("q2", "chopper-autotune's include", None, upstream, "chopper-autotune's CHOPPER_TUNE is loaded", True,
             every),
            ("plus5", "printing", None, printing, "while a print is running or paused", True, idle),
            ("q2", "paused", None, paused, "while a print is running or paused", True, idle),
            ("plus5", "not homed", None, homed_xy, "Home X, Y and Z first", True, ("CALIBRATE", "VERIFY")),
            ("q2", "phase correction measuring", None, phase_session, "A phase correction measurement is running",
             True, idle),
            ("plus5", "Shake&Tune measuring", None, shaketune, "A Shake&Tune test is running", True, idle),
        ]
        for printer_id, label, before, after, message, supported, commands in cases:
            with self.subTest(printer=printer_id, case=label):
                printer = new_printer(printer_id, prepare=before)
                if after is not None:
                    after(printer)
                printer.plan = script(stroke)
                for command in commands:
                    with self.assertRaisesRegex(CommandError, message):
                        printer.run(command)
                self.assertEqual(printer.toolhead.moves, [])
                self.assertEqual(printer.scripts, [])
                self.assertEqual(printer.analyses, [])
                self.assertEqual([e for e in printer.events if e[0] == "write"], [])
                self.assertTrue(printer.input_shaper.enabled)
                status = printer.status()
                self.assertEqual(status["supported"], supported)
                if "STATUS" in commands:
                    self.assertFalse(status["available"])
                    self.assertRegex(status["reason"], message)
                if not supported:
                    self.assertEqual(status["motors"], {})

    def test_the_status_names_each_motors_registers_and_state(self) -> None:
        for printer_id in ("plus5", "q2"):
            with self.subTest(printer=printer_id):
                printer = new_printer(printer_id)
                status = printer.status()
                self.assertTrue(status["supported"] and status["available"])
                self.assertIsNone(status["reason"])
                # Klipper's TMC2240 defaults, read from its driver module, are what QIDI's config runs on.
                self.assertEqual(status["motors"], {"stepper_x": {"state": "stock", "registers": STOCK},
                                                    "stepper_y": {"state": "stock", "registers": STOCK}})
                self.assertEqual(set(status), {"supported", "available", "reason", "phase", "stage", "motor", "progress",
                                               "message", "motors", "last_report", "last_error"})
                gcmd = printer.run("STATUS")
                self.assertIn("stepper_x (TMC2240): stock, TBL 2, TOFF 3, HSTRT 5, HEND 2, TPFD 4", gcmd.messages[0])

    # ------------------------------------------------------------------------------------- a session
    def test_tuning_saves_a_better_set_without_restarting(self) -> None:
        for printer_id, area, microsteps, rotation in (("plus5", (10., 10., 316., 310.), 32, 39.),
                                                       ("q2", (10., 10., 265., 260.), 16, 38.82)):
            with self.subTest(printer=printer_id):
                printer = new_printer(printer_id, phase_profile=True)
                printer.home("x")
                printer.home("y")
                self.assertEqual(printer.phase.status["motors"]["stepper_x"]["why"], None)

                running = []

                def plan(setup):
                    for action in (rest(setup, 1), stroke(setup, 2, stage="scan"), stroke(setup, 3, registers=OTHER),
                                   stroke(setup, 4, registers=TUNED, direction=-1),
                                   stroke(setup, 5, motor="stepper_y", registers=OTHER, stage="search")):
                        yield action
                        status = printer.status()
                        running.append((status["phase"], status["stage"], status["motor"]))
                    yield done(setup, save={"stepper_x": TUNED}, kept=["stepper_y"])
                printer.plan = plan
                start = len(printer.events)
                gcmd = printer.run("CALIBRATE")

                setup = printer.setup
                self.assertEqual((setup["format"], setup["version"], setup["mode"]),
                                 ("vo-chopper-tuning-setup", 1, "tune"))
                self.assertEqual(setup["results_dir"], str(printer.config_dir / "vo_chopper_tuning"))
                self.assertEqual([m["name"] for m in setup["motors"]], ["stepper_x", "stepper_y"])
                x = setup["motors"][0]
                self.assertEqual((x["driver"], x["registers"], x["stock"], x["previous"], x["speeds"]),
                                 ("tmc2240", STOCK, STOCK, None, None))
                for got, want in zip(x["u"], (.5, .5, 0.)):
                    self.assertAlmostEqual(got, want)
                self.assertEqual(x["fingerprint"], {"driver": "tmc2240", "run_current": 1.07,
                                                    "microsteps": microsteps, "interpolate": True, "chm": 0,
                                                    "slope_control": 2, "rotation_distance": rotation})
                # The calibration area is phase correction's, from the printer's profile.
                self.assertEqual(setup["area"], {"min": list(area[:2]), "max": list(area[2:])})
                self.assertEqual((setup["margin"], setup["accel_chip"]), (10., "lis2dw"))
                self.assertAlmostEqual(setup["accel_rate"], pcfakes.SAMPLE_RATE, places=6)
                self.assertEqual(setup["center"], [162., 162.] if printer_id == "plus5" else [135., 135.])

                self.assertEqual([a[0] for a in printer.analyses], ["start"] + ["next"] * 5)
                # The status names the motor each run moves, for the running line.
                self.assertEqual([r[1:] for r in running], [("rest", None), ("scan", "stepper_x"),
                                                            ("search", "stepper_x"), ("search", "stepper_x"),
                                                            ("search", "stepper_y")])
                strokes = [m for m in printer.toolhead.moves if m.speed not in TRAVEL]
                self.assertEqual(len(strokes), 4)
                for run, (header, samples, ended) in enumerate(printer.captures, 1):
                    params = header["params"]
                    self.assertEqual((header["format"], header["version"], header["tool"], params["run"]),
                                     ("vo-chopper-tuning-capture", 1, "chopper_tuning", run))
                    self.assertTrue(ended)
                    self.assertTrue(samples)
                    # The registers read back from the driver, and its temperature before the run.
                    want = {1: None, 2: STOCK, 3: OTHER, 4: TUNED, 5: OTHER}[run]
                    self.assertEqual(params["registers"], want)
                    if run == 1:
                        self.assertEqual((params["motor"], params["driver"]),
                                         (None, {"temperature": None, "flags": []}))
                        self.assertEqual((params["kind"], params["speed"], params["dir"], params["stage"]),
                                         ("rest", None, None, "rest"))
                        self.assertAlmostEqual(params["move"][1] - params["move"][0], 1.)
                        continue
                    self.assertEqual(params["driver"], {"temperature": 50., "flags": []})
                    move = strokes[run - 2]
                    self.assertEqual((params["kind"], params["motor"]),
                                     ("stroke", "stepper_y" if run == 5 else "stepper_x"))
                    # The stroke's print times; the capture runs from settle[1] before it to settle[2] after it.
                    self.assertAlmostEqual(params["move"][0], move.start)
                    self.assertAlmostEqual(params["move"][1], move.start + math.dist(
                        move.end[:2], printer.toolhead.moves[printer.toolhead.moves.index(move) - 1].end[:2])
                        / move.speed)
                    self.assertAlmostEqual(samples[0][0], move.start - .1, delta=1. / pcfakes.SAMPLE_RATE)
                    self.assertAlmostEqual(move.accel, 2000. * math.sqrt(.5), places=2)
                # While stepper_y ran its candidate, stepper_x was back on the registers it started with.
                before_y = [(d, f, v) for d, f, v, t in printer.writes(start) if strokes[2].start < t <= strokes[3].start]
                self.assertEqual(before_y, [("stepper_x", "tbl", 2), ("stepper_x", "toff", 3), ("stepper_x", "hstrt", 5),
                                            ("stepper_y", "tbl", 3), ("stepper_y", "toff", 5), ("stepper_y", "hstrt", 4),
                                            ("stepper_y", "hend", 1), ("stepper_y", "tpfd", 2)])
                self.assert_writes_at_standstill(printer)
                self.assert_one_write_per_change(printer, start)
                self.assert_inside_area(printer, area)

                # stepper_x keeps its tuned registers, saved to printer.cfg without a restart; stepper_y is back.
                self.assert_registers(printer, {"stepper_x": TUNED, "stepper_y": STOCK})
                self.assertEqual(printer.configfile.block, {"tmc2240 stepper_x": {
                    "driver_tbl": "1", "driver_toff": "4", "driver_hstrt": "3", "driver_hend": "2",
                    "driver_tpfd": "4"}})
                self.assertIn("SAVE_CONFIG RESTART=0", printer.scripts)
                self.assertFalse(any(s.split()[0] in ("RESTART", "FIRMWARE_RESTART") for s in printer.scripts))
                saved = json.loads((printer.config_dir / "vo_chopper_tuning/registers.json").read_text())
                self.assertEqual(saved["format"], "vo-chopper-tuning-registers")
                x_entry = saved["motors"]["stepper_x"]
                self.assertEqual((x_entry["previous"], x_entry["stock"], x_entry["saved"]["registers"],
                                  x_entry["saved"]["speeds"], x_entry["saved"]["session"]),
                                 (STOCK, STOCK, TUNED, [64., 104.], setup["session"]))
                self.assertEqual(x_entry["saved"]["fingerprint"], x["fingerprint"])
                self.assertEqual(saved["motors"]["stepper_y"]["kept"]["registers"], STOCK)
                status = printer.status()
                self.assertEqual({n: m["state"] for n, m in status["motors"].items()},
                                 {"stepper_x": "tuned", "stepper_y": "kept"})
                self.assertEqual(status["last_report"], "vo_chopper_tuning/tune-%s.json" % setup["session"])
                self.assertIn("stepper_x: -31 %\nstepper_x: saved TBL 1, TOFF 4, HSTRT 3, HEND 2, TPFD 4 to"
                              " printer.cfg.", gcmd.messages)
                self.assert_restored(printer)
                # Phase correction was muted throughout, and its check afterwards finds stepper_x's setup changed.
                self.assertEqual(printer.phase.status["motors"]["stepper_x"]["why"], "setup changed")
                self.assertEqual(printer.phase.status["motors"]["stepper_y"]["why"], None)
                for move in strokes:
                    self.assertTrue(all(ps.mute for ps in move.filters.values()))

    def test_a_motor_with_no_resonance_peak_is_kept_for_its_setup(self) -> None:
        printer = new_printer()
        printer.plan = script(lambda s: stroke(s, 1), lambda s: stroke(s, 2, motor="stepper_y"),
                              lambda s: done(s, outcomes={"stepper_x": "no_peak", "stepper_y": "kept"}))
        printer.run("CALIBRATE")
        saved = json.loads((printer.config_dir / "vo_chopper_tuning/registers.json").read_text())
        for name in ("stepper_x", "stepper_y"):
            entry = saved["motors"][name]
            self.assertNotIn("saved", entry)
            self.assertEqual((entry["kept"]["registers"], entry["kept"]["session"]), (STOCK, printer.setup["session"]))
            self.assertEqual(entry["kept"]["fingerprint"], printer.setup["motors"][0]["fingerprint"])
        self.assertEqual(printer.configfile.block, {})
        self.assertEqual({n: m["state"] for n, m in printer.status()["motors"].items()},
                         {"stepper_x": "kept", "stepper_y": "kept"})
        self.assert_restored(printer)

    def test_stop_ends_the_session_after_the_current_run(self) -> None:
        printer = new_printer()
        printer.plan = script(lambda s: stroke(s, 1, registers=OTHER), lambda s: stroke(s, 2, registers=TUNED),
                              lambda s: done(s, save={"stepper_x": TUNED}))

        def stop_on_first_stroke(move):
            if move.speed not in TRAVEL:
                request = types.SimpleNamespace(send=lambda answer: printer.events.append(("answer", answer)))
                printer.endpoints["vo_chopper_tuning/stop"](request)
                printer.on_move = None
        printer.on_move = stop_on_first_stroke
        gcmd = printer.run("CALIBRATE")
        self.assertIn(("answer", {"stopping": True}), printer.events)
        self.assertEqual([a[0] for a in printer.analyses], ["start"])
        self.assertEqual(len([m for m in printer.toolhead.moves if m.speed not in TRAVEL]), 1)
        self.assertIn("Chopper tuning stopped. The registers are as they were.", gcmd.messages)
        self.assert_registers(printer, {"stepper_x": STOCK, "stepper_y": STOCK})
        self.assertEqual(printer.configfile.block, {})
        self.assertFalse((printer.config_dir / "vo_chopper_tuning/registers.json").exists())
        self.assert_restored(printer)
        self.assertEqual(printer.run("STOP").messages, ["No chopper tuning is running."])

    def test_failures_mid_session_put_the_registers_back(self) -> None:
        def hot(flag=None, temperature=50.):
            def plan(setup):
                yield stroke(setup, 1, registers=OTHER)
                tmc = printer.drivers["stepper_x"].mcu_tmc
                tmc.temperature = temperature
                if flag:
                    tmc.flags = [flag]
                yield stroke(setup, 2, registers=TUNED)
            return plan

        def outside(setup):
            yield stroke(setup, 1, registers=OTHER)
            bad = stroke(setup, 2, motor="stepper_y", registers=OTHER)
            bad["end"] = [200., 330.]  # behind the Plus 5's Y320 rear window
            yield bad

        def toff_zero(setup):
            yield stroke(setup, 1, registers=OTHER)
            yield stroke(setup, 2, registers=dict(TUNED, toff=0))
        cases = [
            ("a move fails", 4, lambda: script(lambda s: stroke(s, 1, registers=OTHER),
                                               lambda s: stroke(s, 2, registers=TUNED)), "Move out of range", 1),
            ("the analysis fails", None, lambda: script(lambda s: stroke(s, 1, registers=OTHER),
                                                        lambda s: {"action": "fail", "message": "no speed fits"}),
             "no speed fits", 1),
            ("the analysis crashes", None, lambda: script(lambda s: stroke(s, 1, registers=OTHER), lambda s: "crash"),
             "state.json is unreadable", 1),
            ("a move outside the area", None, lambda: outside,
             r"X200.00 Y330.00, outside the calibration area X10.0-316.0 Y10.0-310.0", 1),
            ("TOFF 0", None, lambda: toff_zero, "TOFF 0 would switch stepper_x's driver off", 1),
            ("an overtemperature warning", None, lambda: hot("otpw"),
             r"stepper_x's TMC2240 driver ran hot \(50 °C, otpw\)\. Chopper tuning stopped before the next run and"
             r" put the registers back\. Let the driver cool", 1),
            ("100 °C", None, lambda: hot(temperature=100.), r"stepper_x's TMC2240 driver ran hot \(100 °C\)", 1),
            ("the save fails", None, lambda: script(lambda s: stroke(s, 1, registers=TUNED),
                                                    lambda s: done(s, save={"stepper_x": TUNED})),
             r"weren't saved to printer.cfg \(Unable to write printer.cfg\)", 1),
        ]
        for label, fail_after, plan, message, strokes in cases:
            with self.subTest(label):
                printer = new_printer(phase_profile=True)
                printer.home("x")
                printer.plan = plan()
                printer.toolhead.fail_after = fail_after
                if label == "the save fails":
                    printer.save_error = "Unable to write printer.cfg"
                with self.assertRaisesRegex(CommandError, message):
                    printer.run("CALIBRATE")
                printer.chip.deliver(printer.toolhead.print_time + 1.)
                self.assertEqual(len([m for m in printer.toolhead.moves if m.speed not in TRAVEL]), strokes)
                self.assert_registers(printer, {"stepper_x": STOCK, "stepper_y": STOCK})
                self.assertEqual(printer.configfile.block, {})
                self.assertFalse((printer.config_dir / "vo_chopper_tuning/registers.json").exists())
                self.assert_writes_at_standstill(printer)
                self.assert_inside_area(printer, (10., 10., 316., 310.))
                self.assert_restored(printer)
                self.assertRegex(printer.status()["last_error"], message)
                # Phase correction is back on as it was.
                self.assertEqual(printer.phase.status["motors"]["stepper_x"]["why"], None)
                self.assertEqual(printer.x.filter.mute, 0)
                if label == "the save fails":
                    # What a later SAVE_CONFIG would write is what the drivers hold.
                    self.assertEqual(printer.configfile.pending["tmc2240 stepper_x"]["driver_toff"], "3")

    # ---------------------------------------------------------------------------------- saved results
    def tuned_printer(self, **kw):
        results = {"stepper_x": {"stock": STOCK, "previous": OTHER, "saved": {
            "registers": TUNED, "fingerprint": {}, "session": "20261218-141500", "speeds": [64., 104.]}}}
        return new_printer(registers={"stepper_x": TUNED}, results=results, **kw)

    def test_restore_puts_back_the_previous_registers_and_the_stock_ones(self) -> None:
        printer = self.tuned_printer()
        self.assertEqual(printer.status()["motors"]["stepper_x"]["state"], "tuned")
        printer.print_state = "paused"
        with self.assertRaisesRegex(CommandError, "while a print is running or paused"):
            printer.run("RESTORE")
        self.assert_registers(printer, {"stepper_x": TUNED})
        printer.print_state = "standby"

        gcmd = printer.run("RESTORE")
        self.assert_registers(printer, {"stepper_x": OTHER, "stepper_y": STOCK})
        self.assertEqual(printer.configfile.block, {"tmc2240 stepper_x": {
            "driver_tbl": "3", "driver_toff": "5", "driver_hstrt": "4", "driver_hend": "1", "driver_tpfd": "2"}})
        self.assertIn("Restored the previous chopper registers and saved them to printer.cfg.", gcmd.messages[0])
        self.assertEqual(printer.status()["motors"]["stepper_x"]["state"], "changed")
        # Again, it swaps back to the tune.
        printer.run("RESTORE")
        self.assert_registers(printer, {"stepper_x": TUNED})
        self.assertEqual(printer.configfile.block["tmc2240 stepper_x"]["driver_tbl"], "1")
        self.assertEqual(printer.status()["motors"]["stepper_x"]["state"], "tuned")

        printer.run("RESTORE", STOCK=1)
        self.assert_registers(printer, {"stepper_x": STOCK, "stepper_y": STOCK})
        self.assertEqual(printer.configfile.block["tmc2240 stepper_x"], {
            "driver_tbl": "2", "driver_toff": "3", "driver_hstrt": "5", "driver_hend": "2", "driver_tpfd": "4"})
        self.assertEqual(printer.configfile.block["tmc2240 stepper_y"]["driver_toff"], "3")
        self.assertEqual(printer.status()["motors"]["stepper_x"]["state"], "stock")
        saved = json.loads((printer.config_dir / "vo_chopper_tuning/registers.json").read_text())
        self.assertEqual(saved["motors"]["stepper_x"]["previous"], TUNED)
        self.assertFalse(any(s.split()[0] in ("RESTART", "FIRMWARE_RESTART") for s in printer.scripts))
        self.assert_one_write_per_change(printer)
        # Nothing before a save to restore.
        with self.assertRaisesRegex(CommandError, "no registers from before the last save"):
            new_printer().run("RESTORE")

    def test_verify_compares_the_saved_and_previous_registers_and_keeps_the_saved_ones(self) -> None:
        printer = self.tuned_printer()
        with self.assertRaisesRegex(CommandError, "stepper_y has no saved chopper tune in use to verify"):
            printer.run("VERIFY", STEPPER="stepper_y")
        with self.assertRaisesRegex(CommandError, "No motor has a saved chopper tune"):
            new_printer().run("VERIFY")
        self.assertEqual(printer.analyses, [])

        printer.plan = script(lambda s: stroke(s, 1, registers=OTHER, stage="verify"),
                              lambda s: stroke(s, 2, registers=TUNED, stage="verify"),
                              lambda s: done(s, save={"stepper_x": OTHER}, kept=["stepper_x"]))
        printer.run("VERIFY")
        setup = printer.setup
        self.assertEqual(setup["mode"], "verify")
        self.assertEqual([(m["name"], m["registers"], m["previous"], m["speeds"]) for m in setup["motors"]],
                         [("stepper_x", TUNED, OTHER, [64., 104.])])
        # Verification saves nothing, whatever the analysis answers, and leaves the saved registers in the driver.
        self.assert_registers(printer, {"stepper_x": TUNED, "stepper_y": STOCK})
        self.assertEqual(printer.configfile.block, {})
        self.assertNotIn("SAVE_CONFIG RESTART=0", printer.scripts)
        self.assertEqual(printer.status()["motors"]["stepper_x"]["state"], "tuned")
        self.assertEqual(printer.status()["last_report"], "vo_chopper_tuning/verify-%s.json" % setup["session"])
        self.assert_restored(printer)

    def test_each_motors_state_follows_its_registers_and_setup(self) -> None:
        results = {"stepper_x": {"saved": {"registers": TUNED, "fingerprint": {}, "session": "a", "speeds": [64.]}},
                   "stepper_y": {"kept": {"registers": STOCK, "session": "a", "fingerprint": {
                       "driver": "tmc2240", "run_current": 1.07, "microsteps": 32, "interpolate": True, "chm": 0,
                       "slope_control": 2, "rotation_distance": 39.}}}}
        printer = new_printer(registers={"stepper_x": TUNED}, results=results)
        states = lambda: {n: m["state"] for n, m in printer.status()["motors"].items()}  # noqa: E731
        self.assertEqual(states(), {"stepper_x": "tuned", "stepper_y": "kept"})
        # A tune kept for a run current no longer in use needs running again.
        printer.drivers["stepper_y"].helper.run_current = .9
        self.assertEqual(states()["stepper_y"], "stock")
        printer.drivers["stepper_y"].helper.run_current = 1.07
        printer.drivers["stepper_x"].fields.set_field("hend", 3)
        self.assertEqual(states()["stepper_x"], "changed")
        self.assertEqual(printer.status()["motors"]["stepper_x"]["registers"], dict(TUNED, hend=3))

    def test_reports_beyond_the_newest_ten_of_each_kind_are_removed(self) -> None:
        printer = new_printer()
        results = printer.config_dir / "vo_chopper_tuning"
        results.mkdir()
        for i in range(12):
            (results / ("tune-20261201-%06d.json" % i)).write_text("{}")
            (results / ("verify-20261201-%06d.json" % i)).write_text("{}")
        printer.plan = script(lambda s: done(s))
        printer.run("CALIBRATE")
        tunes = sorted(p.name for p in results.glob("tune-*.json"))
        self.assertEqual(len(tunes), 10)
        self.assertIn("tune-%s.json" % printer.setup["session"], tunes)
        self.assertEqual(len(list(results.glob("verify-*.json"))), 10)
        self.assertTrue((results / "registers.json").exists())

    # --------------------------------------------------------------------------- homing on stock registers
    def test_sensorless_homes_run_on_the_stock_registers(self) -> None:
        def no_accelerometer(printer):
            printer.objects["resonance_tester"].accel_chip_names = []
        # Registers saved earlier stay in printer.cfg on a printer whose accelerometer has gone.
        for printer_id, prepare in (("plus5", None), ("q2", None), ("plus5", no_accelerometer)):
            for case in ("home", "failed", "aborted"):
                with self.subTest(printer=printer_id, case=case, accelerometer=prepare is None):
                    printer = new_printer(printer_id, prepare=prepare,
                                          registers={"stepper_x": TUNED, "stepper_y": OTHER})
                    self.assertEqual(printer.status()["supported"], prepare is None)
                    printer.toolhead.manual_move([100., 100., 10.], 150.)
                    queued_until = printer.toolhead.print_time
                    start = len(printer.events)
                    if case == "home":
                        printer.home("x")
                    else:
                        with self.assertRaises(CommandError):
                            printer.home("x", fail=case == "failed", abort=case == "aborted")
                    events = printer.events[start:]
                    homing_at = next((i for i, e in enumerate(events) if e[0] == "homing move"), None)
                    first_back = next(i for i, e in enumerate(events) if e[0] == "write"
                                      and printer.drivers[e[1]].fields.get_field("tbl", e[3], "CHOPCONF") != 2)
                    # Both CoreXY motors go to stock, timed after the moves queued before the home ...
                    begin_ends = next(i for i, e in enumerate(events) if e[0] in ("homing move", "error"))
                    to_stock = [w[1:] for w in printer.writes(start, indexed=True) if w[0] < start + begin_ends]
                    self.assertTrue(all(t == queued_until for _, _, _, t in to_stock))
                    self.assertEqual({(d, f) for d, f, _, _ in to_stock},
                                     {("stepper_x", f) for f in ("tbl", "toff", "hstrt")}
                                     | {("stepper_y", f) for f in ("tbl", "toff", "hstrt", "hend", "tpfd")})
                    self.assertTrue(all(v == STOCK[f] for _, f, v, _ in to_stock))
                    if homing_at is not None:
                        # ... and are on them before the homing move's steps, and back on theirs after it.
                        self.assertLess(max(i for i, e in enumerate(events) if e[0] == "write"
                                            and e[4] == queued_until), homing_at)
                        self.assertGreater(first_back, homing_at)
                    if case == "failed":
                        # homing.py sends the move's end before its error, so they are back before it's reported.
                        self.assertLess(first_back, events.index(("error",)))
                    self.assert_registers(printer, {"stepper_x": TUNED, "stepper_y": OTHER})
                    self.assert_one_write_per_change(printer, start)
                    self.assertEqual(printer.module.homing, {})

    def test_a_printer_on_stock_registers_homes_as_it_always_has(self) -> None:
        printer = new_printer("plus5")
        start = len(printer.events)
        printer.home("x")
        printer.home("y")
        self.assertEqual([e for e in printer.events[start:] if e[0] == "write"], [])
        # A probing move isn't on a TMC virtual endstop: nothing changes for it on a tuned printer either.
        tuned = new_printer("plus5", registers={"stepper_x": TUNED})
        start = len(tuned.events)
        probe = types.SimpleNamespace(get_mcu_endstops=lambda: [Endstop([])])
        tuned.send("homing:homing_move_begin", probe)
        tuned.send("homing:homing_move_end", probe)
        self.assertEqual([e for e in tuned.events[start:] if e[0] == "write"], [])

    def test_phase_correction_holds_its_setup_check_through_a_home_on_stock_registers(self) -> None:
        # Phase correction calibrated on the tuned registers; the home's stock registers mustn't switch it off.
        printer = new_printer("plus5", registers={"stepper_x": TUNED, "stepper_y": TUNED}, phase_profile=True)
        printer.home("x")
        printer.home("y")
        printer.tick()
        self.assertEqual({n: m["why"] for n, m in printer.phase.status["motors"].items()},
                         {"stepper_x": None, "stepper_y": None})
        for _ in range(3):
            printer.home("x")
            self.assertEqual(printer.phase.status["motors"]["stepper_x"]["why"], None)
            self.assertEqual(printer.x.filter.mute, 0)
            printer.tick()
            self.assertEqual(printer.phase.status["motors"]["stepper_x"]["why"], None)
        self.assertFalse(any("setup changed" in line for line in printer.console))


if __name__ == "__main__":
    unittest.main()
