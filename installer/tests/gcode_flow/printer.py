"""A printer for G-code flow tests: Valve Oil installed into a printer's newest stock printer_data, its config read
with Klipper's own config reader, and every section loaded as the printer loads it.

Klipper's own modules come from klipper/klippy, Valve Oil's opt-in Klipper (upstream v0.14 with QIDI's changes). Most
printers run QIDI's own Klipper instead, whose copies of these modules differ in code but parse commands, run macros,
and transform moves the same way for what these flows do: the G-code dispatcher, gcode_move, gcode_macro, homing_override, pause_resume, exclude_object,
save_variables, print_stats, QIDI's print_stats_manager, delayed_gcode, respond, gcode_arcs, display_status, idle_timeout, and the
filament switch sensor. Valve Oil's modules are the installed ones. Hardware is hardware.py's; QIDI's compiled
modules are qidi.py's. Every config section is one of these, or is listed in IGNORED_SECTIONS with what it does on a
printer that these flows don't reach.
"""
from __future__ import annotations

import importlib
import importlib.util
import io
import json
import logging
import multiprocessing
import shutil
import sys
import types
import weakref
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path

from installer.tests.gcode_flow import hardware, qidi, sdcard
from installer.tests.helpers import (
    REPO_ROOT,
    build_env,
    homing_fixture_bytes,
    homing_smart5_fixture_bytes,
    homing_sync_reset_fixture_bytes,
    moonraker_urlopen,
    stock_printer_data,
    temp_path,
)

KLIPPY = REPO_ROOT / "klipper/klippy"
if str(KLIPPY) not in sys.path:
    sys.path.insert(0, str(KLIPPY))
# QIDI's save_variables imports requests for its AI camera upload, which these flows never reach.
sys.modules.setdefault("requests", types.ModuleType("requests"))


def _import_klipper_toolhead():
    """Import Klipper's toolhead, which vo_resonance_sweep imports. Its MCU module imports pyserial for the boards'
    serial links, which these flows never open, and Klipper's util sets multiprocessing's start method, which raises
    in a test runner's worker. Both are kept out of the way, and no stand-in serial module is left behind for tests
    that look for pyserial."""
    stand_in = "serial" not in sys.modules
    if stand_in:
        sys.modules["serial"] = types.ModuleType("serial")
    set_start_method = multiprocessing.set_start_method
    multiprocessing.set_start_method = lambda method, force=False: None
    try:
        importlib.import_module("toolhead")
    finally:
        multiprocessing.set_start_method = set_start_method
        if stand_in:
            del sys.modules["serial"]


_import_klipper_toolhead()

import chelper  # noqa: E402  (Klipper's)
import configfile  # noqa: E402  (Klipper's)
import gcode as klipper_gcode  # noqa: E402  (Klipper's)
import greenlet  # noqa: E402
import jinja2  # noqa: E402

_jinja_compile = jinja2.Environment.compile
_compiled: dict[tuple, object] = {}


def _cached_compile(env, source, name=None, filename=None, raw=False, defer_init=False):
    """Environment.compile, compiling each macro's source once per process instead of once per printer built.

    Each test builds its own printer, which loads every macro and compiles its template, and compiling is most of
    a flow test's time. The code object doesn't hold the environment: Template.from_code runs it with the one given.
    """
    if not isinstance(source, str):
        return _jinja_compile(env, source, name, filename, raw, defer_init)
    key = (source, name, filename, raw, defer_init, env.block_start_string, env.block_end_string,
           env.variable_start_string, env.variable_end_string, env.comment_start_string, env.comment_end_string,
           env.line_statement_prefix, env.line_comment_prefix, env.trim_blocks, env.lstrip_blocks,
           env.newline_sequence, env.keep_trailing_newline, env.optimized, env.autoescape, env.is_async,
           tuple(sorted(env.extensions)))
    if key not in _compiled:
        _compiled[key] = _jinja_compile(env, source, name, filename, raw, defer_init)
    return _compiled[key]


