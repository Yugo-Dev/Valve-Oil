"""vo_usb_tag_reader: a spool tag held to a USB reader sets the external spool as the Box would set a slot reading it,
only between prints, and the reader comes and goes with plugs and unplugs without Klipper restarting."""
from __future__ import annotations

import ast
import shutil
import tempfile
import threading
import types
import unittest
from pathlib import Path

from installer.tests.klipper import test_box_rfid as box_tests
from installer.tests.klipper.test_box_rfid import (ANYCUBIC, BAMBU_BLOCKS, BLANK_NTAG, CREALITY_BLOCKS,
                                                   CREALITY_KEY, ELEGOO, OPENSPOOL_BASIC, QIDI_BLOCK, QIDI_SPOOL,
                                                   QIDI_SPOOL_FF, TIGERTAG, Library, Query, Tag, entry, ntag215,
                                                   opentag3d)
from installer.tests.klipper.test_usb_ccid import FakeCcid, add_device, usb_ccid
from installer.tests.klipper_fakes import NEVER, load_extra

box_rfid = box_tests.box_rfid
extras = types.ModuleType("extras")
extras.__path__ = []
usb_tag_reader = load_extra("usb_tag_reader", "extras.vo_usb_tag_reader", stand_ins={
    "extras": extras, "extras.vo_usb_ccid": usb_ccid, "extras.vo_box_rfid": box_rfid})


def creality():
    blocks = {4 + i: CREALITY_BLOCKS[16 * i:16 * i + 16] for i in range(3)}
    return Tag("classic", key=CREALITY_KEY, block4=blocks[4], blocks=blocks)


# Every kind of tag the Box reads, and ones it can't use.
TAGS = {
    "anycubic": lambda: Tag("ntag", ANYCUBIC),
    "elegoo": lambda: Tag("ntag", ELEGOO),
    "tigertag": lambda: Tag("ntag", TIGERTAG),
    "opentag3d": lambda: Tag("ntag", opentag3d("Bambu Lab", "PLA", "Silk", ["112233", "445566"])),
    "openspool": lambda: Tag("ntag", ntag215(OPENSPOOL_BASIC)),
    "qidi_ntag": lambda: Tag("ntag", ntag215(box_rfid.qidi_block("QFA00", ["E10600"]))),
    "qidi_v1": lambda: Tag("classic", block4=QIDI_BLOCK),
    "qidi_spool": lambda: Tag("classic", **QIDI_SPOOL),
    "qidi_spool_ff": lambda: Tag("classic", block4=QIDI_SPOOL_FF),
    "bambu": lambda: Tag("classic", blocks=BAMBU_BLOCKS, bambu=True),
    "bambu_copy": lambda: Tag("classic", blocks=BAMBU_BLOCKS, block4=BAMBU_BLOCKS[4]),
    "creality": creality,
    "locked": lambda: Tag("classic", key=b"\x12" * 6),
    "blank": lambda: Tag("ntag", BLANK_NTAG),
}


def box_read(tag):
    """read_tag through a Box reader (vo_box_rfid's TagReader on the FM17550 frames)."""
    reader = box_tests.Reader(tag)
    owner = types.SimpleNamespace(reactor=types.SimpleNamespace(mutex=lambda: None))
    card = box_rfid.TagReader(owner, "card_reader_1", types.SimpleNamespace(oid=1), Query(reader.select),
                              Query(reader.transceive), None)
    return card.read_tag(box_rfid.CATALOG)


def usb_reader(fake, root):
    device = usb_ccid.ccid_devices(str(root))[0]
    reader = usb_ccid.CcidReader(device, fake)
    reader.open()
    return reader


class SameReadTest(unittest.TestCase):
    def test_a_tag_reads_the_same_on_the_usb_reader_as_in_a_box_slot(self):
        """The USB reader was folded into Valve Oil instead of keeping valve-tag's own decoders, which could give a
        spool another filament than the Box does, and its tag another hash, so its Spoolman spool wouldn't follow."""
        root = Path(tempfile.mkdtemp(prefix="usb-tag-"))
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        add_device(root, "1-1")
        for name, make in TAGS.items():
            with self.subTest(name):
                box = box_read(make())
                reader = usb_reader(FakeCcid(make()), root)
                usb = usb_tag_reader.UsbCard(reader.poll()).read_tag(box_rfid.CATALOG)
                self.assertEqual(usb, box)
                self.assertNotIn(box.layout, ("read_failed", None))


