# USB CCID contactless readers for Valve Oil, driven over Linux usbfs without
# pcscd or libusb, neither of which QIDI's images ship.
#
# Adapted from valve-tag (https://github.com/brandonblock/valve-tag,
# python/valvetag/transport/usbfs.py and readers/ccid.py, GPL-3.0), itself
# a fork of lanetag-klipper (https://github.com/DIEHARDave/lanetag-klipper,
# GPL-3.0). Only the CCID path came over: ACS ACR1552U (tested by valve-tag
# on a Max 4) and ACR122U, and other readers with PC/SC Part 3 storage-card
# commands.
#
# The reader activates a card itself. Its type comes from the PC/SC Part 3
# ATR the reader builds, and its memory is read with the pseudo-APDUs every
# PC/SC contactless reader takes: GET DATA (FF CA), READ BINARY (FF B0),
# LOAD KEY (FF 82), and GENERAL AUTHENTICATE (FF 86). An ACR122U, a PN532
# underneath, can't recover a MIFARE Classic tag halted by a wrong key that
# way, so its MIFARE reads go through the PN532 directly.
#
# Nothing here imports Klipper. vo_usb_tag_reader runs it on a thread of its
# own; each call blocks on a USB transfer of at most TIMEOUT_MS, and one
# exchange gives up on a reply after REPLY_WINDOW.
#
# This file may be distributed under the terms of the GNU GPLv3 license.
import contextlib
import ctypes
import errno
import fcntl
import os
import struct
import time

SYSFS_DEVICES = "/sys/bus/usb/devices"
TIMEOUT_MS = 3000
# One exchange waits this long past its write for the reply it wants, so a thread stopping inside the exchange is
# free within roughly two TIMEOUT_MS, inside vo_usb_tag_reader's STOP_WAIT join. A reader that answers slowly, as
# this one did while it failed to connect, answers within the window rather than past it.
REPLY_WINDOW = TIMEOUT_MS / 1000


class UsbError(IOError):
    """A USB transfer or the device failed; GONE when the device was unplugged, TIMED_OUT when an answer ran out
    of time."""

    def __init__(self, message, gone=False, timed_out=False):
        IOError.__init__(self, message)
        self.gone = gone
        self.timed_out = timed_out


# usbfs ioctls, encoded as on ARM and x86 (direction << 30 | size << 16 | 'U' << 8 | number).
def _ioc(direction, number, size):
    return (direction << 30) | (size << 16) | (ord("U") << 8) | number


class _BulkTransfer(ctypes.Structure):
    _fields_ = [("ep", ctypes.c_uint), ("len", ctypes.c_uint), ("timeout", ctypes.c_uint),
                ("data", ctypes.c_void_p)]


class _IoctlRequest(ctypes.Structure):
    _fields_ = [("ifno", ctypes.c_int), ("ioctl_code", ctypes.c_int), ("data", ctypes.c_void_p)]


USBDEVFS_BULK = _ioc(3, 2, ctypes.sizeof(_BulkTransfer))
USBDEVFS_CLAIMINTERFACE = _ioc(2, 15, 4)
USBDEVFS_RELEASEINTERFACE = _ioc(2, 16, 4)
USBDEVFS_IOCTL = _ioc(3, 18, ctypes.sizeof(_IoctlRequest))
USBDEVFS_CLEAR_HALT = _ioc(2, 21, 4)
USBDEVFS_DISCONNECT = _ioc(0, 22, 0)
# errnos a transfer to an unplugged device fails with.
GONE_ERRNOS = (errno.ENODEV, errno.ESHUTDOWN, errno.ENOENT, errno.EPROTO)


# ------------------------------------------------------------------ devices
class UsbInterface:
    def __init__(self, number, cls, endpoints, extra):
        self.number, self.cls = number, cls
        self.endpoints = endpoints  # (address, kind, max packet); bit 7 of the address set for IN
        self.extra = extra  # class descriptors after the interface's, such as CCID's (type 0x21)

    def endpoint(self, kind, is_in):
        return next(((address, packet) for address, ep_kind, packet in self.endpoints
                     if ep_kind == kind and bool(address & 0x80) == is_in), None)