jinja2.Environment.compile = _cached_compile

FIRMWARE = {"max4": "01.01.07.02", "plus5": "01.01.02.02", "smart5": "smart5-01.01.02.01"}
# The Q2's, which only the flows that name the Q2 run on.
Q2_FIRMWARE = "q2-01.01.03.04"
# Klipper modules loaded from klipper/klippy/extras for their sections, or when another module loads them.
KLIPPER_MODULES = {
    "gcode_macro", "save_variables", "pause_resume", "exclude_object", "respond", "gcode_arcs",
    "homing_override", "print_stats_manager", "delayed_gcode", "display_status", "filament_switch_sensor",
    "tuning_tower", "print_stats", "idle_timeout",
}

# Sections whose objects these flows never reach, and what they are on the printer.
IGNORED_SECTIONS = {
    "mcu": "the boards' serial links",
    "stepper_x": "read by the stand-in toolhead's kinematics",
    "stepper_y": "read by the stand-in toolhead's kinematics",
    "stepper_z": "read by the stand-in toolhead's kinematics",
    "stepper_z1": "the second Z motor",
    "adc_temperature": "a thermistor table",
    "verify_heater": "heater fault checks",
    "duplicate_pin_override": "pin sharing",
    "lis2dw": "the accelerometer",
    "screws_tilt_adjust": "bed screw calibration",
    "bed_screws": "bed screw calibration",
    "d_bus_service_manager": "QIDI's D-Bus link to the touchscreen",
    "cl_interface": "the Max 4's closed-loop driver link, looked up only when present",
    "smart_output_pin": "QIDI's light and camera pins",
    "motor_constants": "the Q2's stepper motor constants",
    "box2base": "the Q2's Box base board",
    "box485": "the Q2's RS-485 Box link",
    "ai_func_manager": "the Q2's camera detection",
}

# Valve Oil's modules an install loads that the harness doesn't, and why: each changes the test process itself, not
# only the printer it stands in for.
VO_NOT_LOADED = {
    "vo_klipper_health": "locks the process's memory in RAM and wraps Klipper's MCU classes for every printer in the "
                         "process; it only logs",
    "vo_klipper_fixes": "patches Klipper's own modules for every printer in the process, and its reactor and MCU "
                        "internals, which the harness stands in for",
    "vo_background_save_config": "runs SAVE_CONFIG's write on a thread and waits for it in reactor pauses, so the "
                                 "clock would follow the host's disk; VO_SAVE_CONFIG_QD is a stand-in here",
}
# Objects Valve Oil's modules load that only report, with the status they give.
REPORTING_OBJECTS = {"query_adc": {}, "error_mcu": {}}

def q2_builds() -> dict:
    """{file: sha256} of QIDI's files on Q2 firmware 01.01.03.04. The fixture installer/tests/fixtures/qidi_box/q2.json
    was recorded on a Q2 with QIDI's earlier 01.01.03.02, so the files 01.01.03.04 changed replace those builds."""
    builds = json.loads((REPO_ROOT / "installer/tests/fixtures/qidi_box/q2.json").read_text(encoding="utf-8"))
    return {**builds["sha256"], **builds["sha256_01.01.03.04"]}


@lru_cache(maxsize=None)
def qidi_module_builds(firmware: str) -> dict:
    """{path under klippy/: sha256} of QIDI's compiled modules on a firmware, as installer/package.yaml pins them for
    Valve Oil's Klipper; qidi.py's stand-ins pick their behaviour by these builds."""
    from installer.runtime.manifest import load_manifest

    if firmware == Q2_FIRMWARE:
        # package.yaml pins none for the Q2, which isn't offered Valve Oil's Klipper; these are the Q2's own builds.
        return {"extras/" + name: sha256 for name, sha256 in q2_builds().items()}
    manifest = load_manifest(REPO_ROOT / "installer/package.yaml")
    for key, files in manifest.system_optimizations.klipper_tree.qidi_modules:
        if key == firmware:
            return {path: pin.sha256 for path, pin in files}
    raise KeyError(f"installer/package.yaml pins no QIDI modules for {firmware}")


