# USB spool tag reader for the external spool, for Valve Oil.
#
# A USB CCID contactless reader plugged into the printer (vo_usb_ccid) reads
# a spool's tag when it is held to the reader, through the same read as a
# QIDI Box slot's (vo_box_rfid's TagCard), so a tag decodes the same at both.
# The reader idea and its USB code come from valve-tag
# (https://github.com/brandonblock/valve-tag) by brandonblock.
#
# A thread of its own finds the reader and reads it, so no USB transfer runs
# on Klipper's main loop. While no reader is open it looks for one in sysfs
# every SEARCH_INTERVAL; an open reader's slot is polled every POLL_INTERVAL.
# An unplugged reader fails its next poll and is let go, and one plugged in
# is found at the next search, as often as that happens. A reader that fails
# again and again, or that another program holds, is tried again after a wait
# that doubles up to MAX_BACKOFF, logged when that starts and again at every
# tenth failure until it works. Nothing ends the thread: whatever the search
# throws is logged and it goes on, and a timer on Klipper's main loop starts
# a new thread if this one ever dies, because klippy:ready comes once per run.
#
# Each finished read goes to Klipper's main loop. There, between prints, a
# recognized tag sets the external spool's filament and colors with
# SAVE_VARIABLE, as choosing them in either UI does, and is reported as a
# read of slot 16 with vo_box_rfid's SLOT_READ_EVENT, so vo_spoolman gives the
# external spool that tag's Spoolman spool. A tag that can't be used saves a
# spool tag report through vo_box_rfid, and one read while a print runs or is
# paused changes nothing. A tag is read once each time it comes to the reader.
#
# The status (printer.vo_usb_tag_reader) gives the reader's name, or None
# while none is open, the last read since Klipper started, whether the
# reader's thread is alive, the reader failures in a row, and the last error;
# Valve Oil UI and the VO screen show the reader and the last read on the
# external spool's card.
#
# This file may be distributed under the terms of the GNU GPLv3 license.
import logging
import threading

try:
    from . import vo_usb_ccid as usb_ccid
    from . import vo_box_rfid as box_rfid
except ImportError:  # imported outside Klipper's extras package
    import usb_ccid
    import box_rfid

SLOT = 16
SEARCH_INTERVAL = 2.0
POLL_INTERVAL = 0.3
MAX_BACKOFF = 30.0
STOP_WAIT = 7.0  # out-waits one exchange: a USB transfer of TIMEOUT_MS plus the whole reply window
WATCHDOG_INTERVAL = 5.0  # how often Klipper's main loop checks the reader thread is still alive
LOG_EVERY = 10  # an open failure is logged when it starts and again at every tenth
PRINTING = ("printing", "paused")


class UsbCard(box_rfid.TagCard):
    """The card a CCID reader powered on, as vo_box_rfid's read tree sees a tag."""

    def __init__(self, session):
        self.session = session
        self.ident = box_rfid.ident_for(session.uid, session.sak or 0)
        self.selected = False

    def _select(self):
        if self.ident is None:
            return 0, b""
        if self.selected and not self.session.reselect():
            return 0, b""
        self.selected = True
        return 1, self.ident

    def _login(self, ident, block, key, key_type=0x60):
        return self.session.mifare_login(block, key, key_type == 0x61)

    def _read16(self, block):
        if (self.session.sak or 0) & 0x08:
            return self.session.mifare_read(block)
        return self.session.type2_read(block)


class ReportSource:
    """The USB reader as vo_box_rfid's spool tag reports name it."""

    name = "usb_reader"

    def __init__(self, device):
        self.device = device

    def report_info(self):
        return {"reader": self.name, "device": self.device}