class UsbDevice:
    def __init__(self, path, dev_root="/dev/bus/usb"):
        self.path = path
        self.vid = int(_read(path, "idVendor") or "0", 16)
        self.pid = int(_read(path, "idProduct") or "0", 16)
        self.name = " ".join(p for p in (_read(path, "manufacturer"), _read(path, "product")) if p)
        self.busnum = int(_read(path, "busnum") or 0)
        self.devnum = int(_read(path, "devnum") or 0)
        self.node = "%s/%03d/%03d" % (dev_root, self.busnum, self.devnum)
        self.interfaces = _interfaces(path)

    @property
    def key(self):
        """The same until the device is unplugged: a device plugged in again gets another devnum."""
        return (os.path.basename(self.path), self.busnum, self.devnum)

    def describe(self):
        return "%s (%04x:%04x)" % (self.name or "USB reader", self.vid, self.pid)


def _read(directory, name):
    try:
        with open(os.path.join(directory, name)) as handle:
            return handle.read().strip()
    except OSError:
        return ""


def _interfaces(path):
    """The first configuration's interfaces (alternate setting 0), from the raw descriptors sysfs gives."""
    try:
        with open(os.path.join(path, "descriptors"), "rb") as handle:
            raw = handle.read()
    except OSError:
        return []
    interfaces, current, pos = [], None, 0
    while pos + 2 <= len(raw):
        length, kind = raw[pos], raw[pos + 1]
        if length < 2:
            break
        desc = raw[pos:pos + length]
        if kind == 0x02 and interfaces:
            break  # a second configuration
        if kind == 0x04 and len(desc) >= 9:
            current = UsbInterface(desc[2], desc[5], [], []) if desc[3] == 0 else None
            if current is not None:
                interfaces.append(current)
        elif kind == 0x05 and len(desc) >= 7 and current is not None:
            current.endpoints.append((desc[2], ("control", "iso", "bulk", "interrupt")[desc[3] & 3],
                                      struct.unpack_from("<H", desc, 4)[0]))
        elif current is not None and kind not in (0x04, 0x05):
            current.extra.append(bytes(desc))
        pos += length
    return interfaces


CCID_CLASS = 0x0B


def ccid_devices(root=SYSFS_DEVICES, dev_root="/dev/bus/usb"):
    """The USB devices with a CCID interface, from sysfs: one directory listing and a few small reads."""
    try:
        names = sorted(os.listdir(root))
    except OSError:
        return []
    found = []
    for name in names:
        path = os.path.join(root, name)
        if ":" in name or not os.path.exists(os.path.join(path, "idVendor")):
            continue
        try:
            device = UsbDevice(path, dev_root)
        except ValueError:
            continue
        if any(i.cls == CCID_CLASS for i in device.interfaces):
            found.append(device)
    return found


class UsbHandle:
    """An open usbfs device node."""

    def __init__(self, device):
        self.device, self.fd, self.claimed = device, None, []

    def open(self):
        try:
            self.fd = os.open(self.device.node, os.O_RDWR)
        except OSError as exc:
            raise UsbError("%s: %s" % (self.device.node, exc.strerror), exc.errno == errno.ENOENT)

    def close(self):
        for number in self.claimed:
            with contextlib.suppress(OSError):
                fcntl.ioctl(self.fd, USBDEVFS_RELEASEINTERFACE, struct.pack("I", number))
        self.claimed = []
        if self.fd is not None:
            with contextlib.suppress(OSError):
                os.close(self.fd)
            self.fd = None

    def claim(self, number):
        arg = struct.pack("I", number)
        try:
            fcntl.ioctl(self.fd, USBDEVFS_CLAIMINTERFACE, arg)
        except OSError as exc:
            if exc.errno != errno.EBUSY:
                raise UsbError("claim interface %d: %s" % (number, exc.strerror), exc.errno in GONE_ERRNOS)
            # A kernel driver holds it; detach that and claim again. Another program holding it stays EBUSY.
            try:
                fcntl.ioctl(self.fd, USBDEVFS_IOCTL, _IoctlRequest(number, USBDEVFS_DISCONNECT, None))
                fcntl.ioctl(self.fd, USBDEVFS_CLAIMINTERFACE, arg)
            except OSError as exc2:
                raise UsbError("claim interface %d: %s (another program may hold the reader)"
                               % (number, exc2.strerror), exc2.errno in GONE_ERRNOS)
        self.claimed.append(number)

    def bulk_write(self, endpoint, data, timeout_ms=TIMEOUT_MS):
        buf = ctypes.create_string_buffer(bytes(data), len(data))
        return self._bulk(endpoint, buf, len(data), timeout_ms)

    def bulk_read(self, endpoint, size, timeout_ms=TIMEOUT_MS):
        buf = ctypes.create_string_buffer(size)
        return buf.raw[:self._bulk(endpoint, buf, size, timeout_ms)]

    def _bulk(self, endpoint, buf, size, timeout_ms):
        if self.fd is None:
            raise UsbError("the reader is closed")
        transfer = _BulkTransfer(endpoint, size, timeout_ms, ctypes.cast(buf, ctypes.c_void_p))
        try:
            return fcntl.ioctl(self.fd, USBDEVFS_BULK, transfer)
        except OSError as exc:
            if exc.errno == errno.EPIPE:
                with contextlib.suppress(OSError):
                    fcntl.ioctl(self.fd, USBDEVFS_CLEAR_HALT, struct.pack("I", endpoint))
            raise UsbError("endpoint 0x%02x: %s" % (endpoint, exc.strerror), exc.errno in GONE_ERRNOS,
                           exc.errno == errno.ETIMEDOUT)


