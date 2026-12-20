"""vo_usb_ccid: USB CCID tag readers over usbfs. A reader is found from sysfs, a card on it is read once until it is
taken away, and an unplugged reader fails its next transfer as gone, so vo_usb_tag_reader lets it go."""
from __future__ import annotations

import shutil
import struct
import tempfile
import unittest
from pathlib import Path

from installer.tests.klipper.test_box_rfid import Tag
from installer.tests.klipper_fakes import load_extra

usb_ccid = load_extra("usb_ccid")

ATR_NAMES = {"ntag": 0x0003, "classic": 0x0001}


def atr(card_name, standard=0x03):
    """The PC/SC Part 3 ATR a contactless reader builds for a card."""
    body = bytes([0x3B, 0x8F, 0x80, 0x01, 0x80, 0x4F, 0x0C]) + usb_ccid.PCSC_RID + bytes(
        [standard, card_name >> 8, card_name & 0xFF, 0, 0, 0, 0])
    check = 0
    for byte in body[1:]:
        check ^= byte
    return body + bytes([check])


def ccid_descriptors(max_slot=0):
    """A device descriptor and one configuration with a CCID interface: its functional descriptor and bulk
    endpoints 0x02 (out) and 0x82 (in)."""
    device = bytes([18, 1]) + bytes(16)
    config = bytes([9, 2, 0, 0, 1, 1, 0, 0x80, 50])
    interface = bytes([9, 4, 0, 0, 3, 0x0B, 0, 0, 0])
    functional = bytearray(54)
    functional[0:2] = bytes([54, 0x21])
    functional[4] = max_slot
    functional[44:48] = struct.pack("<I", 271)
    endpoints = bytes([7, 5, 0x02, 2, 64, 0, 0]) + bytes([7, 5, 0x82, 2, 64, 0, 0]) + bytes([7, 5, 0x83, 3, 8, 0, 16])
    return device + config + interface + bytes(functional) + endpoints


def add_device(root, name, vid=0x072F, pid=0x2224, devnum=5, ccid=True, product="ACR1552U"):
    path = root / name
    path.mkdir()
    (path / "idVendor").write_text("%04x\n" % vid)
    (path / "idProduct").write_text("%04x\n" % pid)
    (path / "manufacturer").write_text("ACS\n")
    (path / "product").write_text(product + "\n")
    (path / "busnum").write_text("1\n")
    (path / "devnum").write_text("%d\n" % devnum)
    descriptors = ccid_descriptors() if ccid else bytes([18, 1]) + bytes(16) + bytes([9, 2, 0, 0, 1, 1, 0, 0x80, 50]) \
        + bytes([9, 4, 0, 0, 1, 0x03, 0, 0, 0])
    (path / "descriptors").write_bytes(descriptors)
    (root / (name + ":1.0")).mkdir()  # an interface directory, which isn't a device
    return path


