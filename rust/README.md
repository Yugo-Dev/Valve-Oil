# Valve Oil's Rust workspace

`vo-services` is the program Valve Oil's background services run from, one subcommand per service, each as its own systemd unit. The installer puts it at `/usr/local/lib/valve-oil/vo-services` (`installer/runtime/vo_services.py`). It runs all five, `vo-qidi-block`, `vo-remote-screen`, `vo-qidi-agent`, `vo-addons`, and `vo-status`, which were Python files before the OpenSpec change `vo-services-in-rust`. The `screen` subcommand is the VO screen, Valve Oil's touchscreen app (`crates/vo-screen/`), whose unit the OpenSpec change `add-vo-screen` adds. The `ssh-console` subcommand runs the shells of Valve Oil UI's SSH console (`vo-ssh-console`), which systemd starts only when a page connects. The `filaments` subcommand serves and edits Valve Oil's filament library (`vo-filaments`), and keeps the copy of it QIDI's touchscreen app and the VO screen read.

| Crate | What it is |
|---|---|
| `vo-services/` | The program. `main.rs` dispatches subcommands; each service is a module (`qidi_block.rs`, `remote_screen/`, `qidi_agent/`, `addons/`, `filaments/`, `status/`, `ssh_console/`). `websocket.rs` is the WebSocket the remote screen and the SSH console share. |
| `crates/vo-common/` | What every service shares: host paths, test-scaled waits, device ioctls, interface addresses, signals, readiness, commands, the root helper, job files, Python-style JSON. |
| `crates/vo-http/` | The HTTP server for the services that listen, and the `X-Valve-Oil` check. |
| `crates/vo-moonraker/` | Moonraker's Unix socket (JSON-RPC) and its HTTP API. |
| `crates/vo-screen/` | The VO screen, `vo-services screen` (read its `README.md`). |
| `crates/vo-klippy/` | A library Klippy loads with cffi, which decodes accelerometer data and plans the resonance test's moves off Python's thread (read its `README.md`). |

There is no async runtime. Each service is a few threads with blocking I/O, as the Python services were.

## Building and checking