# --------------------------------------------------------------------- CCID
PC_TO_RDR_ICC_POWER_ON, PC_TO_RDR_ICC_POWER_OFF = 0x62, 0x63
PC_TO_RDR_GET_SLOT_STATUS, PC_TO_RDR_ESCAPE, PC_TO_RDR_XFR_BLOCK = 0x65, 0x6B, 0x6F
ICC_ABSENT = 2
REMOVAL_MISSES = 2  # slot polls with no card before a card counts as taken away
HANDSHAKE_RETRIES = 3  # slot status rounds an open tries, jumping the bSeq past numbers the reader ignored
PCSC_RID = b"\xa0\x00\x00\x03\x06"
# PC/SC Part 3 card names: the SAK a card of that type answers with.
PCSC_CARD_SAK = {0x0001: 0x08, 0x0002: 0x18, 0x0003: 0x00, 0x0026: 0x09, 0x0036: 0x08, 0x0037: 0x18,
                 0x003A: 0x00}
# ACR122U: it beeps on detecting a card, long before a MIFARE Classic tag is read, so that beep is turned
# off and it beeps once a read ends instead: green and one beep, or red and three when the tag left early.
ACR122U = (0x072F, 0x2200)
ACR122U_DETECTION_BEEP_OFF, ACR122U_DETECTION_BEEP_ON = b"\xff\x00\x52\x00\x00", b"\xff\x00\x52\xff\x00"
ACR122U_BEEP_DONE, ACR122U_BEEP_TOO_SOON = b"\xff\x00\x40\xa0\x04\x01\x01\x01\x01", b"\xff\x00\x40\x50\x04\x01\x01\x03\x01"


def classify_atr(atr):
    """(is a contactless ISO 14443A card, its SAK) for ATR."""
    rid = atr.find(PCSC_RID)
    if rid >= 0 and len(atr) >= rid + 8:
        standard, name = atr[rid + 5], atr[rid + 6] << 8 | atr[rid + 7]
        if 0x09 <= standard <= 0x0C:
            return False, None  # ISO 15693
        return True, PCSC_CARD_SAK.get(name, 0x00)
    if len(atr) >= 4 and atr[0] == 0x3B and atr[1] & 0xF0 == 0x80 and atr[2:4] == b"\x80\x01":
        return True, 0x20  # ISO 14443-4
    return False, None