@lru_cache(maxsize=None)
def installed_printer_data(printer_id: str) -> Path:
    """printer_data after a real Valve Oil install into the printer's newest stock printer_data."""
    from installer.runtime.cli import resolve_runtime_paths
    from installer.runtime.manifest import load_manifest
    from installer.runtime.reporter import PlainReporter
    from installer.runtime.runner import run_install

    manifest = load_manifest(REPO_ROOT / "installer/package.yaml")
    firmware = {**FIRMWARE, "q2": Q2_FIRMWARE}[printer_id]
    homing = (homing_smart5_fixture_bytes() if printer_id == "smart5"
              # The Q2 ships the Max 4 01.01.06.04 homing.py.
              else homing_fixture_bytes("01.01.06.04") if printer_id == "q2"
              else homing_sync_reset_fixture_bytes())
    root = stock_printer_data(manifest, firmware, homing=homing)
    paths = resolve_runtime_paths(bundle_root=REPO_ROOT, environ=build_env(
        root, moonraker_url="http://moonraker.invalid/printer/objects/query?print_stats"))
    run_install(paths, manifest, PlainReporter(io.StringIO()),
                urlopen=moonraker_urlopen(saved_variables_path=paths.config_root / "saved_variables.cfg"))
    # The boards' serial numbers, which printer.cfg includes; this repository keeps none.
    mcu_ids = root / "config/MCU_ID.cfg"
    if not mcu_ids.exists():
        mcu_ids.write_text("", encoding="utf-8")
    return root


class _TracingHandlers(dict):
    """The dispatcher's command table: each command it hands out records itself on the printer's trace."""

    def __init__(self, printer, *args):
        super().__init__(*args)
        self.printer = printer

    def get(self, cmd, default=None):
        handler = super().get(cmd, default)
        # Only the dispatcher looks a command up with a default (its cmd_default); register_command doesn't.
        if handler is None or default is None:
            return handler
        printer = self.printer

        def traced(gcmd):
            printer.stack.append(gcmd.get_commandline())
            printer.trace.append(Command(cmd, gcmd.get_commandline()))
            try:
                return handler(gcmd)
            finally:
                printer.stack.pop()
        return traced


@dataclass
class Command:
    name: str
    line: str


@dataclass
class Responses:
    lines: list = field(default_factory=list)

    @property
    def errors(self):
        return [line for line in self.lines if line.startswith("!!")]


# The installed extras folder of the printer built last, in Klipper's extras package path.
_INSTALLED_EXTRAS = None
# Each printer not yet closed (close_printers).
PRINTERS: list = []


def close_printers():
    """Close every printer built since the last call."""
    while PRINTERS:
        PRINTERS.pop().close()