class FakeCcid:
    """A CCID reader's bulk endpoints, answering from a card model (test_box_rfid's Tag): PC/SC Part 3 pseudo-APDUs
    as an ACR1552U takes them. A refused MIFARE login halts the card until it is powered on again, and a card that
    leaves the field after LOST_AFTER APDUs stops answering. It answers every well-formed frame, echoing its bSeq,
    as this reader did across valve-tag's days of reads on it."""

    def __init__(self, tag=None, refuse_long_reads=False):
        self.tag, self.refuse_long_reads = tag, refuse_long_reads
        self.gone = self.busy = False
        self.powered = self.crypto = self.halted = False
        self.key, self.apdus, self.lost_after, self.reply = None, [], None, None
        self.opened = self.closed = self.writes = 0
        self.sent_seq = None  # the bSeq of the last frame the reader was sent

    # usbfs
    def open(self):
        if self.gone:
            raise usb_ccid.UsbError("no device", gone=True)
        self.opened += 1

    def close(self):
        self.closed += 1

    def claim(self, number):
        if self.busy:
            raise usb_ccid.UsbError("claim interface %d: Device or resource busy" % (number,))

    def bulk_write(self, endpoint, data, timeout_ms=1000):
        self.writes += 1
        if self.gone:
            raise usb_ccid.UsbError("endpoint 0x02: No such device", gone=True)
        kind, length, slot, seq = struct.unpack_from("<BIBB", data)
        self.sent_seq = seq
        status, payload = self.answer(kind, bytes(data[10:10 + length]))
        reply_kind = 0x81 if kind in (0x63, 0x65) else 0x80
        self.reply = struct.pack("<BIBBBBB", reply_kind, len(payload), slot, seq, status, 0, 0) + payload
        return len(data)

    def bulk_read(self, endpoint, size, timeout_ms=1000):
        if self.gone:
            raise usb_ccid.UsbError("endpoint 0x82: No such device", gone=True)
        if self.reply is None:
            raise usb_ccid.UsbTimeout("endpoint 0x82: Connection timed out")
        reply, self.reply = self.reply, None
        return reply

    # the reader
    def present(self):
        return self.tag is not None and (self.lost_after is None or len(self.apdus) < self.lost_after)

    def answer(self, kind, data):
        icc = 0 if self.present() and self.powered else 1 if self.present() else 2
        if kind == 0x65:
            return icc, b""
        if kind == 0x62:
            if not self.present():
                return 0x42, b""
            self.powered, self.crypto, self.halted, self.key = True, False, False, None
            return 0, atr(ATR_NAMES[self.tag.kind])
        if kind == 0x63:
            self.powered = False
            return 1 if self.present() else 2, b""
        if kind == 0x6B:
            return 0, b"\x90\x00"
        if kind == 0x6F:
            self.apdus.append(data)
            if not self.present() or not self.powered:
                return 0x42, b""
            return 0, self.apdu(data)
        return 0x40, b""

    def apdu(self, command):
        tag, fail = self.tag, b"\x63\x00"
        if self.halted:
            return fail
        if command[:2] == b"\xff\xca":
            return tag.uid + b"\x90\x00"
        if command[:2] == b"\xff\x82":
            self.key = command[5:11]
            return b"\x90\x00"
        if command[:2] == b"\xff\x86":
            block = command[7]
            self.crypto = tag.kind == "classic" and self.key == tag.sector_keys[block // 4]
            self.halted = not self.crypto
            return b"\x90\x00" if self.crypto else fail
        if command[:2] == b"\xff\xb0":
            block, length = command[3], command[4]
            if tag.kind == "classic":
                return bytes(tag.blocks.get(block, bytes(16)))[:length] + b"\x90\x00" if self.crypto else fail
            size = len(tag.memory)
            if block * 4 >= size or (self.refuse_long_reads and length > 4 and block >= 44):
                return fail
            return bytes(tag.memory[(block * 4 + i) % size] for i in range(length)) + b"\x90\x00"
        if command[:2] == b"\xff\x00":
            return fail  # no PN532 behind this reader
        return fail


class LateReplies(FakeCcid):
    """A reader whose replies are to some earlier request and stop arriving after two: an exchange skips them,
    and once the reader has nothing else its next read times the exchange out."""

    def __init__(self):
        super().__init__()
        self.reads = 0

    def bulk_read(self, endpoint, size, timeout_ms=1000):
        self.reads += 1
        if self.reads > 2:
            raise usb_ccid.UsbTimeout("endpoint 0x82: Connection timed out")
        return struct.pack("<BIBBBBB", 0x81, 0, 0, (self.sent_seq + 1) & 0xFF, 0, 0, 0)


class SlowReplies(FakeCcid):
    """A reader that answers only after two and a half seconds, as this reader did while it was failing to
    connect: an exchange whose window is shorter takes nothing from it, and the open fails on a reader that
    answers."""

    def __init__(self):
        super().__init__()
        self.clock = [100.]
        self.ready_at = 0.

    def bulk_write(self, endpoint, data, timeout_ms=1000):
        self.ready_at = self.clock[0] + 2.5  # the answer takes 2.5 s to arrive
        return super().bulk_write(endpoint, data, timeout_ms)

    def bulk_read(self, endpoint, size, timeout_ms=1000):
        self.clock[0] += timeout_ms / 1000.  # a read with nothing to take yet blocks its whole timeout
        if self.clock[0] < self.ready_at:
            raise usb_ccid.UsbTimeout("endpoint 0x82: Connection timed out")
        reply, self.reply = self.reply, None
        return reply


class Wedged(FakeCcid):
    """The reader as it answered while wedged on 2026-12-18, measured live on the printer: every frame got one
    instant canned reply, ten all-zero bytes (bMessageType 0x00, bSeq 0x00), whatever was sent and whatever
    sequence it carried, and a read with no reply pending timed out. No sequence scheme matches a canned bSeq of
    zero, so no host-side retry connects to this reader."""

    def bulk_write(self, endpoint, data, timeout_ms=1000):
        self.writes += 1
        self.reply = bytes(10)
        return len(data)

    def bulk_read(self, endpoint, size, timeout_ms=1000):
        reply, self.reply = self.reply, None
        if reply is None:
            raise usb_ccid.UsbTimeout("endpoint 0x82: Connection timed out")
        return reply


class WrongKind(FakeCcid):
    """A reader that answers a slot status with a DataBlock frame, as the wedged reader's echo answered a request
    it was never sent: a frame that carries our bSeq but is not of the kind the request's answer takes must never
    be acted on, since the sequence alone matched an all-zero frame in under a millisecond."""

    def __init__(self):
        super().__init__()
        self.reads = 0

    def bulk_write(self, endpoint, data, timeout_ms=1000):
        self.writes += 1
        kind, length, slot, seq = struct.unpack_from("<BIBB", data)
        self.sent_seq = seq
        status, payload = self.answer(kind, bytes(data[10:10 + length]))
        self.reply = struct.pack("<BIBBBBB", 0x80, len(payload), slot, seq, status, 0, 0) + payload
        return len(data)

    def bulk_read(self, endpoint, size, timeout_ms=1000):
        self.reads += 1
        if self.reads > 2:
            raise usb_ccid.UsbTimeout("endpoint 0x82: Connection timed out")
        return self.reply


class SysfsTest(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix="usb-ccid-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)

    def test_only_ccid_devices_are_readers(self):
        """The reader is found without configuration: any USB device with a CCID interface, and nothing else, such
        as a Klipper MCU or a keyboard, is opened."""
        add_device(self.root, "1-1", devnum=5)
        add_device(self.root, "1-2", vid=0x1D50, pid=0x614E, devnum=6, ccid=False)
        found = usb_ccid.ccid_devices(str(self.root), "/dev/bus/usb")
        self.assertEqual([device.key for device in found], [("1-1", 1, 5)])
        self.assertEqual(found[0].node, "/dev/bus/usb/001/005")
        self.assertEqual(found[0].describe(), "ACS ACR1552U (072f:2224)")
        self.assertEqual(usb_ccid.ccid_devices(str(self.root / "missing")), [])


class ReaderTest(unittest.TestCase):
    def setUp(self):
        root = Path(tempfile.mkdtemp(prefix="usb-ccid-"))
        self.addCleanup(shutil.rmtree, root, ignore_errors=True)
        add_device(root, "1-1")
        self.device = usb_ccid.ccid_devices(str(root))[0]

    def reader(self, fake):
        reader = usb_ccid.CcidReader(self.device, fake)
        reader.open()
        return reader

    def test_a_card_is_read_once_until_it_is_taken_away(self):
        """A tag left on the reader would otherwise set the external spool again every poll."""
        fake = FakeCcid(Tag("ntag", bytes(range(64))))
        reader = self.reader(fake)
        session = reader.poll()
        self.assertEqual((session.uid, session.sak), (fake.tag.uid, 0x00))
        self.assertEqual(session.type2_read(4), bytes(range(16, 32)))
        reader.finish(session, True)
        self.assertIsNone(reader.poll())
        tag, fake.tag = fake.tag, None
        self.assertIsNone(reader.poll())
        self.assertIsNone(reader.poll())  # two polls without it: taken away
        fake.tag = tag
        self.assertIsNotNone(reader.poll())

    def test_a_card_that_left_mid_read_is_read_again(self):
        fake = FakeCcid(Tag("ntag", bytes(64)))
        reader = self.reader(fake)
        reader.finish(reader.poll(), False)
        self.assertIsNotNone(reader.poll())

    def test_every_open_probes_at_sequence_one(self):
        """An open, a reopen, a Klipper restart, and a second process must all work the same, and none can know
        where some shared count stands: each open starts the sequence over at one and climbs from there, as
        valve-tag's driver did across days of reads on this reader."""
        fake = FakeCcid(Tag("ntag", bytes(range(64))))
        probes = []
        for _ in range(3):
            reader = usb_ccid.CcidReader(self.device, fake)
            reader.open()
            probes.append(fake.sent_seq)  # the open's probe is the only frame sent so far
            reader.close()
        self.assertEqual(probes, [1, 1, 1])

    def test_a_wedged_reader_fails_one_open_on_one_probe(self):
        """The wedged reader answers nothing that matches what it was sent, so the open must fail on its first
        probe and tear the handle down, leaving retries to the search: probing again on the same open cannot
        connect to a canned reply, and it only stretches every failed open."""
        fake = Wedged()
        with self.assertRaises(usb_ccid.UsbError) as raised:
            usb_ccid.CcidReader(self.device, fake).open()
        self.assertIsInstance(raised.exception, usb_ccid.UsbTimeout)
        self.assertEqual(fake.writes, 1)
        self.assertEqual(fake.closed, 1)

    def test_a_frame_answering_another_request_is_not_taken_for_ours(self):
        """The sequence alone is not proof that a frame is a reply: the same bSeq rode on the wedged reader's
        canned answer to a request nobody sent, so a reply must be of the kind the request's answer takes before
        it is acted on."""
        fake = WrongKind()
        slot = usb_ccid.CcidSlot(fake, self.device.interfaces[0], 0)
        with self.assertRaises(usb_ccid.UsbTimeout):
            slot.transact(usb_ccid.PC_TO_RDR_GET_SLOT_STATUS)
        self.assertEqual(fake.reads, 3)  # both wrong-kind frames were skipped before the silence

    def test_a_reader_that_never_stops_sending_other_frames_fails_the_exchange(self):
        """A frame comes back at every read but none is the reply: the exchange gives up instead of spinning on the
        thread, where it would also outlast Klipper's stop."""
        fake = WrongKind()
        fake.bulk_read = lambda endpoint, size, timeout_ms=1000: fake.reply
        slot = usb_ccid.CcidSlot(fake, self.device.interfaces[0], 0)
        with self.assertRaises(usb_ccid.UsbError):
            slot.transact(usb_ccid.PC_TO_RDR_GET_SLOT_STATUS)

    def test_a_gone_reader_is_not_retried_inside_the_open(self):
        """A reader that answers nothing because it is gone fails the open at once, so the search sees the unplug
        instead of grinding through handshake retries."""
        fake = FakeCcid()
        real_open = fake.open

        def gone_after_open():
            real_open()
            fake.gone = True  # the reader vanishes between the open and the first frame
        fake.open = gone_after_open
        with self.assertRaises(usb_ccid.UsbError) as raised:
            usb_ccid.CcidReader(self.device, fake).open()
        self.assertTrue(raised.exception.gone)
        self.assertEqual(fake.writes, 1)

    def test_a_transact_skips_late_replies_and_fails_when_the_reader_goes_silent(self):
        """A reply to an earlier, timed-out request arrives late; the exchange skips it, and once the reader has
        nothing more to send the exchange fails, which hands the thread back to its stop join."""
        fake = LateReplies()
        slot = usb_ccid.CcidSlot(fake, self.device.interfaces[0], 0)
        with self.assertRaises(usb_ccid.UsbTimeout):
            slot.transact(usb_ccid.PC_TO_RDR_GET_SLOT_STATUS)
        self.assertEqual(fake.reads, 3)  # both late replies were skipped before the silence

    def test_a_reply_that_takes_two_and_a_half_seconds_is_still_taken(self):
        """This reader answered slowly on the day it failed to connect, and valve-tag's reads waited three seconds
        for each reply on the same reader: a reply that arrives past the old one-second window must be waited for,
        or the open fails on a reader that would work."""
        fake = SlowReplies()
        slot = usb_ccid.CcidSlot(fake, self.device.interfaces[0], 0)
        _, status, _, data = slot.transact(usb_ccid.PC_TO_RDR_GET_SLOT_STATUS)
        self.assertEqual(status & 0x03, usb_ccid.ICC_ABSENT)
        self.assertEqual(data, b"")

    def test_mifare_logins_reselect_after_a_wrong_key(self):
        """A refused login halts a MIFARE Classic tag, so the next key is tried on a card powered on again."""
        key = bytes.fromhex("d3f7d3f7d3f7")
        fake = FakeCcid(Tag("classic", key=key, block4=b"\x0b\x01\x01".ljust(16, b"\0")))
        session = self.reader(fake).poll()
        self.assertEqual(session.sak, 0x08)
        self.assertFalse(session.mifare_login(4, b"\xff" * 6))
        self.assertIsNone(session.mifare_read(4))
        self.assertTrue(session.reselect())
        self.assertTrue(session.mifare_login(4, key))
        self.assertEqual(session.mifare_read(4)[:3], b"\x0b\x01\x01")

    def test_readers_that_refuse_long_reads_fall_back_to_page_reads(self):
        """An ACR122U refuses 16-byte READ BINARY past an NTAG213's size; OpenSpool records run past it."""
        memory = bytes(i & 0xFF for i in range(540))
        session = self.reader(FakeCcid(Tag("ntag", memory), refuse_long_reads=True)).poll()
        self.assertEqual(session.type2_read(48), memory[192:208])
        self.assertEqual(session.type2_read(4), memory[16:32])

    def test_an_unplugged_reader_fails_as_gone(self):
        """vo_usb_tag_reader lets an unplugged reader go at once rather than retrying it."""
        fake = FakeCcid()
        reader = self.reader(fake)
        fake.gone = True
        with self.assertRaises(usb_ccid.UsbError) as raised:
            reader.poll()
        self.assertTrue(raised.exception.gone)
        reader.close()
        self.assertEqual(fake.closed, 1)

    def test_a_reader_another_program_holds_fails_to_open(self):
        fake = FakeCcid()
        fake.busy = True
        with self.assertRaises(usb_ccid.UsbError) as raised:
            self.reader(fake)
        self.assertFalse(raised.exception.gone)
        self.assertEqual(fake.closed, 1)

    def test_other_cards_are_left_alone(self):
        """An ISO 15693 tag, which the Box can't read either, isn't read."""
        self.assertEqual(usb_ccid.classify_atr(atr(0x0003)), (True, 0x00))
        self.assertEqual(usb_ccid.classify_atr(atr(0x0001)), (True, 0x08))
        self.assertEqual(usb_ccid.classify_atr(atr(0x0000, standard=0x0B)), (False, None))
        self.assertEqual(usb_ccid.classify_atr(b"\x3b\x00"), (False, None))


if __name__ == "__main__":
    unittest.main()