class CcidSlot:
    """One CCID slot on a claimed interface."""

    # The reader answers a bSeq it has not been sent and ignores one it has, and it holds that against the number
    # for a long while: its tracker survives usbfs closes, so a driver that starts the count over at an open, or
    # at every process, times out on frames the reader has seen before. The count is shared by every slot and
    # open and never restarts; a fresh process begins it at a random number, and open() jumps it to another block
    # of sixty-four numbers when a frame goes unanswered.
    _seq = os.urandom(1)[0]

    @classmethod
    def jump_seq(cls):
        """Move the count to another block of sixty-four numbers, past one the reader did not answer."""
        cls._seq = ((cls._seq + 64) & 0xC0) | (os.urandom(1)[0] & 0x3F)

    def __init__(self, handle, interface, slot):
        self.handle, self.slot, self.seq = handle, slot, 0
        bulk_out, bulk_in = interface.endpoint("bulk", False), interface.endpoint("bulk", True)
        if bulk_out is None or bulk_in is None:
            raise UsbError("CCID interface %d has no bulk endpoints" % (interface.number,))
        self.out_ep, self.in_ep = bulk_out[0], bulk_in[0]
        max_message = 271
        for desc in interface.extra:
            if len(desc) >= 48 and desc[1] == 0x21:
                max_message = max(64, struct.unpack_from("<I", desc, 44)[0])
        packet = bulk_in[1] or 64
        self.read_size = -(-(max_message + 10) // packet) * packet

    def transact(self, kind, data=b""):
        """(status, data) of one CCID exchange."""
        CcidSlot._seq = (CcidSlot._seq + 1) & 0xFF
        self.seq = CcidSlot._seq
        self.handle.bulk_write(self.out_ep, struct.pack("<BIBB", kind, len(data), self.slot, self.seq)
                               + b"\0\0\0" + bytes(data))
        deadline = time.monotonic() + REPLY_WINDOW
        for _ in range(64):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break  # a thread stopping inside the exchange must stay inside _stop's join
            reply = self.handle.bulk_read(self.in_ep, self.read_size, int(remaining * 1000))
            if len(reply) < 10:
                raise UsbError("short CCID reply")
            if reply[6] != self.seq or reply[7] >> 6 == 2:
                continue  # an earlier request's late reply, or a time extension
            return reply[7], reply[10:10 + struct.unpack_from("<I", reply, 1)[0]]
        raise UsbError("no CCID reply")

    def card_absent(self):
        return self.transact(PC_TO_RDR_GET_SLOT_STATUS)[0] & 0x03 == ICC_ABSENT

    def power_on(self):
        status, atr = self.transact(PC_TO_RDR_ICC_POWER_ON)
        return atr if status >> 6 == 0 else None

    def power_off(self):
        with contextlib.suppress(UsbError):
            self.transact(PC_TO_RDR_ICC_POWER_OFF)

    def apdu(self, command):
        status, data = self.transact(PC_TO_RDR_XFR_BLOCK, command)
        return data if status >> 6 == 0 else None

    def escape(self, command):
        status, data = self.transact(PC_TO_RDR_ESCAPE, command)
        return data if status >> 6 == 0 else None


def _ok(reply):
    return reply[:-2] if reply is not None and len(reply) >= 2 and reply[-2:] == b"\x90\x00" else None


class CcidSession:
    """The card a slot powered on: its UID and SAK, MIFARE Classic login and reads, and NFC Type 2 reads."""

    def __init__(self, slot, sak):
        self.slot, self.sak = slot, sak
        self.uid = _ok(slot.apdu(b"\xff\xca\x00\x00\x00")) or b""
        self.key = None  # the key in the reader's volatile slot 0
        self.type2_method = None
        self.pn532 = None

    def _read_binary(self, block, length):
        data = _ok(self.slot.apdu(bytes([0xFF, 0xB0, block >> 8, block & 0xFF, length])))
        return data[:length] if data is not None and len(data) >= length else None

    def _read16(self, page):
        return self._read_binary(page, 16)

    def _read_pages(self, page):
        data = b""
        for offset in range(4):
            chunk = self._read_binary(page + offset, 4)
            if chunk is None:
                return None
            data += chunk
        return data

    def _read_passthrough(self, page):
        reply = self._pn532_call(0x42, bytes([0x30, page]))  # InCommunicateThru: READ
        return reply[1:17] if reply is not None and len(reply) >= 17 and reply[0] == 0 else None

    def type2_read(self, page):
        """16 bytes from PAGE. The ACR122U refuses READ BINARY past an NTAG213's size, so smaller reads and
        then the PN532's READ are tried, keeping whichever worked."""
        methods = [self._read16, self._read_pages, self._read_passthrough]
        if self.type2_method in methods:
            methods.remove(self.type2_method)
            methods.insert(0, self.type2_method)
        for method in methods:
            data = method(page)
            if data is not None:
                self.type2_method = method
                return data
        return None

    def _pn532_call(self, command, params=b""):
        body = bytes([0xD4, command]) + bytes(params)
        reply = _ok(self.slot.apdu(bytes([0xFF, 0x00, 0x00, 0x00, len(body)]) + body))
        if reply is None or len(reply) < 2 or reply[0] != 0xD5 or reply[1] != command + 1:
            return None
        return reply[2:]

    def _has_pn532(self):
        if self.pn532 is None:
            version = self._pn532_call(0x02)  # GetFirmwareVersion
            self.pn532 = bool(version) and version[0] == 0x32
        return self.pn532

    def _exchange(self, data):
        reply = self._pn532_call(0x40, b"\x01" + bytes(data))  # InDataExchange, target 1
        return reply[1:] if reply and not reply[0] & 0x3F else None

    def mifare_login(self, block, key, key_b=False):
        command = 0x61 if key_b else 0x60
        if self._has_pn532():
            return self._exchange(bytes([command, block]) + key + self.uid[-4:]) is not None
        if self.key != key:
            if _ok(self.slot.apdu(b"\xff\x82\x00\x00\x06" + key)) is None:
                return False
            self.key = key
        return _ok(self.slot.apdu(bytes([0xFF, 0x86, 0x00, 0x00, 0x05, 0x01, 0x00, block, command, 0x00]))) \
            is not None

    def mifare_read(self, block):
        if self._has_pn532():
            data = self._exchange(bytes([0x30, block]))
            return data[:16] if data is not None and len(data) >= 16 else None
        return self._read_binary(block, 16)

    def reselect(self):
        """Wake the card again after a refused login; True when the same card answers."""
        self.key = None
        if self._has_pn532():
            reply = self._pn532_call(0x4A, b"\x01\x00")  # InListPassiveTarget
            return bool(reply) and reply[0] >= 1 and len(reply) >= 6 and bytes(reply[6:6 + reply[5]]) == self.uid
        self.slot.power_off()
        if self.slot.power_on() is None:
            return False
        return _ok(self.slot.apdu(b"\xff\xca\x00\x00\x00")) == self.uid


class CcidReader:
    """An opened CCID reader. poll() gives a CcidSession for a card newly on the reader, and finish() ends its
    read. Both raise UsbError when the reader fails or is unplugged."""

    def __init__(self, device, handle=None):
        self.device = device
        self.handle = handle or UsbHandle(device)
        self.slots, self.present, self.misses, self.buzzer = [], {}, {}, None

    def open(self):
        try:
            self.handle.open()
            for interface in [i for i in self.device.interfaces if i.cls == CCID_CLASS]:
                self.handle.claim(interface.number)
                max_slot = next((desc[4] for desc in interface.extra if len(desc) >= 5 and desc[1] == 0x21), 0)
                for slot in range(min(max_slot, 3) + 1):
                    self.slots.append(CcidSlot(self.handle, interface, slot))
            if not self.slots:
                raise UsbError("no CCID interface")
            for attempt in range(HANDSHAKE_RETRIES):
                try:
                    for slot in self.slots:
                        slot.card_absent()  # a slot status answer shows the reader is ours to use
                    break
                except UsbError as exc:
                    if not exc.timed_out or attempt == HANDSHAKE_RETRIES - 1:
                        raise
                    CcidSlot.jump_seq()  # the reader ignored that sequence; send one it hasn't seen
        except UsbError:
            self.close()
            raise
        if (self.device.vid, self.device.pid) == ACR122U:
            with contextlib.suppress(UsbError):
                if self.slots[0].escape(ACR122U_DETECTION_BEEP_OFF) is not None:
                    self.buzzer = self.slots[0]

    def close(self):
        if self.buzzer is not None:
            with contextlib.suppress(UsbError):
                self.buzzer.escape(ACR122U_DETECTION_BEEP_ON)
        self.handle.close()
        self.slots, self.present, self.misses, self.buzzer = [], {}, {}, None

    def poll(self):
        for slot in self.slots:
            if slot.card_absent():
                self.misses[slot.slot] = self.misses.get(slot.slot, 0) + 1
                if self.misses[slot.slot] >= REMOVAL_MISSES:
                    self.present.pop(slot.slot, None)
                continue
            self.misses[slot.slot] = 0
            if self.present.get(slot.slot):
                continue  # the card already read
            atr = slot.power_on()
            if atr is None:
                continue
            contactless, sak = classify_atr(atr)
            session = CcidSession(slot, sak) if contactless else None
            if session is None or not session.uid:
                # A contact card in a combined reader, an ISO 15693 tag, or no UID: not read.
                self.present[slot.slot] = True
                slot.power_off()
                continue
            return session
        return None

    def finish(self, session, complete):
        """End SESSION's read. A card read to the end isn't read again until it is taken away; one that left
        mid-read is read again when it comes back."""
        session.slot.power_off()
        self.present[session.slot.slot] = complete
        if self.buzzer is not None:
            with contextlib.suppress(UsbError):
                self.buzzer.escape(ACR122U_BEEP_DONE if complete else ACR122U_BEEP_TOO_SOON)