class Gcode:
    def __init__(self):
        self.messages = []

    def respond_info(self, message):
        self.messages.append(message)

    def create_gcode_command(self, command, commandline, params):
        return types.SimpleNamespace(get=lambda name: params[name])


class SaveVariables:
    def __init__(self):
        self.allVariables = {}

    def cmd_SAVE_VARIABLE(self, gcmd):
        self.allVariables[gcmd.get("VARIABLE")] = ast.literal_eval(gcmd.get("VALUE"))


class Reactor:
    NEVER = NEVER

    def __init__(self):
        self.now = 100.
        self.timers = []

    def monotonic(self):
        return self.now

    def register_async_callback(self, callback):
        callback(self.now)

    def register_timer(self, callback, waketime=None):
        timer = types.SimpleNamespace(callback=callback, waketime=waketime)
        self.timers.append(timer)
        return timer

    def update_timer(self, timer, waketime):
        timer.waketime = waketime


class Box:
    """vo_box_rfid as vo_usb_tag_reader uses it: the filament database, named, and capture."""

    def __init__(self, printer):
        self.database = box_rfid.FilamentDatabase(printer, "/nonexistent", box_rfid.CATALOG)
        self.captured = []

    def named(self, block, name):
        return box_rfid.BoxRfid.named(self, block, name)

    def capture(self, reader, ident, data, reason):
        self.captured.append((reader.report_info(), reason))


class Printer:
    def __init__(self):
        self.reactor, self.gcode, self.save_variables = Reactor(), Gcode(), SaveVariables()
        self.state, self.shutdown, self.events, self.handlers = "standby", False, [], {}
        self.library = Library({"QIDI PLA Basic": entry("QFA00"), "Generic PLA": entry("QFA90", "Generic"),
                                "QIDI PLA Matte": entry("QFA01"), "Elegoo PLA": entry("QFA94", "Elegoo"),
                                "Anycubic PLA High Speed": entry("QFX16", "Anycubic"),
                                "Bambu PLA Silk": entry("QFZ27", "Bambu"),
                                "Creality Hyper PLA": entry("QFW27", "Creality")})
        self.box = Box(self)
        self.stats = types.SimpleNamespace(get_status=lambda eventtime: {"state": self.state})

    def get_reactor(self):
        return self.reactor

    def lookup_object(self, name, default=None):
        return {"gcode": self.gcode, "save_variables": self.save_variables, "print_stats": self.stats,
                "vo_box_rfid": self.box, "vo_filament_library": self.library}.get(name, default)

    def register_event_handler(self, event, handler):
        self.handlers[event] = handler

    def send_event(self, event, *params):
        self.events.append((event,) + params)

    def is_shutdown(self):
        return self.shutdown


class Config:
    def __init__(self, printer, **values):
        self.printer, self.values = printer, values

    def get_printer(self):
        return self.printer

    def get(self, name, default=None):
        return self.values.get(name, default)