- `cargo test` in `rust/` runs the unit tests with the toolchain `rust-toolchain.toml` pins. `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must be clean.
- `python3 scripts/build_vo_services.py --install` builds the printers' program in its pinned container (Docker, arm64) and copies it to `installer/system/vo_services/vo-services`. Commit that file with the source change. Without `--install` the script fails when the committed program isn't the source's build.
- The same script builds `crates/vo-klippy`, the library Valve Oil's Klipper loads with cffi, and `--install` copies it to `installer/system/klipper_tree/vo_klippy.so`, which the installer puts in the tree's `klippy/chelper/`. Klipper's Python is a glibc program, so the library builds with `-C target-feature=-crt-static` in a target directory of its own, and the build fails when it needs a shared library, exports anything but `vo_bulk_` and `vo_sweep_` functions, or leaves a symbol outside `LIBRARY_UNDEFINED` to the process that loads it. Set `VO_KLIPPY_SHA256` in `installer/runtime/klipper_tree.py` to the digest it prints, and commit both.
- `python3 scripts/rust_licenses.py` rewrites the crates' notices in `THIRD_PARTY_NOTICES.md` and `LICENSES/vo-services-crates.txt` after a dependency change.
- `python3 scripts/check_vo_services.py` is the `rust` check in `scripts/check_changed.py`: the above, plus the interface tests against a host build, spread over one worker per CPU, and the Klipper tests that cross-check a host build of `vo_klippy` against Klipper's Python (they need cffi, from `installer/tests/requirements.txt`). Its container build runs alongside and is skipped when the same source built here before (`scripts/build_vo_services.py`).
- The build container has a musl C toolchain and CMake, so a crate that builds C, such as libjpeg-turbo for `turbojpeg`, needs nothing more. A CMake build follows its crate's `opt-level`, so `Cargo.toml` gives `turbojpeg-sys` level 3 instead of the program's `s`, which would build libjpeg-turbo as `MinSizeRel`. `scripts/rust_licenses.py` takes a bundled C library's license files from `BUNDLED_LICENSES`.
- The release profile is mixed. The program builds at `opt-level = "s"`, since its size is its services' memory, and two packages build at level 3 because their inner loops run a pixel at a time at `s`: `turbojpeg-sys` (above) and `vo-screen`, whose drawing has a tap-to-panel budget. Give another package its own level only with a measurement on the printers' target, and say it in a comment above the override.
- The container reads the whole checkout, since the VO screen builds in `scripts/fonts/Montserrat-VF.ttf`, `scripts/fonts/NotoSansSC-VF.ttf`, `ui/public/favicon.svg`, and `ui/public/valve-tag-mark.svg`. The `rust` check runs when any of them changes.

## Interface tests

`installer/tests/interface/` runs a service as a process against a temporary printer and checks what it does from outside: files, commands, HTTP, sockets, readiness. `harness.implementations(service)` gives the program when `VO_SERVICES_BIN` names a host build (`rust/target/debug/vo-services`), and `for_each_implementation` makes a module's test class for it, skipped without one. The tests were written against the Python services and ran green against them before each moved.

- `Printer()`: a temporary root with fake `ip`, `systemctl`, `systemd-run`, `busctl`, `sudo`, `chpasswd`, `nice`, and `ionice` first on `PATH` and at their printer paths. `printer.calls("systemctl")` lists their calls; `printer.fake_state("ip")` and `set_fake_state` read and set what they hold (routes, unit states, `refuse`, `busctl` answers). `printer.write("/etc/hosts", text)` and `printer.path(...)` work in printer paths. `printer.set_ipv4("wlan0", "127.0.0.1")` gives an interface an address (None takes it away). `printer.add_fake("tailscale", path)` puts another fake from `fakes.py` (`addons.sh`, `tailscale`, `zerotier-one`) at a printer path, and `printer.extra_env` adds to the services' environment. `Printer(time_scale=0.05)` makes every wait a service makes of its own that much shorter (`VO_SERVICES_TEST_TIME_SCALE`), so a test of a 40 s wait takes 2 s.
- `port(7133)`: this test process's port standing for a fixed one (`FIXED_PORTS`: Moonraker's, the services', OctoEverywhere's plugin's, the camera's). The program listens and connects there instead (`VO_SERVICES_TEST_PORTS`), so the `rust` check runs tests in many processes at once. Address a service at `port(...)`, never at its fixed port.
- `FakeMoonraker(printer, objects=..., routes=..., methods=..., http=True)`: Moonraker's HTTP API on 127.0.0.1:`port(7125)` and its socket under the root. A method's answer is a value, or a function of the params that returns one or raises `RpcFailure(code, message)`; a route's is a value, a (status, value) pair, or a function of the request's body returning one. `requests` records every call, and `calls` each socket call with its time. For an agent on the socket: `notify(method, params)`, `status_update(changes)`, `request(method)` for its answer and the bytes it sent, `disconnect()`, `called(method)`, and `wait_for(method, count)`.
- `agent_printer.AgentCase`: a printer for vo-qidi-agent with QIDI's manifest, the CPU serial number, and Moonraker's answers kept in attributes a test changes (`klippy_state`, `status`, `config`, `timelapse`).
- `addons_printer.AddonsCase`: a printer for vo-addons with the bundle's `addons.sh`, and `StandIn(routes, tls=True)`, an HTTP or HTTPS server that stands in for OctoEverywhere or a Spoolman. `trust_stand_ins()` puts its test CA in the printer's trust store, and `start(resolve={"octoeverywhere.com:443": "127.0.0.1:<port>"})` leads the service's name lookups to it (`VO_SERVICES_TEST_RESOLVE`).
- `status_printer.StatusCase`: a printer for vo-status with the bundle's `bootstrap.py`, `wifi_scan.py`, `wifi_join.py`, and `wifi_power.py` as fakes (`set_fake_state("bootstrap", {"hold": True})` holds an update, check, or uninstall), `install_diagnostics()` for the repository's Diagnostics checker, the boot's ID and uptime, and the zone files. `FakeKlipper(path, status, state)` is Klipper's API socket, and `FakeMoonraker.drop` makes Moonraker close connections without answering, for the socket fallback.
- `WebSocketClient`: a browser's WebSocket client for a service's route; a subclass sets its `port`. `message()`, `json()`, `send(opcode, payload)`, and `closed()`.
- `Service(implementation, printer, *args)`: `start()`, `wait_ready()` for `READY=1`, `stop()` with SIGTERM, or `run()` for a one-shot command.

The program moves every absolute path under `VO_SERVICES_TEST_ROOT` (`vo_common::paths::host`), so it needs no change to be tested. A fake device is a regular file under the root. Its answer to an ioctl is the file beside it named `<device>.ioctl-<request as 8 hex digits>` (`vo_common::device::ioctl`), as `test_remote_screen.py` stands in a framebuffer and a touchscreen.

## Service notes

### vo-status's live accelerometer

`GET /live` (`vo-services/src/status/accel.rs`) costs nothing without a viewer. With one, it analyzes 1600 samples a second into ten spectra (three real FFTs of 2048 points each), ten traces, and two peak lists a second, shared by every viewer. Measured on a host build fed 1600 Hz datagrams for 30 s (2026-12-08, an M5 Pro):

| Viewers | Batches | Instructions a second | CPU on the host |
|---|---|---|---|
| 1 | 0.1 s | 9.1 M | 0.13% of one core |
| 1 | 0.5 s | 9.0 M | 0.13% |
| 3 | 0.1 s | 10.1 M | 0.23% |
| 3 | 0.5 s | 10.2 M | 0.20% |

About 8 M of those are the analysis, and each further viewer adds about 0.5 M. The printers' Cortex-A35 ran the VO screen's drawing at 0.7 to 1 G instructions a second, so one viewer was estimated at 1.1% of one core at 1104 MHz. On the printers it measured more. With one viewer (2026-12-08, the Max 4, Plus 5 and Smart 5 at 1104 MHz with the `performance` governor), vo-status used 3.2 to 3.6% of one core, about half of it in the kernel. musl's allocator mapped and unmapped a buffer of a few kilobytes on each allocation and free, about 24 times a second, so the stream now reuses its buffers: the datagram, the 0.1 s pieces, the spectrum's levels, the traces and each WebSocket frame. With that the Max 4 measured 2.7% of one core over 120 s and 3.2 MB resident, against 0.0% and 2.9 MB without a viewer. The `analysis_cost` test (ignored, `cargo test --release -- --ignored analysis_cost`) runs the analysis alone over 600 s of samples.

The spectrum's levels go out from 0 to 200 Hz, the range Motion draws, while the peaks and tap tests use the whole spectrum to 400 Hz. A session asks Klipper over one connection to its API socket, made again when Klipper closes it, and asks every 10 s instead of every 2 s while a print runs.

### vo-remote-screen's frames

The hello says `"rects": true`, and a page that answers `{"type": "hello", "rects": true}` gets the changed parts of the screen instead of the whole screen: a binary message of byte 1, the number of parts (at most 4), and for each its x and y (u16, big-endian), the JPEG's length (u32, big-endian) and the JPEG, placed on the upright image. Parts are whole 16-pixel blocks, so they decode as the whole screen's JPEG does but for a seam of about 2 pixels at their edges. A whole screen is a bare JPEG, as before, and goes to every page at its start, after it falls behind, and when the changed parts cover more than half the screen. Pages that don't answer, such as the Fluidd fork's card, get the whole screen every time. `src/remote_screen/testdata/rects-frame.json` is a parts frame the UI's tests read (`VO_WRITE_RECTS_FIXTURE=1 cargo test -p vo-services rects_fixture` writes it again). The screen is looked at 10 times a second for 2 s after a change or a touch, then about 3 times a second.

### vo-status's memory watcher

`vo-services/src/status/memory.rs` reads `/proc/meminfo` once a second and walks `/proc` for a baseline of each process's memory at most every 10 s while available memory moves by 8 MB or more, and once a minute while it holds steady. On the Plus 5 (2026-12-09, 1104 MHz, `performance` governor, 120 pids of which 49 have memory of their own) a read of `/proc/meminfo` cost 83 µs and of a process's `status` 101 µs, so a walk of every pid takes about 12 ms. Five baselines in six skip the pids the last full walk found without memory. Measured over 600 s idle, vo-status used 0.34 s of CPU (0.057% of one core) and 3.2 MB resident, 124 KB of it anonymous, against 0.00 s and 1.9 MB before the watcher. A snapshot of 49 processes took 17 to 27 ms with available memory under 120 MB.

## Shared APIs

### `vo_common`

- `paths::host("/etc/hosts") -> PathBuf`: a printer path, moved under the test root in the interface tests. Use it for every absolute path a service reads, writes, or runs.
- `clock::seconds(40.0) -> Duration`: a wait the service makes of its own, its intervals, retries, and settling times. The interface tests scale it. Don't use it for how long to wait for an answer.
- `net::ipv4_address("wlan0") -> io::Result<Ipv4Addr>`: an interface's address from `SIOCGIFADDR`, answered from `/sys/class/net/<interface>.ioctl-00008915` under the test root in the interface tests.
- `net::local("127.0.0.1:7133")`: a fixed local address or URL, its port moved by `VO_SERVICES_TEST_PORTS` in the interface tests. Wrap every fixed local port a service listens on or connects to.
- `net::resolve(host, port) -> io::Result<Vec<SocketAddr>>`: a name lookup as `getaddrinfo(host, port, type=SOCK_STREAM)`, answered from `VO_SERVICES_TEST_RESOLVE` in the interface tests (`name:port=address:port`, or `=wait` for one that never finishes).
- `device::ioctl(&file, path, request, &mut buffer)`: an ioctl that fills a buffer, answered from the file beside a fake device in the interface tests. `device::strerror(&error)`: an OS error's text as Python's `strerror` gave it on the printer, glibc's wording, without std's " (os error N)".
- `listen::tcp(address) -> io::Result<TcpListener>`: the listening socket systemd passed a socket-activated service (`LISTEN_PID`, `LISTEN_FDS`), else `address` bound here, as in the interface tests.
- `signals::Stop::install()`: catches SIGTERM and SIGINT. `stop.wait(duration)` sleeps until the timeout or a stop and returns whether a stop came; `stop.requested()`.
- `notify::ready()`: sends `READY=1` for a `Type=notify` unit; does nothing outside one.
- `command::run(program, args, timeout) -> io::Result<Output>`: runs to completion with output captured, killed after the timeout. `command::run_in(program, args, cwd, input, timeout)` also takes a folder and standard input, as `subprocess.run(..., cwd=..., input=...)`. `Output { status, stdout, stderr, timed_out }`. `command::run_merged` puts the error output among the rest in `stdout`, as `stderr=STDOUT` did.
- `root::AsRoot::new().cwd(dir).env(name, value).command(&argv)`: the `systemd-run --quiet --wait --pipe --collect --property=KillMode=process` command line, options in the order added. `root::refused(output)` tells a polkit refusal.
- `files::replace(path, bytes, mode)`: replaces a file so a power cut keeps the old one or the new one whole. It writes `.<name>.<pid>.tmp` beside it, flushes it, renames it into place, and flushes the folder, as `installer/runtime/fs_atomic.py` does. `files::remove(path)` removes a file and flushes its folder, and `files::sync_folder(path)` flushes the folder a file is in. Use them for every file a service replaces or removes that something reads after a restart.
- `jobs::JobFiles::new("/home/qidi/.cache/valve-oil/<service>")`: `job.json`, `job.log`, and `job.rc`. `read()`, `write(&value)` (through `files::replace`), `exit_status()`, `log_tail(n)`, and `start(&argv, cwd, rc_env, &env)`, which runs the command from a new session through `/bin/sh -c '"$@"; echo $? > "$<rc_env>"'` with its output in `job.log`. Also `alive(pid)`, `boot_id()`, `now_utc()`, `read_json(path, limit)`, `write_json`, `tail` (lines broken as Python's `splitlines` breaks them).
- `pyjson::dumps(&value)` and `dumps_compact`: JSON as Python's `json.dumps` writes it (key order kept, non-ASCII escaped, Python's separators and float forms), so answers and files keep their bytes. `dumps_compact_sorted_unicode` is `separators=(",", ":"), ensure_ascii=False, sort_keys=True`, and `dumps_indented(value, indent, sort_keys)` is `json.dumps(value, indent=..., sort_keys=...)`. `serde_json` is built with `preserve_order`; remove a key with `shift_remove` to keep the others' order.
- `pytext::strip`, `is_space`, `splitlines`, and `parse_int`: text as Python's `str.strip()`, `str.isspace()`, `str.splitlines()`, and `int()` read it.

### `vo_http`

- `Server::bind("127.0.0.1:7133")`, then `serve_replies(|request| -> Reply)` or `serve(|request| ...)` to answer or `request.upgrade(...)` yourself. Each request runs on its own thread.
- `Request`: `method()`, `path()`, `query()`, `header(name)`, `body(limit)`.
- `Reply::json(status, &value)` (with `Cache-Control: no-store`; every reply of known length sends `Content-Length`, never chunked), `Reply::error(status, message)` for `{"error": message}`, `Reply::bytes`, `Reply::stream`, `Reply::empty`, `.header(name, value)`.
- `ActionCheck { service: "status", max_body, refuse_transfer_encoding, bad_length_status }.check(&mut request)`: the POST check the Python services made, in their order, returning the JSON object or an `HttpError { status, message }`.
- `request.websocket()`: a GET handshake from the same origin answered `101` and its `websocket::Connection` returned, or the request refused with 400 (403 for another origin) and None. The connection is a `TcpStream` of the socket, so one thread reads it while another writes a `try_clone` and timeouts work.
- `websocket`: RFC 6455 for the services that serve one, `read_message`, `frame`, `accept_key`, `is_handshake`, and `same_origin`. The remote screen reads its own request heads with `Connection::read_head` and `parse_head`.

### `vo_moonraker`

- `rpc::Connection::connect(path, handler)`: a JSON-RPC connection with a reader thread. `call(method, params, timeout)`, `call_then(method, params, then)` for a caller that doesn't wait (`then` gets the result on the reader thread), `notify(method, params)`, `wait_closed()`, `close()`. A `Handler` answers Moonraker's requests (`request`, each on its own thread) and takes its notifications (`notification`). `NoHandler` makes calls only.
- `rpc::request_once(path, method, params, timeout)`: one question on a socket, as vo-status asks Klipper's.
- `http::Client::new(vo_moonraker::URL)`: `get_json(path, timeout)` and `post_json(path, body, timeout)`; a status outside 2xx is `Error::Status`, no answer `Error::Transport`, and an answer that isn't JSON `Error::Invalid`, as Python's `HTTPError`, `OSError`, and `ValueError` were told apart.

HTTPS to anything else goes through `ureq` with `rustls` and ring, trusting the printer's `/etc/ssl/certs/ca-certificates.crt` (`vo-services/src/addons/web.rs`).

## Adding a service

1. Write its interface tests in `installer/tests/interface/`.
2. Add a module to `vo-services/src/` and its subcommand to `main.rs`; run the tests green against the program.
3. Give its unit an `ExecStart` of `vo_services.command("<subcommand>")` and add the unit to `vo_services.UNITS`. A service that replaces a Python file on the printer removes it through the installer as `qidi_agent.BLOCK_PYTHON` does.
4. Rebuild with `scripts/build_vo_services.py --install` and commit the program.
