from __future__ import annotations

import asyncio
import importlib.util
import json
import sys
import types
import unittest

from installer.runtime import moonraker_spoolman
from installer.tests.helpers import FIXTURES_ROOT, temp_path

STOCK = (FIXTURES_ROOT / "moonraker_spoolman.py").read_text()
UID, TAG = "60F20C3B", "1a2b3c4d"
MODULE = "moonraker.components.spoolman"


class Response:
    def __init__(self, status_code=200, body=None):
        self.status_code, self.body = status_code, body

    def has_error(self):
        return self.status_code >= 400

    def json(self):
        return self.body


class HttpClient:
    def __init__(self, response):
        self.response, self.urls = response, []

    async def get(self, url, headers=None, **kwargs):
        self.urls.append(url)
        if isinstance(self.response, Exception):
            raise self.response
        return self.response


class KlippyApis:
    def __init__(self):
        self.gcode = []

    async def run_gcode(self, script, default=None):
        self.gcode.append(script)


class Server:
    """What Moonraker's Spoolman component looks up and registers at load."""

    def __init__(self, loop, response):
        self.loop, self.remote_methods, self.events, self.notifications = loop, {}, [], []
        self.http_client, self.klippy_apis = HttpClient(response), KlippyApis()

    def get_app_args(self):
        return {"instance_uuid": "printer"}

    def get_event_loop(self):
        return types.SimpleNamespace(register_timer=lambda callback: None, create_task=self.loop.create_task)

    def lookup_component(self, name):
        if name == "http_client":
            return self.http_client
        if name == "klippy_apis":
            return self.klippy_apis
        return types.SimpleNamespace(register_auxiliary_field=lambda field: None, register_feed=lambda name: None)

    def register_remote_method(self, name, callback):
        self.remote_methods[name] = callback

    def register_notification(self, event, notify_name=None):
        self.notifications.append((event, f"notify_{notify_name or event.split(':')[-1]}"))

    def send_event(self, name, payload):
        self.events.append((name, payload))

    def register_event_handler(self, *args):
        pass

    def register_endpoint(self, *args):
        pass