class ModuleTest(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix="usb-tag-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        self.printer = Printer()
        self.module = usb_tag_reader.UsbTagReader(Config(self.printer, sysfs_devices=str(self.root)))
        self.fakes = {}
        self.module.open_reader = lambda device: usb_ccid.CcidReader(device, self.fakes[device.key])

    def plug(self, name="1-1", devnum=5, tag=None, **kwargs):
        add_device(self.root, name, devnum=devnum)
        fake = self.fakes[(name, 1, devnum)] = FakeCcid(tag, **kwargs)
        return fake

    def unplug(self, fake, name="1-1"):
        fake.gone = True
        shutil.rmtree(self.root / name)
        shutil.rmtree(self.root / (name + ":1.0"))

    def variables(self):
        return self.printer.save_variables.allVariables

    def status(self):
        return self.module.get_status(0)

    def tap(self, tag):
        """A tag held to an open reader, read by one poll."""
        self.fake.tag = tag
        self.module._poll(self.reader)

    def open(self, **kwargs):
        self.fake = self.plug(**kwargs)
        self.reader = self.module._find()
        self.assertIsNotNone(self.reader)

    def test_a_recognized_tag_sets_the_external_spool_and_its_spoolman_spool(self):
        self.open()
        self.tap(Tag("ntag", ANYCUBIC))
        self.assertEqual(self.variables(), {"filament_slot16": "QFX16", "color_slot16": ["E10600"]})
        self.assertEqual(self.status()["last"], {"result": "applied", "filament": "Anycubic PLA High Speed",
                                                 "colors": ["E10600"]})
        self.assertIn("the external spool is Anycubic PLA High Speed", self.printer.gcode.messages[-1])
        # The Box's hash for the same tag, so its Spoolman spool follows it between a Box slot and here.
        box = box_read(Tag("ntag", ANYCUBIC))
        event, slot, tag, uid, profile = self.printer.events[-1]
        self.assertEqual((event, slot, tag, uid), (box_rfid.SLOT_READ_EVENT, 16, box_rfid.tag_id(box.ident),
                                                   "04A1B2C3D4E5F6"))
        self.assertEqual(profile["vendor"], "Anycubic")

    def test_a_tag_left_on_the_reader_applies_once(self):
        self.open()
        self.tap(Tag("ntag", ANYCUBIC))
        self.printer.save_variables.allVariables.clear()
        self.module._poll(self.reader)
        self.module._poll(self.reader)
        self.assertEqual(self.variables(), {})
        self.assertEqual(len(self.printer.events), 1)

    def test_qidis_own_spools_read_as_the_box_reads_them(self):
        """QIDI's spools carry the original layout, which QIDI's box_rfid maps from material and color numbers."""
        self.open()
        self.tap(Tag("classic", **QIDI_SPOOL))  # material 11, color 1
        self.assertEqual(self.variables(), {"filament_slot16": "QFB54", "color_slot16": ["FAFAFA"]})
        self.assertIsNone(self.printer.events[-1][4])  # no profile, as from a Box slot

    def test_a_tag_that_cant_be_used_changes_nothing_and_saves_a_report(self):
        self.open()
        self.tap(Tag("classic", key=b"\x12" * 6))
        self.assertEqual(self.variables(), {})
        self.assertEqual(self.status()["last"], {"result": "unrecognized"})
        self.assertEqual(self.printer.box.captured[-1][1], "locked")
        self.assertEqual(self.printer.box.captured[-1][0]["reader"], "usb_reader")
        self.assertEqual(self.printer.events, [])

    def test_a_tag_during_a_print_changes_nothing(self):
        """The external spool's filament and spool stay as the print started with them, paused or running."""
        self.open()
        for state in ("printing", "paused"):
            self.printer.state = state
            self.reader.present.clear()
            self.tap(Tag("ntag", ANYCUBIC))
            self.assertEqual(self.variables(), {})
            self.assertEqual(self.printer.events, [])
            self.assertEqual(self.status()["last"], {"result": "printing"})
            self.assertIn("only between prints", self.printer.gcode.messages[-1])

    def test_a_tag_that_leaves_mid_read_changes_nothing_and_is_read_again(self):
        self.open()
        self.fake.lost_after = 4
        self.tap(Tag("ntag", ntag215(OPENSPOOL_BASIC)))
        self.assertEqual(self.status()["last"], {"result": "incomplete"})
        self.assertEqual(self.variables(), {})
        self.fake.lost_after = None
        self.module._poll(self.reader)
        self.assertEqual(self.variables()["filament_slot16"], "QFA90")

    def test_nothing_applies_after_a_shutdown(self):
        self.open()
        self.printer.shutdown = True
        self.tap(Tag("ntag", ANYCUBIC))
        self.assertEqual(self.variables(), {})

    def test_readers_come_and_go_with_plugs_and_unplugs(self):
        """Readers are plugged in and pulled out while Klipper runs, mid-print too. Each is found within a search,
        and let go at the next poll once unplugged, as often as that happens, with no Klipper restart."""
        self.assertIsNone(self.module._find())
        self.assertIsNone(self.status()["reader"])
        for devnum in (5, 6, 7):
            fake = self.plug(devnum=devnum)
            reader = self.module._find()
            self.assertEqual(self.status()["reader"], "ACS ACR1552U (072f:2224)")
            self.unplug(fake)
            with self.assertRaises(usb_ccid.UsbError) as raised:
                self.module._poll(reader)
            self.module._lost(reader, raised.exception)
            self.assertIsNone(self.status()["reader"])
            self.assertEqual(fake.closed, 1)
            self.assertIsNone(self.module._find())
        self.assertEqual(self.module.failures, {})
        self.assertIn("disconnected", self.printer.gcode.messages[-1])

    def test_unplugged_mid_read_changes_nothing(self):
        self.open()
        self.fake.tag = Tag("ntag", ANYCUBIC)
        real = self.fake.apdu

        def unplug_after_uid(command):
            answer = real(command)
            if command[:2] == b"\xff\xb0":
                self.fake.gone = True
            return answer
        self.fake.apdu = unplug_after_uid
        with self.assertRaises(usb_ccid.UsbError):
            self.module._poll(self.reader)
        self.assertEqual(self.variables(), {})

    def test_a_reader_that_cant_be_opened_is_tried_again_later_and_not_forgotten(self):
        """A reader another program holds, or one that keeps failing, mustn't be opened every search or fill the
        log, and works once it can be opened. Its failure is logged when it starts and again at every tenth
        failure, so a reader that never comes good stays visible instead of falling silent forever."""
        fake = self.plug()
        fake.busy = True
        with self.assertLogs(level="INFO") as logs:
            self.assertIsNone(self.module._find())
            self.printer.reactor.now += 1
            self.assertIsNone(self.module._find())  # waiting
            self.assertEqual(fake.opened, 1)
            for _ in range(9):
                self.printer.reactor.now += 31  # past every wait the ladder can ask for
                self.assertIsNone(self.module._find())
            self.assertEqual(fake.opened, 10)
        self.assertEqual(len([line for line in logs.output if "can't use" in line]), 2)
        fake.busy = False
        self.printer.reactor.now += 60
        self.assertIsNotNone(self.module._find())
        self.assertEqual(self.module.failures, {})

    def test_a_failing_reader_is_retried_within_ten_seconds(self):
        """A reader that recovers between attempts is missed for as long as its last wait, and this reader went
        untried for half a minute at a stretch while it answered nothing: the ladder stops at ten seconds, so a
        window in which the reader would connect is not missed for half a minute at a time."""
        fake = self.plug()
        fake.busy = True
        for _ in range(4):
            self.printer.reactor.now += 31  # past every wait the ladder can ask for
            self.module._find()
        failures = self.module.failures[("1-1", 1, 5)]
        self.assertEqual(failures[0], 4)
        self.assertLessEqual(failures[1] - self.printer.reactor.now, 10.0)

    def test_the_thread_finds_polls_and_lets_go_of_the_reader(self):
        """The loop Klipper runs on the reader thread: a failure in a poll never ends it, and stopping releases the
        reader."""
        fake = self.plug(tag=Tag("ntag", ANYCUBIC))
        steps = []

        def wait(seconds):
            steps.append(seconds)
            if len(steps) == 3:
                fake.apdu = lambda command: (_ for _ in ()).throw(RuntimeError("reader bug"))
            if len(steps) == 5:
                fake.apdu = FakeCcid.apdu.__get__(fake)
            if len(steps) >= 8:
                self.module.stop.set()
            return self.module.stop.is_set()
        self.module.stop.wait = wait
        with self.assertLogs(level="INFO"):
            self.module._run()
        self.assertEqual(self.variables()["filament_slot16"], "QFX16")
        self.assertIsNone(self.status()["reader"])
        self.assertGreaterEqual(fake.closed, 1)

    def test_klipper_stopping_stops_the_thread(self):
        self.printer.handlers["klippy:ready"]()
        self.assertTrue(self.module.thread.is_alive())
        self.printer.handlers["klippy:disconnect"]()
        self.assertIsNone(self.module.thread)
        self.assertTrue(self.module.stop.is_set())

    def test_the_stop_join_out_waits_an_exchange(self):
        """Stopping joins the thread for STOP_WAIT while it finishes the exchange it is inside, and an exchange can
        hold a USB transfer of TIMEOUT_MS and then its whole reply window, so the join must out-wait one exchange
        or a stopping thread looks gone while it is still finishing one."""
        self.assertGreaterEqual(usb_tag_reader.STOP_WAIT, 2 * usb_ccid.TIMEOUT_MS / 1000)

    def test_a_search_failure_never_ends_the_thread(self):
        """The search is guarded: whatever it throws is logged and the thread goes on to find the reader. A thread
        that died in the search died silently, and nothing restarts it, because klippy:ready comes once per run."""
        fake = self.plug(tag=Tag("ntag", ANYCUBIC))
        real = self.module.open_reader
        thrown = []

        def search_twice(device):
            if not thrown:
                thrown.append(True)
                raise RuntimeError("reader bug")
            return real(device)
        self.module.open_reader = search_twice
        steps = []

        def wait(seconds):
            steps.append(seconds)
            if len(steps) >= 4:
                self.module.stop.set()
            return self.module.stop.is_set()
        self.module.stop.wait = wait
        with self.assertLogs(level="ERROR") as logs:
            self.module._run()
        self.assertEqual(steps[0], usb_tag_reader.SEARCH_INTERVAL)
        self.assertIn("reader bug", " ".join(logs.output))
        self.assertEqual(self.variables()["filament_slot16"], "QFX16")
        self.assertEqual(fake.closed, 1)
        self.assertIsNone(self.status()["last_error"])

    def test_ready_replaces_a_dead_thread(self):
        """klippy:ready comes once per run, so ready must treat a thread that died as absent and start another;
        keeping the dead handle meant the reader stayed dead until Klipper restarted."""
        dead = threading.Thread(target=lambda: None)
        dead.start()
        dead.join()
        self.module.thread = dead
        self.printer.handlers["klippy:ready"]()
        self.assertIsNot(self.module.thread, dead)
        self.assertTrue(self.module.thread.is_alive())
        self.module._stop()
        self.assertIsNone(self.module.thread)

    def test_the_watchdog_restarts_a_dead_thread(self):
        """The watchdog is the in-process safety net for a thread that died without a stop: it is logged loudly,
        replaced, and keeps watch afterwards."""
        dead = threading.Thread(target=lambda: None)
        dead.start()
        dead.join()
        self.module.thread = dead
        with self.assertLogs(level="ERROR") as logs:
            self.assertEqual(self.module._watchdog(100.), 100. + usb_tag_reader.WATCHDOG_INTERVAL)
        self.assertTrue(self.module.thread.is_alive())
        self.assertIn("died", " ".join(logs.output))
        self.module._stop()

    def test_the_watchdog_leaves_a_live_thread_alone(self):
        thread = types.SimpleNamespace(is_alive=lambda: True)
        self.module.thread = thread
        self.assertEqual(self.module._watchdog(100.), 100. + usb_tag_reader.WATCHDOG_INTERVAL)
        self.assertIs(self.module.thread, thread)

    def test_status_reports_failures_and_the_last_error_while_the_reader_fails(self):
        """A stuck reader shows in the status instead of only in the log, so the next failure is visible without
        the journal."""
        fake = self.plug()
        fake.busy = True
        self.module._find()
        status = self.status()
        self.assertEqual(status["failures"], 1)
        self.assertIn("busy", status["last_error"])
        self.assertFalse(status["thread_alive"])
        fake.busy = False
        self.printer.reactor.now += 60
        self.assertIsNotNone(self.module._find())
        self.assertEqual(self.status()["reader"], "ACS ACR1552U (072f:2224)")
        self.assertEqual(self.status()["failures"], 0)
        self.assertIsNone(self.status()["last_error"])


if __name__ == "__main__":
    unittest.main()
