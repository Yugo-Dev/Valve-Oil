# Batch-mode probes for vo_chopper_tuning's homing, copied into a test copy
# of klipper/klippy/extras by installer/tests/klipper/
# test_chopper_tuning_homing.py. It logs, as JSON:
# - each CHOPCONF write to stepper_x's and stepper_y's drivers, with its
#   fields and the earliest MCU clock it may go out at
# - each endstop's homing start and the homing move's end, as MCU clocks
# - each G-code error, so the log shows what came before it
# TEST_FAIL_NEXT_HOME makes the next homing move end without a trigger, as a
# home that never finds the end of the axis does.
#
# This file may be distributed under the terms of the GNU GPLv3 license.
import json, logging
import mcu
from . import bus

FIELDS = ("tbl", "toff", "hstrt", "hend", "tpfd")
CHOPCONF = 0x6c


def log(kind, **values):
    values["kind"] = kind
    logging.info("vo_test_chopper_tuning_homing %s", json.dumps(values))


class Probe:
    def __init__(self, config):
        self.printer = printer = config.get_printer()
        self.fail_next = False
        self.oids = {}
        probe = self
        send = bus.MCU_SPI.spi_send

        def spi_send(spi, data, minclock=0, reqclock=0):
            name = probe.oids.get(spi.get_oid())
            if name is not None and len(data) == 5 \
                    and data[0] == CHOPCONF | 0x80:
                value = int.from_bytes(bytes(data[1:]), "big")
                fields = probe.fields[name]
                log("write", stepper=name, minclock=minclock,
                    registers={f: fields.get_field(f, value, "CHOPCONF")
                               for f in FIELDS})
            return send(spi, data, minclock, reqclock)
        bus.MCU_SPI.spi_send = spi_send
        home_start = mcu.MCU_endstop.home_start
        home_wait = mcu.MCU_endstop.home_wait

        def start(endstop, print_time, *args, **kwargs):
            log("home start",
                clock=endstop.get_mcu().print_time_to_clock(print_time),
                steppers=sorted(s.get_name()
                                for s in endstop.get_steppers()))
            return home_start(endstop, print_time, *args, **kwargs)

        def wait(endstop, home_end_time):
            trigger = home_wait(endstop, home_end_time)
            log("home end",
                clock=endstop.get_mcu().print_time_to_clock(home_end_time),
                failed=probe.fail_next)
            if probe.fail_next:
                probe.fail_next = False
                return 0.
            return trigger
        mcu.MCU_endstop.home_start = start
        mcu.MCU_endstop.home_wait = wait
        self.fields = {}
        for name in ("stepper_x", "stepper_y"):
            tmc = printer.lookup_object("tmc2240 " + name)
            self.oids[tmc.mcu_tmc.tmc_spi.spi.get_oid()] = name
            self.fields[name] = tmc.fields
        printer.register_event_handler("klippy:ready", self._ready)
        printer.register_event_handler("gcode:command_error", self._error)
        gcode = printer.lookup_object('gcode')
        gcode.register_command("TEST_FAIL_NEXT_HOME",
                               self.cmd_TEST_FAIL_NEXT_HOME)
    def _ready(self):
        log("ready")
    def _error(self, *args):
        log("error")
    def cmd_TEST_FAIL_NEXT_HOME(self, gcmd):
        self.fail_next = True


def load_config(config):
    return Probe(config)