def load(text):
    """The patched component, imported with stand-ins for the Moonraker and Tornado modules it imports."""
    common = types.ModuleType("moonraker.common")
    common.RequestType = types.SimpleNamespace(GET=1, POST=2)
    common.HistoryFieldData = lambda *args, **kwargs: types.SimpleNamespace(tracker=None)
    utils = types.ModuleType("moonraker.utils")
    utils.json_wrapper = types.ModuleType("moonraker.utils.json_wrapper")
    setattr(utils.json_wrapper, "loads", json.loads)
    tornado = types.ModuleType("tornado")
    tornado.version_info = (6, 3, 3)
    tornado.websocket = types.ModuleType("tornado.websocket")
    packages = {"moonraker": types.ModuleType("moonraker"), "moonraker.components": types.ModuleType("moonraker.components")}
    for package in packages.values():
        package.__path__ = []
    modules = {**packages, "moonraker.common": common, "moonraker.utils": utils,
               "moonraker.utils.json_wrapper": utils.json_wrapper, "tornado": tornado,
               "tornado.websocket": tornado.websocket}
    saved = {name: sys.modules.get(name) for name in (*modules, MODULE)}
    sys.modules.update(modules)
    try:
        path = temp_path("vo-moonraker-spoolman-") / "spoolman.py"
        path.write_text(text)
        spec = importlib.util.spec_from_file_location(MODULE, path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
    finally:
        for name, previous in saved.items():
            if previous is None:
                sys.modules.pop(name, None)
            else:
                sys.modules[name] = previous
    return module


class MoonrakerSpoolmanTests(unittest.TestCase):
    component = load(moonraker_spoolman.patch_spoolman(STOCK))

    def test_upstream_spool_change_reaches_moonraker_clients(self):
        async def run():
            server = Server(asyncio.get_running_loop(), None)
            config = types.SimpleNamespace(get_server=lambda: server, get=lambda name: "https://spoolman.example",
                                           getint=lambda name, default=None, minval=None: default)
            manager = self.component.SpoolManager(config)
            self.assertIn(("vo_spoolman:spool_changed", "notify_vo_spoolman_changed"), server.notifications)
            change = {"resource": "spool", "type": "updated", "payload": {"id": 7, "remaining_weight": 490}}
            manager._decode_message(json.dumps(change))
            filament = {"resource": "filament", "type": "updated", "payload": {"id": 2}}
            manager._decode_message(json.dumps(filament))
            manager._decode_message(json.dumps({"resource": "setting", "type": "updated", "payload": {"id": 1}}))
            self.assertEqual(server.events, [("vo_spoolman:spool_changed", change)])
            deleted = []
            manager.spool_id = 7
            manager.pending_reports[7] = 15
            manager.set_active_spool = deleted.append
            removed = {"resource": "spool", "type": "deleted", "payload": {"id": 7}}
            manager._decode_message(json.dumps(removed))
            self.assertEqual(deleted, [None])
            self.assertNotIn(7, manager.pending_reports)
            self.assertEqual(server.events[-1], ("vo_spoolman:spool_changed", removed))
            status = await manager._handle_status_request(None)
            self.assertIs(status["vo_spool_changes"], True)
        asyncio.run(run())

    def find(self, response=None, connected=True, **params):
        """Klipper's vo_spoolman_find_tag call for one read; the Spoolman URLs asked and the G-code answered."""
        async def run():
            server = Server(asyncio.get_running_loop(), response)
            config = types.SimpleNamespace(get_server=lambda: server, get=lambda name: "http://spoolman.local:7912",
                                           getint=lambda name, default=None, minval=None: default)
            manager = self.component.SpoolManager(config)
            manager.ws_connected = connected
            server.remote_methods["vo_spoolman_find_tag"](**{"slot": 5, "tag": TAG, "uid": UID, **params})
            while manager._vo_slot_tasks:
                await asyncio.sleep(0)
            return server.http_client.urls, server.klippy_apis.gcode
        return asyncio.run(run())

    def test_a_tag_linked_in_spoolman_gives_the_slot_its_spool(self):
        """Issue 679: Spoolman 0.27 links tags to spools by UID, and Valve Oil now asks it about each tag the Box
        reads."""
        spool = {"id": 146, "tags": [{"uid": UID, "format": "ntag"}]}
        urls, gcode = self.find(Response(body=[spool]))
        self.assertEqual(urls, ["http://spoolman.local:7912/api/v1/spool?tag=" + UID])
        self.assertEqual(gcode, ["_VO_SPOOLMAN_TAG SLOT=5 TAG=%s SPOOL=146" % TAG])

    def test_without_a_spool_from_spoolman_the_read_stands(self):
        """Every way of not getting a spool is answered with SPOOL=0, so the read's message isn't held back. A Spoolman
        before 0.27 ignores the tag filter and lists every spool, none of which may be taken for the tag's. A miss on
        the tag filter asks for the plain spool list, where card_uids spools are found."""
        for response, connected in ((Response(body=[{"id": 3}, {"id": 4, "tags": []}]), True),
                                    (Response(body=[]), True), (Response(500, {"message": "error"}), True),
                                    (OSError("unreachable"), True), (Response(body=[]), False)):
            with self.subTest(response=response, connected=connected):
                urls, gcode = self.find(response, connected)
                self.assertEqual(len(urls), (1 if isinstance(response, Exception) else 2) * int(connected))
                self.assertEqual(gcode, ["_VO_SPOOLMAN_TAG SLOT=5 TAG=%s SPOOL=0" % TAG])

    def test_a_card_uids_spool_is_found_without_a_tag_link(self):
        """Tools that provision OpenSpool tags record the UID in the spool's card_uids extra instead of linking a
        Spoolman tag; the lookup finds the spool there too."""
        spools = [{"id": 3}, {"id": 15, "extra": {"card_uids": "\"%s,04463391E52A81\"" % UID}}]
        urls, gcode = self.find(Response(body=spools))
        self.assertEqual(urls, ["http://spoolman.local:7912/api/v1/spool?tag=" + UID,
                                "http://spoolman.local:7912/api/v1/spool"])
        self.assertEqual(gcode, ["_VO_SPOOLMAN_TAG SLOT=5 TAG=%s SPOOL=15" % TAG])

    def test_only_a_slot_tag_and_uid_as_klipper_sends_them_reach_spoolman_and_klipper(self):
        for params in ({"uid": "60F20C3B&limit=1"}, {"uid": "60f20c3b"}, {"tag": "1A2B3C4D SPOOL=9"}, {"slot": 17},
                       {"slot": True}):
            with self.subTest(params=params):
                self.assertEqual(self.find(Response(body=[]), **params), ([], []))

    def test_earlier_releases_patch_gains_the_lookup_and_others_are_left_alone(self):
        patched = moonraker_spoolman.patch_spoolman(STOCK)
        self.assertEqual(moonraker_spoolman.patch_spoolman(patched), patched)
        earlier = STOCK
        for stock, change in moonraker_spoolman.EARLIER_BLOCKS:
            earlier = earlier.replace("\n".join(stock) + "\n", "\n".join(change) + "\n", 1)
        self.assertNotIn("vo_spoolman_find_tag", earlier)
        self.assertEqual(moonraker_spoolman.patch_spoolman(earlier), patched)
        previous = STOCK
        for stock, change in moonraker_spoolman.PREVIOUS_BLOCKS:
            previous = previous.replace("\n".join(stock) + "\n", "\n".join(change) + "\n", 1)
        self.assertEqual(moonraker_spoolman.patch_spoolman(previous), patched)
        before_scans = STOCK
        for stock, change in moonraker_spoolman.BLOCKS:
            before_scans = before_scans.replace("\n".join(stock) + "\n", "\n".join(change) + "\n", 1)
        self.assertEqual(moonraker_spoolman.patch_spoolman(before_scans), patched)
        with self.assertRaises(moonraker_spoolman.MoonrakerSpoolmanError):
            moonraker_spoolman.patch_spoolman(patched.replace("_vo_scan", "_custom_scan", 1))
        crlf = STOCK.replace("\n", "\r\n")
        self.assertEqual(moonraker_spoolman.patch_spoolman(crlf), patched.replace("\n", "\r\n"))
        partial = STOCK.replace("\n".join(moonraker_spoolman.PING_STOCK), "\n".join(moonraker_spoolman.PING_PATCHED))
        with self.assertRaises(moonraker_spoolman.MoonrakerSpoolmanError):
            moonraker_spoolman.patch_spoolman(partial)

    def test_an_install_written_by_a_recent_release_upgrades_to_this_generation(self):
        """Release 26.12.17.2 wrote a lookup without card_uids, and releases back to 26.12.14.1 wrote one that
        also refused slot 16; the lookup region each release installs, carried verbatim from its shipped file
        over the stock source with the earlier patches applied, is recognized and upgraded, not refused."""
        installed = STOCK
        for stock_lines, change in (moonraker_spoolman.EARLIER_BLOCKS
                                    + ((moonraker_spoolman.REMOTE_STOCK, moonraker_spoolman.SCAN_REMOTE),)):
            installed = installed.replace("\n".join(stock_lines) + "\n", "\n".join(change) + "\n", 1)
        for fixture in ("moonraker_spoolman_26_12_17_2_lookup", "moonraker_spoolman_pre_26_12_17_2_lookup"):
            with self.subTest(fixture=fixture):
                as_installed = installed.replace(
                    "\n".join(moonraker_spoolman.FIND_STOCK) + "\n",
                    (FIXTURES_ROOT / (fixture + ".py")).read_text()
                    + "\n".join(moonraker_spoolman.FIND_STOCK) + "\n", 1)
                patched = moonraker_spoolman.patch_spoolman(as_installed)
                self.assertIn("_vo_extra", patched)
                self.assertIn("0 <= slot <= 16", patched)
                load(patched)  # the upgraded file compiles and imports


class RegistrationTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.server = Server(asyncio.get_running_loop(), None)
        self.read = "a" * 16
        self.current = self.read
        self.profile = {"vendor": "Elegoo", "name": "Elegoo PLA", "material": "PLA",
                        "colors": ["12AB34"], "format": "qidi"}
        self.pending = {}
        self.calls = []
        setattr(self.server.klippy_apis, "query_objects", self.query)
        setattr(self.server.http_client, "request", self.request)
        self.responses = []
        self.match: dict[str, object] = {"matched_spool_id": None, "matched_filament_id": None}
        self.spool = {"id": 71, "archived": False, "tags": []}
        self.linked = dict(self.spool, tags=[{"uid": UID}], used_weight=226)
        self.restart()

    def restart(self):
        config = types.SimpleNamespace(get_server=lambda: self.server, get=lambda name: "https://spoolman.example",
                                       getint=lambda name, default=None, minval=None: default)
        self.manager = MoonrakerSpoolmanTests.component.SpoolManager(config)
        self.manager.ws_connected = True
        self.manager.database = self

    async def query(self, objects, default):
        return {"vo_spoolman": {"tag_reads": {"slot%d" % slot: self.current for slot in (0, 1, 2, 3, 16)}}}

    async def get_item(self, namespace, key, default):
        return self.pending.get(key, default)

    async def insert_item(self, namespace, key, value):
        self.pending[key] = value

    async def delete_item(self, namespace, key):
        del self.pending[key]

    async def request(self, method, url, body, **kwargs):
        path = url.split("/v1/")[1]
        self.calls.append((method, path, body))
        if path == "tag/scan":
            return Response(body=dict(self.match, uid=body["uid"], reader_id=body["reader_id"]))
        reply = self.responses.pop(0)
        return reply if isinstance(reply, Response) else Response(body=reply)

    async def ask(self, slot=0, **options):
        params = dict(slot=slot, tag=TAG, uid=UID, profile=self.profile, request=self.read, weight=750)
        self.server.remote_methods["vo_spoolman_find_tag"](**dict(params, **options))
        await asyncio.gather(*self.manager._vo_slot_tasks)
        return self.server.klippy_apis.gcode[-1]

    async def test_one_reader_per_pair_and_only_the_unlinked_spool_is_created(self):
        self.responses = [[], {"id": 3}, {"id": 5}, [], [], self.spool, self.spool, {"uid": UID}, self.linked]
        self.assertIn("SPOOL=71", await self.ask())
        self.assertEqual(self.pending, {})
        self.assertEqual(self.calls[3][2]["color_hex"], "12AB34")
        self.assertEqual(self.calls[6], ("POST", "spool", {"filament_id": 5, "initial_weight": 750}))
        self.assertEqual(self.calls[8], ("POST", "spool/71/tag", {"uid": UID, "format": "qidi"}))
        self.match.update(matched_spool_id=71, spool=self.linked)
        for slot in (1, 2):
            self.assertIn("SPOOL=71", await self.ask(slot))
        self.assertEqual(len(self.calls), 12)
        first, second, third = [body["reader_id"] for _, path, body in self.calls if path == "tag/scan"]
        self.assertEqual(first, second)
        self.assertNotEqual(first, third)

    async def test_the_external_spools_usb_reader_scans_as_its_own_reader(self):
        """A tag the USB reader applies to the external spool reaches Spoolman as the external spool's, not a Box's."""
        self.match.update(matched_spool_id=71, spool=self.linked)
        self.assertIn("SLOT=16 TAG=%s SPOOL=71" % TAG, await self.ask(16))
        self.assertIn("SPOOL=71", await self.ask(0))
        usb, box = [body for _, path, body in self.calls if path == "tag/scan"]
        self.assertEqual(usb["name"], "External spool")
        self.assertTrue(usb["reader_id"].endswith("-usb"))
        self.assertNotEqual(usb["reader_id"], box["reader_id"])

    async def test_only_a_known_weight_allows_creation(self):
        vendor = {"id": 3, "name": "ELEGOO"}
        filament = {"id": 5, "name": "PLA", "material": "PLA", "vendor": vendor, "diameter": 1.75, "color_hex": "12ab34"}
        for catalog in [[], [dict(filament, weight=None)], [filament]]:
            self.responses = [[vendor], catalog]
            self.assertIn("SPOOL=0", await self.ask(weight=0))
            self.assertEqual(self.pending, {})
            self.assertEqual([p for m, p, _ in self.calls if m == "POST"], ["tag/scan"])
            self.calls.clear()
        filament["weight"] = 850
        self.responses = [[vendor], [filament], [], [], self.spool, self.spool, {"uid": UID}, self.linked]
        self.assertIn("SPOOL=71", await self.ask(weight=0))
        self.assertIn(("POST", "spool", {"filament_id": 5, "initial_weight": 850}), self.calls)

    async def test_scans_name_the_tag_formats_spoolman_knows(self):
        for layout, sent in (("openspool", "openspool"), ("tigertag", "tigertag"), ("something_else", None)):
            await self.ask(weight=None, profile=dict(self.profile, format=layout))
            self.assertEqual([body for _, path, body in self.calls if path == "tag/scan"][-1].get("format"), sent)

    async def test_no_inventory_changes_without_a_current_unlinked_label_and_permission(self):
        await self.ask(weight=None)
        await self.ask(profile=None)
        self.match.update(matched_filament_id=17)
        await self.ask()
        self.match.update(matched_filament_id=None, matched_spool_id=71, spool=dict(self.linked, archived=True))
        self.assertIn("SPOOL=0", await self.ask())
        self.current = None
        self.assertIn("SPOOL=0", await self.ask())
        self.assertEqual([p for _, p, _ in self.calls], ["tag/scan"] * 4)

    async def test_a_card_uids_spool_binds_on_a_read_with_no_registration(self):
        """A card_uids spool binds from the plain spool list with nothing created, whether or not registration
        would run."""
        self.server.http_client.response = Response(body=[{"id": 15, "extra": {"card_uids": '"%s"' % UID}}])
        self.assertIn("SPOOL=15", await self.ask(weight=None))
        self.assertEqual(self.pending, {})
        self.assertIn("SPOOL=15", await self.ask())

    async def test_another_reader_links_the_tag_while_the_catalog_is_loading(self):
        self.responses = [[], {"id": 3}, {"id": 5}, [self.linked]]
        self.assertIn("SPOOL=71", await self.ask())
        self.assertFalse(any(path == "spool" for _, path, _ in self.calls))
        self.assertEqual(self.pending, {})

    async def test_restart_after_link_failure_reuses_the_spool(self):
        self.responses = [[], {"id": 3}, {"id": 5}, [], [], self.spool, self.spool, Response(409)]
        self.assertIn("SPOOL=0", await self.ask())
        self.restart()
        self.responses = [self.spool, {"uid": UID}, self.linked]
        self.assertIn("SPOOL=71", await self.ask())
        self.assertEqual([p for _, p, _ in self.calls].count("spool"), 1)

    async def test_lost_create_reply_requires_a_manual_choice(self):
        self.responses = [[], {"id": 3}, {"id": 5}, [], [], Response(503)]
        self.assertIn("CHECK=1", await self.ask())
        self.restart()
        self.assertIn("CHECK=1", await self.ask())
        self.assertEqual(len(self.calls), 8)
        self.responses = [[], [], self.spool, {"uid": UID}, self.linked]
        self.assertIn("SPOOL=71", await self.ask(report=False, weight=None, link=71))
        self.assertEqual(self.pending, {})


if __name__ == "__main__":
    unittest.main()