class FlowPrinter:
    """Klipper's Printer for the harness: objects, events, and config, with the hardware and QIDI stand-ins."""

    config_error = configfile.error
    command_error = klipper_gcode.CommandError

    def __init__(self, printer_id: str, *, box: qidi.BoxSetup, variables: dict | None = None,
                 filament_detected: bool = True, slow_ready: float = 0., saved_meshes: tuple[str, ...] = (),
                 printer_data: Path | None = None, klipper_root: Path | None = None,
                 firmware: str | None = None, shared: tuple[str, ...] = ()):
        """printer_data: load this printer_data as it is (a copy of it), instead of a fresh install's, without writing
        the Box setup or saved variables into it. klipper_root: the Klipper folder whose klippy/extras holds Valve
        Oil's installed modules, when it isn't printer_data's own klipper folder (the safety checks' printers keep it
        beside printer_data, as the printer does). firmware: the stock firmware the printer runs. shared: entries of
        printer_data nothing writes while the printer runs, such as its klipper folder, linked rather than copied."""
        self.printer_id = printer_id
        # The stock firmware installed into, and its QIDI module builds, which pick the stand-ins' behaviour.
        self.firmware = firmware or {**FIRMWARE, "q2": Q2_FIRMWARE}[printer_id]
        self.qidi_builds = qidi_module_builds(self.firmware)
        hardware.GAPS.clear()
        self.root = temp_path(f"gcode-flow-{printer_id}-") / "printer_data"
        source = printer_data or installed_printer_data(printer_id)
        shutil.copytree(source, self.root, symlinks=True, ignore=lambda folder, names: [
            name for name in names if Path(folder) == Path(source) and name in shared])
        for name in shared:
            if (Path(source) / name).exists():
                (self.root / name).symlink_to(Path(source) / name)
        self.extras = (klipper_root or self.root / "klipper") / "klippy/extras"
        self.config_root = self.root / "config"
        if printer_data is None:
            box.write_config(self.config_root)
            qidi.write_saved_variables(self.config_root / "saved_variables.cfg", box, variables or {})
        # Bed meshes saved by name, where SAVE_CONFIG writes them.
        if saved_meshes:
            printer_cfg = self.config_root / "printer.cfg"
            text = printer_cfg.read_text(encoding="utf-8")
            printer_cfg.unlink()
            printer_cfg.write_text(text + "".join(f"#*# [bed_mesh {name}]\n#*# version = 1\n"
                                                  for name in saved_meshes), encoding="utf-8")
        self.box_setup = box
        # Seconds a klippy:ready callback just before QIDI's Box controller's takes, as on a slow start.
        self.slow_ready = slow_ready
        self.reactor = hardware.Reactor()
        self.reactor.on_error = self._timer_failed
        PRINTERS.append(self)
        self.objects: dict[str, object] = {}
        self.event_handlers: dict[str, list] = {}
        self.state_message = "Printer is not ready"
        self.in_shutdown_state = False
        self.shutdown_message = None
        self.trace: list[Command] = []
        # The commands running in each greenlet, the console's and each timer callback's.
        self._stacks = weakref.WeakKeyDictionary()
        self.responses = Responses()
        self.unknown_commands: list[str] = []
        self.toolhead = None
        # As QIDI starts Klipper, with its log in printer_data/logs, where Valve Oil's modules write their own.
        (self.root / "logs").mkdir(exist_ok=True)
        self.start_args = {"config_file": str(self.config_root / "printer.cfg"),
                           "log_file": str(self.root / "logs" / "klippy.log")}
        self._build(filament_detected)

    @property
    def stack(self) -> list[str]:
        """The commands running in the current greenlet, outermost first."""
        return self._stacks.setdefault(greenlet.getcurrent(), [])

    def _timer_failed(self, timer, error):
        # Klipper's main loop stops on it, and Printer.run() shuts down and runs the loop again.
        self.invoke_shutdown("Unhandled exception during run")

    # Klipper's Printer interface
    def get_start_args(self):
        return self.start_args

    def get_reactor(self):
        return self.reactor

    def get_state_message(self):
        if self.in_shutdown_state:
            return self.state_message, "shutdown"
        return self.state_message, "ready" if self.state_message == "Printer is ready" else "startup"

    def is_shutdown(self):
        return self.in_shutdown_state

    def add_object(self, name, obj):
        if name in self.objects:
            raise self.config_error("Printer object '%s' already created" % (name,))
        self.objects[name] = obj

    def lookup_object(self, name, default=configfile.sentinel):
        if name in self.objects:
            return self.objects[name]
        if default is configfile.sentinel:
            raise self.config_error("Unknown config object '%s'" % (name,))
        return default

    def lookup_objects(self, module=None):
        if module is None:
            return list(self.objects.items())
        prefix = module + " "
        objs = [(n, o) for n, o in self.objects.items() if n.startswith(prefix)]
        if module in self.objects:
            return [(module, self.objects[module])] + objs
        return objs

    def load_object(self, config, section, default=configfile.sentinel):
        if section in self.objects:
            return self.objects[section]
        if section.split()[0] in KLIPPER_MODULES:
            return self._load(config, section)
        if section in REPORTING_OBJECTS:
            self.add_object(section, hardware.StatusOnly(REPORTING_OBJECTS[section]))
            return self.objects[section]
        if section.split()[0] == "pwm_cycle_time":
            # vo_beeper's beeper, which it adds to the config.
            self._load_section(config, section)
            return self.objects[section]
        if default is not configfile.sentinel:
            return default
        raise self.config_error("harness: load_object(%r) has no stand-in" % (section,))

    def register_event_handler(self, event, callback):
        self.event_handlers.setdefault(event, []).append(callback)

    def send_event(self, event, *params):
        return [hardware.handling(cb, *params) for cb in self.event_handlers.get(event, [])]

    def close(self):
        """Disconnect, as Klipper does when it exits, so modules stop their threads, and end the timer callbacks left
        waiting. A thread left running keeps the printer and its open files."""
        self.send_event("klippy:disconnect")
        self.reactor.close()

    def invoke_shutdown(self, msg, details=None):
        if self.in_shutdown_state:
            return
        self.in_shutdown_state = True
        self.state_message = self.shutdown_message = msg
        for cb in self.event_handlers.get("klippy:shutdown", []):
            try:
                hardware.handling(cb)
            except Exception:
                logging.exception("harness: shutdown handler failed")

    def invoke_async_shutdown(self, msg, details=None):
        self.invoke_shutdown(msg, details)

    def request_exit(self, result):
        pass

    def set_rollover_info(self, name, info, log=True):
        pass

    # Building the printer
    def _build(self, filament_detected):
        gcode = klipper_gcode.GCodeDispatch(self)
        gcode.base_gcode_handlers = gcode.gcode_handlers = _TracingHandlers(self, gcode.base_gcode_handlers)
        gcode.ready_gcode_handlers = _TracingHandlers(self, gcode.ready_gcode_handlers)
        gcode.register_output_handler(self.responses.lines.append)
        default = gcode.cmd_default

        def unknown(gcmd):
            if gcmd.get_command():
                self.unknown_commands.append(gcmd.get_commandline())
            return default(gcmd)
        gcode.cmd_default = unknown
        self.add_object("gcode", gcode)
        self.add_object("webhooks", hardware.Webhooks(self))
        pconfig = configfile.PrinterConfig(self)
        self.add_object("configfile", pconfig)
        config = pconfig.read_main_config()
        self._redirect_paths(config)
        self.config = config
        self.toolhead = hardware.Toolhead(config, self)
        self.toolhead.stack_source = lambda: tuple(self.stack)
        self.add_object("toolhead", self.toolhead)
        self._load(config, "gcode_move")
        # exclude_object looks tuning_tower up without a default when the first part is cancelled.
        self._load(config, "tuning_tower")
        self.add_object("heaters", hardware.Heaters(self))
        self.add_object("stepper_enable", hardware.StepperEnable(self))
        self.add_object("homing", hardware.Homing(self, second_homing_command=self.printer_id == "smart5"))
        # The toolhead loads it, as Klipper's does.
        self._load(config, "idle_timeout")
        self.add_object("virtual_sdcard", sdcard.load(self, config))
        self.add_object("motion_report", hardware.StatusOnly({"live_position": None, "live_velocity": 0.}))
        # Klipper's C step generation, which Valve Oil's own slot moves append to (hardware.StepGeneration).
        self.step_generation = hardware.StepGeneration(self.reactor)
        self.add_object("motion_queuing", self.step_generation)
        chelper.get_ffi = lambda: (self.step_generation, self.step_generation)
        self.vendor = qidi.Vendor(self, config)
        if self.printer_id == "q2":
            # QIDI's Q2 Klipper's; QIDI's Q2 PRINT_END sends it to forget the last file printed, which no flow reads.
            gcode.register_command("CLEAR_LAST_FILE", lambda gcmd: None)
        for section_config in config.get_prefix_sections(""):
            self._load_section(config, section_config.get_name())
        self._build_settings(pconfig, config)
        sensor = self.lookup_object("filament_switch_sensor filament_switch_sensor", None)
        self.send_event("klippy:mcu_identify")
        for cb in self.event_handlers.get("klippy:connect", []):
            hardware.handling(cb)
        self.state_message = "Printer is ready"
        for cb in self.event_handlers.get("klippy:ready", []):
            hardware.handling(cb)
        if sensor is not None:
            self.set_filament_detected(filament_detected)
        # delayed_gcode and the macros' startup work (INIT_GLOBALS and the like) run in Klipper's first seconds.
        self.reactor.advance(self.reactor.monotonic() + 10.)

    def _build_settings(self, pconfig, config):
        """configfile's settings: Klipper lists each option its modules parsed, typed as they parsed it. The
        stand-ins parse only what they use, so every other option is listed as a number when it reads as one."""
        settings = {}
        for section in config.fileconfig.sections():
            entries = settings.setdefault(section.lower(), {})
            for option, value in config.fileconfig.items(section):
                entries[option] = _setting(value)
        for (section, option), value in pconfig.validate.access_tracking.items():
            settings.setdefault(section, {})[option] = value
        pconfig.validate.status_settings = settings

    def _redirect_paths(self, config):
        fileconfig = config.fileconfig
        for section in fileconfig.sections():
            for option, value in fileconfig.items(section):
                for home in ("/home/qidi/printer_data", "~/printer_data"):
                    if home in value:
                        fileconfig.set(section, option, value.replace(home, str(self.root)))

    def _load_section(self, config, section):
        module = section.split()[0]
        if section in self.objects:
            return
        if module in KLIPPER_MODULES:
            self._load(config, section)
        elif module.startswith("vo_"):
            if module not in VO_NOT_LOADED:
                self._load_valve_oil(config, section)
            elif module == "vo_background_save_config":
                # Its save runs SAVE_CONFIG's write on a thread; the mesh and offsets it saves aren't read back here.
                self.gcode.register_command("VO_SAVE_CONFIG_QD", lambda gcmd: None)
        elif self.vendor.load(config, section):
            pass
        elif module == "printer":
            pass
        elif module == "extruder":
            self.toolhead.set_extruder(hardware.Extruder(config.getsection(section), self.lookup_object("heaters")),
                                       0.)
            self.add_object(section, self.toolhead.extruder)
        elif module == "heater_bed":
            heater = self.lookup_object("heaters").add_heater(config.getsection(section), "heater_bed",
                                                               "heater_bed")
            self.add_object(section, heater)
            hardware.register_bed_commands(self, heater)
        elif module == "heater_generic":
            name = section.split()[-1]
            self.add_object(section, self.lookup_object("heaters").add_heater(config.getsection(section), name,
                                                                              "chamber"))
        elif module == "temperature_sensor":
            sensor = hardware.TemperatureSensor()
            self.add_object(section, sensor)
            self.lookup_object("heaters").add_sensor(section, sensor)
        elif module in ("fan_generic", "heater_fan", "controller_fan"):
            self.add_object(section, hardware.Fan(config.getsection(section), module == "fan_generic"))
        elif module == "output_pin":
            self.add_object(section, hardware.OutputPin(config.getsection(section)))
        elif module == "pwm_cycle_time":
            self.add_object(section, hardware.PwmCyclePin(config.getsection(section)))
        elif module == "neopixel":
            self.add_object(section, hardware.Led(config.getsection(section)))
        elif section == "bed_mesh":
            self.add_object(section, hardware.BedMesh(self, config.getsection(section)))
        elif module == "bed_mesh":
            pass  # A saved mesh, which bed_mesh reads.
        elif module == "input_shaper":
            self.add_object(section, hardware.InputShaper(config.getsection(section)))
        elif module in ("tmc2209", "tmc2240"):
            self.add_object(section, hardware.StepperDriver(config.getsection(section)))
        elif module == "cuc":
            if "cuc" not in self.objects:
                self.objects["cuc"] = hardware.BoardControl(self)
            self.add_object(section, self.objects["cuc"])
        elif module == "closed_loop":
            self.add_object(section, hardware.ClosedLoop(self))
        elif module == "probe_air":
            probe = hardware.Probe(self, config.getsection(section))
            self.add_object(section, probe)
            # air.so's probe also adds itself as `probe` (its strings hold add_object and probe; a Plus 5 01.01.02.01
            # lists both objects, runtime-confirmed in observations/qidi-platform.md).
            self.add_object("probe", probe)
        elif module == "z_tilt":
            self.add_object(section, hardware.ZTilt(self, config.getsection(section)))
        elif module == "force_move":
            self.add_object(section, hardware.ForceMove(self))
        elif module == "resonance_tester":
            # Input shaper calibration, which these flows don't run; the Q2's SHAPER_CALIBRATE macro renames its command.
            self.gcode.register_command("SHAPER_CALIBRATE", lambda gcmd: None)
        elif module in IGNORED_SECTIONS:
            pass
        else:
            raise hardware.HarnessGap(f"no stand-in or reason to ignore [{section}]; add one to printer.py")

    def _load(self, config, section):
        if section in self.objects:
            return self.objects[section]
        module_parts = section.split()
        module = self._klipper_module(module_parts[0])
        init = getattr(module, "load_config_prefix" if len(module_parts) > 1 else "load_config")
        if module_parts[0] == "filament_switch_sensor" and "buttons" not in self.objects:
            self.objects["buttons"] = hardware.Buttons(config)
        self.objects[section] = init(config.getsection(section))
        return self.objects[section]

    def _klipper_module(self, name):
        """A Klipper module, from klipper/printers/<printer>/ where the printer's QIDI Klipper differs from the
        Max 4's (klipper/printers/README.md)."""
        override = REPO_ROOT / "klipper/printers" / self.printer_id / "klippy/extras" / f"{name}.py"
        if not override.exists():
            return importlib.import_module("extras." + name)
        spec = importlib.util.spec_from_file_location("extras." + name, override)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def _load_valve_oil(self, config, section):
        module = self._import_valve_oil(section)
        init = getattr(module, "load_config_prefix" if len(section.split()) > 1 else "load_config")
        self.objects[section] = obj = init(config.getsection(section))
        if section == "vo_box_flow_recovery":
            # It recognises QIDI's flow controller by the sha256 of its module file, which here is qidi.py's; the
            # printer's is the build installer/package.yaml pins for its firmware.
            obj._controller_build = lambda: self.qidi_builds.get("extras/multi_color_controller.so")

    def _import_valve_oil(self, section):
        # This printer's installed modules, imported from Klipper's extras package as Klipper imports them; one
        # imported for another printer is imported again when this printer's copy differs.
        import extras
        global _INSTALLED_EXTRAS
        installed = str(self.extras)
        if _INSTALLED_EXTRAS in extras.__path__:
            extras.__path__.remove(_INSTALLED_EXTRAS)
        extras.__path__.insert(0, installed)
        _INSTALLED_EXTRAS = installed
        name = "extras." + section.split()[0]
        module = importlib.import_module(name)
        imported, mine = Path(module.__file__), Path(installed, Path(module.__file__).name)
        if imported != mine and (not imported.exists() or mine.read_bytes() != imported.read_bytes()):
            del sys.modules[name]
            module = importlib.import_module(name)
        return module

    # What a test does with the printer
    @property
    def gcode(self):
        return self.lookup_object("gcode")

    def run(self, script: str):
        """Run G-code as the console does."""
        try:
            self.gcode.run_script(script)
        finally:
            self.reactor.end_command()

    def start_print(self, text: str, *, at=(150., 150., 2.), nozzle=220., bed=60., name="job.gcode"):
        """Print `text` from the virtual SD card, with the printer as print start leaves it: X, Y, and Z homed, the
        nozzle and bed at temperature, absolute moves and relative extrusion, and the toolhead over the print."""
        self.toolhead.set_position([*at, 0.], homing_axes=(0, 1, 2))
        heaters = self.lookup_object("heaters")
        for name_, temperature in (("extruder", nozzle), ("heater_bed", bed)):
            heater = heaters.lookup_heater(name_)
            heater.set_temp(temperature)
            heater.set_smoothed_temp(temperature)
        self.run("G90\nM83\nG92 E0")
        self.print_file(text, name=name)

    def print_file(self, text: str, *, name="job.gcode"):
        """Start `text` as QIDI's touchscreen and Moonraker do, from printer_data/.cache, and run it until it ends,
        pauses, or fails."""
        sdcard.point_at(self)
        (self.root / ".cache" / name).write_text(text, encoding="utf-8")
        self.job_lines = text.split("\n")
        self.trace.clear()
        self.toolhead.moves.clear()
        self.lookup_object("virtual_sdcard").recorder.lines.clear()
        self.command("SDCARD_PRINT_FILE FILENAME=%s" % (name,))

    def moves_from_line(self, line: int) -> int:
        """How many moves the toolhead had queued when the print loop sent file line `line`."""
        offset = sum(len(text.encode()) + 1 for text in self.job_lines[:line])
        return dict(self.lookup_object("virtual_sdcard").recorder.lines)[offset]

    def idle(self, at=(150., 150., 20.), homed=True):
        """The printer between prints: X, Y, and Z homed (or not) with the toolhead at `at`, heaters off."""
        self.toolhead.set_position([*at, 0.], homing_axes=(0, 1, 2) if homed else ())
        if not homed:
            self.toolhead.homed.clear()
        self.trace.clear()
        self.toolhead.moves.clear()

    def operator(self, script: str):
        """Send G-code as the operator does, through Moonraker to Klipper's gcode/script endpoint, then let the clock
        catch up as command() does."""
        sdcard.point_at(self)
        try:
            self.lookup_object("webhooks").call("gcode/script", script=script)
        finally:
            self.reactor.end_command()
        self.reactor.advance(self.reactor.monotonic())

    def command(self, script: str):
        """Run G-code as the console does, then let the clock catch up with what it queued and let anything it
        started, such as the print loop, run."""
        sdcard.point_at(self)
        self.run(script)
        self.reactor.advance(self.reactor.monotonic())

    def set_filament_detected(self, detected: bool):
        sensor = self.lookup_object("filament_switch_sensor filament_switch_sensor")
        handler = self.lookup_object("buttons").handlers["filament_switch_sensor filament_switch_sensor"]
        hardware.handling(handler, self.reactor.monotonic(), detected)
        if self.reactor.at_top_level():
            self.reactor.advance(self.reactor.monotonic())
        return sensor

    def status(self, name):
        return self.lookup_object(name).get_status(self.reactor.monotonic())

    def variables(self):
        return dict(self.lookup_object("save_variables").allVariables)


def _setting(value: str):
    """An option as Klipper's getfloat or getfloatlist would read it, or the text."""
    try:
        return float(value)
    except ValueError:
        pass
    parts = [part.strip() for part in value.split(",")]
    if len(parts) > 1:
        try:
            return tuple(float(part) for part in parts)
        except ValueError:
            pass
    return value