class UsbTagReader:
    def __init__(self, config):
        self.printer = config.get_printer()
        self.reactor = self.printer.get_reactor()
        self.gcode = self.printer.lookup_object("gcode")
        self.sysfs = config.get("sysfs_devices", usb_ccid.SYSFS_DEVICES)
        self.dev_root = config.get("dev_root", "/dev/bus/usb")
        self.open_reader = usb_ccid.CcidReader  # tests give a fake
        self.reader_name, self.last, self.last_error = None, None, None
        self.stop = threading.Event()
        self.thread = None
        self.failures = {}  # device key -> [failures in a row, monotonic time to try again]
        self.watchdog_timer = self.reactor.register_timer(self._watchdog)
        self.printer.register_event_handler("klippy:ready", self._ready)
        self.printer.register_event_handler("klippy:disconnect", self._stop)
        self.printer.register_event_handler("klippy:shutdown", self._stop)

    # ---------------------------------------------------------------- thread
    def _ready(self):
        thread = self.thread
        if thread is not None and thread.is_alive():
            return
        self.stop.clear()
        self.reactor.update_timer(self.watchdog_timer, self.reactor.monotonic() + WATCHDOG_INTERVAL)
        self.thread = threading.Thread(target=self._run, name="vo_usb_tag_reader", daemon=True)
        self.thread.start()

    def _stop(self):
        self.stop.set()
        self.reactor.update_timer(self.watchdog_timer, self.reactor.NEVER)
        thread, self.thread = self.thread, None
        if thread is not None and thread is not threading.current_thread():
            thread.join(STOP_WAIT)

    def _watchdog(self, eventtime):
        """Start the reader thread again if it died without a stop, on Klipper's main loop: klippy:ready comes
        once per run, so a dead thread would otherwise stay dead until Klipper restarted."""
        thread = self.thread
        if thread is not None and not thread.is_alive():
            logging.error("vo_usb_tag_reader: the reader thread died; starting another")
            self._ready()
        return eventtime + WATCHDOG_INTERVAL

    def _post(self, callback, *args):
        """Run CALLBACK(*ARGS) on Klipper's main loop."""
        # vo-actor: a read or a reader plugged in or unplugged, from the reader thread; _apply sets the external
        # spool only between prints, after Klipper is ready, and not after a shutdown.
        self.reactor.register_async_callback(lambda eventtime: callback(*args))

    def _run(self):
        reader = None
        try:
            while not self.stop.is_set():
                try:
                    if reader is None:
                        reader = self._find()
                        self.stop.wait(POLL_INTERVAL if reader is not None else SEARCH_INTERVAL)
                        continue
                    try:
                        self._poll(reader)
                    except Exception as exc:
                        self._lost(reader, exc)
                        reader = None
                        continue
                    self.stop.wait(POLL_INTERVAL)
                except Exception as exc:
                    # Nothing may end the thread here: a thread that dies silently stays dead, because
                    # klippy:ready comes once per run. The reader in hand was already let go, and a search that
                    # raised had none, so it is dropped either way.
                    reader = None
                    self.last_error = "%s: %s" % (type(exc).__name__, exc)
                    logging.exception("vo_usb_tag_reader: the reader search failed; trying again")
                    self.stop.wait(SEARCH_INTERVAL)
        finally:
            if reader is not None:
                reader.close()
                self._post(self._connected, None)

    def _find(self):
        """The first CCID reader that opens, or None."""
        now = self.reactor.monotonic()
        devices = usb_ccid.ccid_devices(self.sysfs, self.dev_root)
        keys = set(device.key for device in devices)
        for key in [key for key in self.failures if key not in keys]:
            del self.failures[key]  # unplugged: a reader plugged in again starts afresh
        for device in devices:
            failure = self.failures.get(device.key)
            if failure is not None and now < failure[1]:
                continue
            reader = self.open_reader(device)
            try:
                reader.open()
            except Exception as exc:
                self._failed(device, exc)
                continue
            self.failures.pop(device.key, None)
            self.last_error = None
            logging.info("vo_usb_tag_reader: %s opened", device.describe())
            self._post(self._connected, device.describe())
            return reader
        return None

    def _failed(self, device, exc):
        failure = self.failures.setdefault(device.key, [0, 0.])
        failure[0] += 1
        failure[1] = self.reactor.monotonic() + min(SEARCH_INTERVAL * 2 ** failure[0], MAX_BACKOFF)
        self.last_error = "%s: %s" % (device.describe(), exc)
        if failure[0] == 1 or failure[0] % LOG_EVERY == 0:
            logging.info("vo_usb_tag_reader: can't use %s: %s; trying again", device.describe(), exc)

    def _lost(self, reader, exc):
        reader.close()
        self._post(self._connected, None)
        if getattr(exc, "gone", False):
            logging.info("vo_usb_tag_reader: %s was unplugged", reader.device.describe())
        elif isinstance(exc, usb_ccid.UsbError):
            self._failed(reader.device, exc)
        else:
            logging.exception("vo_usb_tag_reader: %s failed", reader.device.describe())
            self._failed(reader.device, exc)

    def _poll(self, reader):
        session = reader.poll()
        if session is None:
            return
        read = UsbCard(session).read_tag(box_rfid.CATALOG)
        complete = read.status == 1 and read.layout != "read_failed"
        reader.finish(session, complete)
        self._post(self._apply, read, reader.device.describe())

    # ------------------------------------------------------ Klipper's main loop
    def _connected(self, name):
        if name == self.reader_name:
            return
        if name is None:
            self.gcode.respond_info("Tag reader: %s was disconnected." % (self.reader_name,))
        else:
            self.gcode.respond_info("Tag reader: %s is ready. Hold a spool's tag to it to set the external spool."
                                    % (name,))
        self.reader_name = name

    def _printing(self):
        stats = self.printer.lookup_object("print_stats", None)
        if stats is None:
            return False
        return stats.get_status(self.reactor.monotonic()).get("state") in PRINTING

    def _apply(self, read, device):
        """A finished read of the reader's tag, on Klipper's main loop."""
        if self.printer.is_shutdown():
            return
        try:
            self._apply_read(read, device)
        except Exception:
            logging.exception("vo_usb_tag_reader: applying a read failed")

    def _apply_read(self, read, device):
        if read.status != 1 or read.layout == "read_failed":
            self.last = {"result": "incomplete"}
            self.gcode.respond_info("Tag reader: the tag left the reader before it was read. "
                                    "Hold it on the reader until it's read.")
            return
        if self._printing():
            self.last = {"result": "printing"}
            self.gcode.respond_info("Tag reader: tags are read only between prints, so the external spool is "
                                    "unchanged. Hold the tag to the reader again after the print.")
            return
        box = self.printer.lookup_object("vo_box_rfid", None)
        database = getattr(box, "database", None)
        name = filament_id = colors = profile = None
        if database is not None and read.decoded is not None:
            name, filament_id = database.match(read.decoded)
            colors = read.decoded.colors
            entry = database.entries().get(name, {}) if name else {}
            profile = {"vendor": read.decoded.brand or entry.get("filament_vendor"), "material": entry.get("type"),
                       "colors": colors, "name": read.decoded.material or name, "format": read.layout}
        elif database is not None and read.block is not None:
            block = box.named(read.block, read.name)
            filament_id, colors = box_rfid.qidi_block_filament(block)
            name = database.name_for(filament_id)
            if block[2] >> 4:
                entry = database.entries().get(name, {}) if name else {}
                profile = {"vendor": entry.get("filament_vendor"), "material": entry.get("type"), "colors": colors,
                           "name": name, "format": read.layout}
        if filament_id is None:
            self.last = {"result": "unrecognized"}
            if box is not None:
                reason = "no_database_entry" if read.decoded is not None else read.layout
                box.capture(ReportSource(device), read.ident, read.data or {}, reason)
            self.gcode.respond_info("Tag reader: the tag wasn't recognized, so the external spool keeps its "
                                    "filament." + (" A spool tag report is in Klipper's logs." if box is not None else ""))
            return
        self._save("filament_slot%d" % (SLOT,), filament_id)
        if colors:
            self._save("color_slot%d" % (SLOT,), list(colors))
        label = name or filament_id
        self.last = {"result": "applied", "filament": label, "colors": list(colors or [])}
        self.gcode.respond_info("Tag reader: the external spool is %s." % (label,))
        ident = read.ident
        self.printer.send_event(box_rfid.SLOT_READ_EVENT, SLOT, box_rfid.tag_id(ident),
                                box_rfid.uid_bytes(ident).hex().upper(), profile)

    def _save(self, variable, value):
        save_vars = self.printer.lookup_object("save_variables", None)
        if save_vars is None:
            return
        gcmd = self.gcode.create_gcode_command("SAVE_VARIABLE", "SAVE_VARIABLE",
                                               {"VARIABLE": variable, "VALUE": repr(value)})
        save_vars.cmd_SAVE_VARIABLE(gcmd)

    def get_status(self, eventtime):
        thread = self.thread
        return {"reader": self.reader_name, "last": self.last,
                "thread_alive": thread is not None and thread.is_alive(),
                "failures": sum(count for count, _ in self.failures.values()),
                "last_error": self.last_error}


def load_config(config):
    return UsbTagReader(config)
