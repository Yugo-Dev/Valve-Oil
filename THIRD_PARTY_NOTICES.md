# Third-Party Notices

Except for the third-party material identified below, repository-authored content is licensed under the GNU General Public License version 3 only (`GPL-3.0-only`) in [`LICENSE`](LICENSE).

`installer/system/qidiclient-static-gifs.tar.gz` was authored by the project maintainer and is covered by the repository license.

## GPL-3.0-only components

The full GPLv3 text is available in [`LICENSE`](LICENSE) and [`LICENSES/GPL-3.0-only.txt`](LICENSES/GPL-3.0-only.txt).

### Klipper

- Source: <https://github.com/Klipper3d/klipper>
- License: GPL-3.0-only
- Paths:
  - `installer/klipper/qidi/homing.py`
  - `installer/klipper/qidi/homing-sync-reset.py`
  - `installer/tests/fixtures/source-patches/01.01.06.04/homing-sync-reset.py`
  - `installer/klipper/extras/resonance_sweep.py` (adapted portions)
  - `installer/system/klipper_chelper/*.so`
  - `chelper/*.patch`
  - `klipper/` (upstream Klipper v0.14.0 with QIDI's Klipper changes and Valve Oil's port)

The installer payloads are modified QIDI/Klipper homing sources. `homing.py` was modified for QIDI Max 4 homing behavior and timing on 2026-07-26. `homing-sync-reset.py` carries the same modifications against the alternate QIDI source variant dated 2026-07-28. Copyright and licensing notices in those files remain in effect.

`installer/system/klipper_chelper/qidi_c_helper.so` is Klipper's C helper library built unmodified from commit `ca815f52c8420225f93f90698768a5c4714654a9`, byte for byte the library QIDI ships. `installer/system/klipper_chelper/c_helper.so` is the same code built with the patches in [`chelper/`](chelper/), backports of later upstream Klipper commits. [`scripts/build_klipper_chelper.py`](scripts/build_klipper_chelper.py) and [`chelper/README.md`](chelper/README.md) hold the steps that rebuild both.

`klipper/` is upstream Klipper v0.14.0 (commit `c9559fa04`) with QIDI's GPL-3.0 Klipper sources for the Max 4 (01.01.07.01), Plus 5 and Smart 5 (01.01.02.01) merged in and modified for Valve Oil from 2026-11-22; [`klipper/README.md`](klipper/README.md) describes the changes. Copyright and licensing notices in its files remain in effect, and `klipper/COPYING` is Klipper's license text.

`resonance_sweep.py` adapts the sweeping resonance test from Klipper's `klippy/extras/resonance_tester.py` (Copyright (C) 2020-2024 Dmitry Butyugin) and the junction calculation from `klippy/toolhead.py` (Copyright (C) 2016-2024 Kevin O'Connor) on 2026-11-07, as credited in its header.

### Fluidd base configuration

- Source: <https://github.com/fluidd-core/fluidd-config>
- License: GPL-3.0-only
- Path: `config/fluidd.cfg`

### QIDI Fluidd box filament source

- Upstream: <https://github.com/fluidd-core/fluidd>
- License: GPL-3.0-only
- Path: `installer/tests/fixtures/fluidd_box_variables.js`

The fixture contains the unmodified minified `getVariables` getter, printer-store mutations, and QIDI Box card picker accessors extracted from the QIDI Max 4 firmware `01.01.07.01` Fluidd `v1.30.5` bundle `/home/qidi/fluidd/assets/index-DlFvHGAh.js`. Fluidd is distributed under GNU GPLv3.

### QIDI Moonraker metadata storage

- Upstream: <https://github.com/Arksine/moonraker>
- License: GPL-3.0-only
- Path: `installer/tests/fixtures/moonraker_metadata_storage.py`

The fixture contains the unmodified `MetadataStorage` class and metascan handler extracted from QIDI Max 4 Moonraker source captured on 2026-09-15. The enclosing module credits Copyright (C) 2020 Eric Callahan and distribution under GNU GPLv3. The fixture retains that attribution without the contact address; imports and service dependencies are supplied by the test harness.

### Moonraker MQTT component

- Upstream: <https://github.com/Arksine/moonraker>
- License: GPL-3.0-only
- Path: `installer/system/vo_moonraker_mqtt.py`

The file is Moonraker `v0.9.3`'s `moonraker/components/mqtt.py`, Copyright (C) 2021 Eric Callahan, distributed under GNU GPLv3, with the contact address left out of its copyright line. Valve Oil changed it on 2026-11-22: a header says where it comes from, and its `load_component` at the end loads a stand-in that connects nowhere when `moonraker.conf` has no `[mqtt]` section.

### Shake&Tune

- Source: <https://github.com/Frix-x/klippain-shaketune> (main `354ee4b`, with fixes from open pull requests and forks)
- License: GPL-3.0
- Paths:
  - `installer/klipper/extras/shaketune.py`
  - `rust/vo-services/src/shaketune/`

Copyright (C) 2024 Félix Boisselier (Frix_x), distributed under GNU GPLv3. Valve Oil ported Shake&Tune's measurement commands to a Klipper module that streams accelerometer samples to a file, and its analysis to Rust, starting 2026-12-06. Each file's header says which upstream files it comes from and what changed.

### klipper-phase-correction

- Source: <https://github.com/tetsu97/klipper-phase-correction> (`f1fda5617af3b0f7cf6e26de6681c8fa03c2d6b7`, plugin 0.14.0)
- License: GPL-3.0
- Paths:
  - `klipper/klippy/chelper/phase_shift.c`
  - `installer/klipper/extras/phase_correction.py`
  - `rust/vo-services/src/phase_correction/`
  - `ui/src/components/tune/phase-math.ts`

Copyright (C) tetsu97, distributed under GNU GPLv3. Its correction model and calibration follow Prusa Research's Buddy firmware (<https://github.com/prusa3d/Prusa-Firmware-Buddy>, GPL-3.0). Valve Oil ported its step-timing correction to a filter in Valve Oil's Klipper step generator, its measurement commands to a Klipper module that streams accelerometer samples to a file, and its analysis to Rust, starting 2026-12-08. Each file's header says which upstream files it comes from and what changed.

### chopper-autotune

- Source: <https://github.com/anton-vinogradov/chopper-autotune> (`b569440cba6c5b975436d9fe27467b4ab4621a7b`, v0.3.0)
- License: MIT
- Paths:
  - `rust/vo-services/src/chopper_tuning/`
  - `scripts/chopper_tuning_reference.py`

Its license file names no copyright holder. The project is Anton Vinogradov's. Valve Oil ported its chopper register search, scoring and verification to Rust, run by a Klipper module that makes the strokes and streams accelerometer samples to a file, starting 2026-12-18. Each ported file's header says which upstream files it comes from and what changed. The MIT license's text:

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

### WobbleScope

- Source: <https://github.com/mjonuschat/wobblescope> (v0.4.5, commit `eef4b20`)
- License: GPL-3.0-or-later, used here under GPL-3.0
- Paths:
  - `rust/vo-services/src/shaketune/`
  - `scripts/shaketune_reference.py`

WobbleScope is a port of Shake&Tune by Morton Jonuschat (mjonuschat). Its repository carries no copyright line of its own, and its `LICENSE` and `Cargo.toml` give GPL-3.0-or-later. Valve Oil ported its corrections to Shake&Tune's analysis into the Rust analysis and the reference script on 2026-12-08, as `rust/vo-services/src/shaketune/README.md` lists. Each module's header names the WobbleScope files it ports from.

### Valve Tag

- Source: <https://github.com/brandonblock/valve-tag> (main `c9630d1`), a fork of lanetag-klipper (<https://github.com/DIEHARDave/lanetag-klipper>, v0.12.1)
- License: GPL-3.0
- Paths:
  - `installer/klipper/extras/usb_ccid.py`
  - `ui/public/valve-tag-mark.svg`

Valve Tag by brandonblock reads spool tags on a USB NFC reader for the external spool, and builds on lanetag-klipper by DIEHARDave. Valve Oil adapted its USB smart card (CCID) reader code to a Klipper module on 2026-12-17, with brandonblock's agreement, and shows Valve Tag's mark beside the reader in Valve Oil UI and on the VO screen. The module's header says which upstream files it comes from.

### Moonraker Timelapse

- Source: <https://github.com/mainsail-crew/moonraker-timelapse>
- License: GPL-3.0-only
- Paths:
  - `config/timelapse.cfg`
  - `installer/stock/qidi-max4-defaults/firmwares/*/config/timelapse.cfg`
  - `installer/tests/fixtures/runtime/base/config/timelapse.cfg`

### Klipper Macros

- Source: <https://github.com/jschuh/klipper-macros>
- License: GPL-3.0-only
- Roots:
  - `config/klipper-macros-qd/`
  - `installer/stock/qidi-max4-defaults/firmwares/*/config/klipper-macros-qd/`
  - `installer/tests/fixtures/runtime/base/config/klipper-macros-qd/`
- Applicable filenames where present:
  - `bed_mesh.cfg`
  - `beep.cfg`
  - `fans.cfg`
  - `filament.cfg`
  - `globals.cfg`
  - `heaters.cfg`
  - `idle.cfg`
  - `kinematics.cfg`
  - `park.cfg`
  - `pause_resume_cancel.cfg`
  - `start_end.cfg`
  - `state.cfg`
  - `status_events.cfg`
  - `velocity.cfg`

These files contain QIDI and project modifications to upstream macro material. Embedded copyright and licensing notices remain in effect. QIDI-specific files not listed above remain covered by the QIDI stock-material section.

### Klipper Adaptive Meshing and Purging

- Source: <https://github.com/kyleisah/Klipper-Adaptive-Meshing-Purging>
- License: GPL-3.0-only
- Paths:
  - `config/KAMP/`
  - `installer/stock/qidi-max4-defaults/firmwares/*/config/KAMP/`

### crowsnest configuration

- Source: <https://github.com/mainsail-crew/crowsnest>
- License: GPL-3.0-only
- Paths:
  - `config/crowsnest.conf`
  - `installer/stock/qidi-max4-defaults/firmwares/*/config/crowsnest.conf`

## GPL-2.0-only components

The full GPLv2 text is available in [`LICENSES/GPL-2.0-only.txt`](LICENSES/GPL-2.0-only.txt).

### Linux kernel modules

- Source: <https://github.com/armbian/linux-rockchip> commit `709c51c64e1652d4f8c87b1815db86f56d188268`
- License: GPL-2.0-only
- Paths:
  - `installer/system/zram/*.ko`
  - `installer/system/tun/tun.ko`

The `lz4_compress`, `lz4_decompress`, `lz4`, `zsmalloc`, `zram`, and `tun` modules are built unmodified from that source for QIDI's Max 4 kernel. [`scripts/build_kernel_modules.py`](scripts/build_kernel_modules.py) and [`kernel/`](kernel/) hold the configuration and steps that rebuild them.

## Vendored Python dependencies

Vendored dependency versions and artifact hashes are recorded in `installer/runtime/vendor/DEPENDENCIES.yaml`. The corresponding source is under `installer/runtime/vendor/`.

| Component | Version | License | License text |
|---|---:|---|---|
| PyYAML | 6.0.2 | MIT | [`LICENSES/PyYAML-MIT.txt`](LICENSES/PyYAML-MIT.txt) |
| Rich | 13.9.4 | MIT | [`LICENSES/Rich-MIT.txt`](LICENSES/Rich-MIT.txt) |
| typing_extensions | 4.12.2 | PSF-2.0 | [`LICENSES/typing_extensions-PSF-2.0.txt`](LICENSES/typing_extensions-PSF-2.0.txt) |

`installer/runtime/vendor/rich/_spinners.py` includes cli-spinners material under the MIT license.

## Rust crates in vo-services

`installer/system/vo_services/vo-services`, the program Valve Oil's services run from, is built from [`rust/`](rust/) by [`scripts/build_vo_services.py`](scripts/build_vo_services.py), with the crates below linked into it unmodified. Their license texts, as each crate ships them, are in [`LICENSES/vo-services-crates.txt`](LICENSES/vo-services-crates.txt). `libsqlite3-sys` includes SQLite, which is in the public domain. `turbojpeg-sys` includes libjpeg-turbo, built from its source and linked in, under the IJG License and the Modified (3-clause) BSD License, whose texts are in the same file. This software is based in part on the work of the Independent JPEG Group.

<!-- rust-crates:begin (scripts/rust_licenses.py writes this section) -->
| Crate | Version | License | Source |
|---|---|---|---|
| ab_glyph_rasterizer | 0.1.10 | Apache-2.0 | <https://github.com/alexheretic/ab-glyph> |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | <https://github.com/oyvindln/adler2> |
| arrayref | 0.3.9 | BSD-2-Clause | <https://github.com/droundy/arrayref> |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | <https://github.com/bluss/arrayvec> |
| ascii | 1.1.0 | Apache-2.0 OR MIT | <https://github.com/tomprogrammer/rust-ascii> |
| base64 | 0.22.1 | MIT OR Apache-2.0 | <https://github.com/marshallpierce/rust-base64> |
| base64 | 0.23.1 | MIT OR Apache-2.0 | <https://github.com/marshallpierce/rust-base64> |
| bitflags | 1.3.2 | MIT/Apache-2.0 | <https://github.com/bitflags/bitflags> |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | <https://github.com/bitflags/bitflags> |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | <https://github.com/Lokathor/bytemuck> |
| bytes | 1.12.2 | MIT | <https://github.com/tokio-rs/bytes> |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | <https://github.com/rust-lang/cfg-if> |
| chunked_transfer | 1.5.0 | MIT OR Apache-2.0 | <https://github.com/frewsxcv/rust-chunked-transfer> |
| core_maths | 0.1.1 | MIT | <https://github.com/robertbastian/core_maths> |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | <https://github.com/srijs/rust-crc32fast> |
| data-url | 0.3.2 | MIT OR Apache-2.0 | <https://github.com/servo/rust-url> |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | <https://github.com/indexmap-rs/equivalent> |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 | <https://github.com/sfackler/rust-fallible-iterator> |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 | <https://github.com/sfackler/fallible-streaming-iterator> |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | <https://github.com/image-rs/fdeflate> |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | <https://github.com/rust-lang/flate2-rs> |
| float-cmp | 0.9.0 | MIT | <https://github.com/mikedilger/float-cmp> |
| foldhash | 0.2.0 | Zlib | <https://github.com/orlp/foldhash> |
| gcd | 2.3.0 | MIT/Apache-2.0 | <https://github.com/frewsxcv/rust-gcd> |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | <https://github.com/rust-random/getrandom> |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | <https://github.com/rust-lang/hashbrown> |
| hashlink | 0.12.2 | MIT OR Apache-2.0 | <https://github.com/djc/hashlink> |
| http | 1.6.0 | MIT OR Apache-2.0 | <https://github.com/hyperium/http> |
| httparse | 1.10.1 | MIT OR Apache-2.0 | <https://github.com/seanmonstar/httparse> |
| httpdate | 1.0.3 | MIT OR Apache-2.0 | <https://github.com/pyfisch/httpdate> |
| imagesize | 0.13.0 | MIT | <https://github.com/Roughsketch/imagesize> |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | <https://github.com/indexmap-rs/indexmap> |
| itoa | 1.0.19 | MIT OR Apache-2.0 | <https://github.com/dtolnay/itoa> |
| kurbo | 0.11.3 | Apache-2.0 OR MIT | <https://github.com/linebender/kurbo> |
| libc | 0.2.191 | MIT OR Apache-2.0 | <https://github.com/rust-lang/libc> |
| libm | 0.2.16 | MIT | <https://github.com/rust-lang/compiler-builtins> |
| libsqlite3-sys | 0.40.0 | MIT | <https://github.com/rusqlite/rusqlite> |
| log | 0.4.35 | MIT OR Apache-2.0 | <https://github.com/rust-lang/log> |
| memchr | 2.8.4 | Unlicense OR MIT | <https://github.com/BurntSushi/memchr> |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | <https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide> |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | <https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide> |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | <https://github.com/rust-num/num-complex> |
| num-integer | 0.1.47 | MIT OR Apache-2.0 | <https://github.com/rust-num/num-integer> |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | <https://github.com/rust-num/num-traits> |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | <https://github.com/matklad/once_cell> |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | <https://github.com/servo/rust-url/> |
| pico-args | 0.5.0 | MIT | <https://github.com/RazrFalcon/pico-args> |
| png | 0.17.16 | MIT OR Apache-2.0 | <https://github.com/image-rs/image-png> |
| primal-check | 0.3.4 | MIT OR Apache-2.0 | <https://github.com/huonw/primal> |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | <https://github.com/dtolnay/proc-macro2> |
| quote | 1.0.47 | MIT OR Apache-2.0 | <https://github.com/dtolnay/quote> |
| resvg | 0.45.1 | Apache-2.0 OR MIT | <https://github.com/linebender/resvg> |
| rgb | 0.8.53 | MIT | <https://github.com/kornelski/rust-rgb> |
| ring | 0.17.14 | Apache-2.0 AND ISC | <https://github.com/briansmith/ring> |
| roxmltree | 0.20.0 | MIT OR Apache-2.0 | <https://github.com/RazrFalcon/roxmltree> |
| rusqlite | 0.43.0 | MIT | <https://github.com/rusqlite/rusqlite> |
| rustfft | 6.4.1 | MIT OR Apache-2.0 | <https://github.com/ejmahler/RustFFT> |
| rustls | 0.23.48 | Apache-2.0 OR ISC OR MIT | <https://github.com/rustls/rustls> |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 | <https://github.com/rustls/pki-types> |
| rustls-webpki | 0.103.17 | ISC | <https://github.com/rustls/webpki> |
| rustybuzz | 0.20.1 | MIT | <https://github.com/harfbuzz/rustybuzz> |
| serde | 1.0.229 | MIT OR Apache-2.0 | <https://github.com/serde-rs/serde> |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | <https://github.com/serde-rs/serde> |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | <https://github.com/serde-rs/json> |
| sha1_smol | 1.0.1 | BSD-3-Clause | <https://github.com/mitsuhiko/sha1-smol> |
| simd-adler32 | 0.3.10 | MIT | <https://github.com/mcountryman/simd-adler32> |
| simplecss | 0.2.2 | Apache-2.0 OR MIT | <https://github.com/linebender/simplecss> |
| siphasher | 1.0.4 | MIT OR Apache-2.0 | <https://github.com/jedisct1/rust-siphash> |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | <https://github.com/smallvec/smallvec> |
| strength_reduce | 0.2.4 | MIT OR Apache-2.0 | <http://github.com/ejmahler/strength_reduce> |
| strict-num | 0.1.1 | MIT | <https://github.com/RazrFalcon/strict-num> |
| subtle | 2.6.1 | BSD-3-Clause | <https://github.com/dalek-cryptography/subtle> |
| svgtypes | 0.15.3 | Apache-2.0 OR MIT | <https://github.com/linebender/svgtypes> |
| syn | 2.0.119 | MIT OR Apache-2.0 | <https://github.com/dtolnay/syn> |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | <https://github.com/dtolnay/thiserror> |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | <https://github.com/dtolnay/thiserror> |
| tiny-skia | 0.11.4 | BSD-3-Clause | <https://github.com/RazrFalcon/tiny-skia> |
| tiny-skia-path | 0.11.4 | BSD-3-Clause | <https://github.com/RazrFalcon/tiny-skia/tree/master/path> |
| tiny_http | 0.12.0 | MIT OR Apache-2.0 | <https://github.com/tiny-http/tiny-http> |
| transpose | 0.2.3 | MIT OR Apache-2.0 | <https://github.com/ejmahler/transpose> |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | <https://github.com/harfbuzz/ttf-parser> |
| turbojpeg | 1.5.1 | Unlicense OR MIT | <https://github.com/honzasp/rust-turbojpeg> |
| turbojpeg-sys | 1.2.0 | Unlicense OR MIT | <https://github.com/honzasp/rust-turbojpeg/turbojpeg-sys> |
| unicode-bidi-mirroring | 0.4.0 | MIT/Apache-2.0 | <https://github.com/RazrFalcon/unicode-bidi-mirroring> |
| unicode-ccc | 0.4.0 | MIT/Apache-2.0 | <https://github.com/RazrFalcon/unicode-ccc> |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | <https://github.com/dtolnay/unicode-ident> |
| unicode-properties | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 | <https://github.com/unicode-rs/unicode-properties> |
| unicode-script | 0.5.9 | MIT OR Apache-2.0 | <https://github.com/unicode-rs/unicode-script> |
| untrusted | 0.9.0 | ISC | <https://github.com/briansmith/untrusted> |
| ureq | 3.6.0 | MIT OR Apache-2.0 | <https://github.com/algesten/ureq> |
| ureq-proto | 0.7.2 | MIT OR Apache-2.0 | <https://github.com/algesten/ureq-proto> |
| usvg | 0.45.1 | Apache-2.0 OR MIT | <https://github.com/linebender/resvg> |
| utf8-zero | 0.8.1 | MIT OR Apache-2.0 | <https://github.com/algesten/utf8-zero> |
| xmlwriter | 0.1.0 | MIT | <https://github.com/RazrFalcon/xmlwriter> |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | <https://github.com/RustCrypto/utils> |
| zmij | 1.0.23 | MIT | <https://github.com/dtolnay/zmij> |
<!-- rust-crates:end -->

## Add-on files in release bundles

Release bundles carry unmodified copies of the add-on files pinned under `addons:` in [`installer/package.yaml`](installer/package.yaml). The bundle builder downloads them; they are not part of this repository.

- OctoEverywhere: the release source archive from <https://github.com/QuinnDamerell/OctoPrint-OctoEverywhere>, licensed under the GNU Affero General Public License version 3. The archive includes its `LICENSE`.
- Obico (moonraker-obico): the release source archive from <https://github.com/TheSpaghettiDetective/moonraker-obico>, licensed under the GNU Affero General Public License version 3. The archive includes its `LICENSE` and the prebuilt Janus WebRTC server it ships. On the printer, Valve Oil adds its own launcher, `installer/system/vo_obico.py`, beside the unmodified source.
- Python source archives from PyPI, which the printer builds into packages: each carries its own license.
- Python wheels from PyPI, including pip: each wheel carries its own license in its `.dist-info` directory.

Tailscale is not carried in release bundles. When the operator installs the Tailscale add-on, the printer downloads Tailscale's own unmodified build for arm64 from <https://pkgs.tailscale.com>, pinned by sha256 under `addons:`. Tailscale is licensed under the BSD 3-Clause License; its source is at <https://github.com/tailscale/tailscale>.

ZeroTier is not carried in release bundles either. When the operator installs the ZeroTier add-on, the printer downloads ZeroTier's own unmodified Debian 11 package for arm64 from <https://download.zerotier.com>, pinned by sha256 under `addons:`, and keeps only its `zerotier-one` program. ZeroTier's agent is licensed under the Mozilla Public License 2.0, and the other components in ZeroTier's build under the ZeroTier Source-Available License for Non-Commercial Use; its source and both licences are at <https://github.com/zerotier/ZeroTierOne>.

## Montserrat

- Source: <https://github.com/google/fonts/tree/main/ofl/montserrat> (`Montserrat[wght].ttf` at commit `76fca9fd0bb4ea46583f92e978660f3984ab9442`, font version 9.000), from <https://github.com/JulietaUla/Montserrat>
- Copyright 2024 The Montserrat.Git Project Authors
- License: SIL Open Font License 1.1
- License text: [`LICENSES/Montserrat-OFL-1.1.txt`](LICENSES/Montserrat-OFL-1.1.txt), also beside the font as `scripts/fonts/OFL.txt`
- Paths:
  - `scripts/fonts/Montserrat-VF.ttf` (unmodified, renamed; used to build, not shipped)
  - `installer/system/touchscreen/touch-ui.bin`, `installer/system/touchscreen/installing.png`, and `installer/system/touchscreen/updating.png`, which carry glyphs that [`scripts/render_touchscreen_images.py`](scripts/render_touchscreen_images.py) rasterizes from it
  - `installer/system/vo_services/vo-services`, whose VO screen carries the font unmodified and draws text from it

## Noto Sans SC

- Source: <https://github.com/google/fonts/tree/main/ofl/notosanssc> (`NotoSansSC[wght].ttf` at commit `2894aab31764f10f29c421bdfd2340d3b382d384`, font version 2.004)
- Copyright 2014-2021 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'
- License: SIL Open Font License 1.1
- License text: [`LICENSES/NotoSansSC-OFL-1.1.txt`](LICENSES/NotoSansSC-OFL-1.1.txt), also beside the subset as `scripts/fonts/OFL-NotoSansSC.txt`
- Paths:
  - `scripts/fonts/NotoSansSC-VF.ttf`, a subset made with fontTools 4.61.1 `pyftsubset` and its default options, variable `wght` kept, to build, not shipped on its own. It holds GB2312's symbols (rows 1 to 9) and level 1 hanzi (rows 16 to 55), U+3000 to U+303F, U+FF00 to U+FFEF, and every other CJK character in `rust/crates/vo-screen/src/`. Montserrat draws the Latin text.
  - `installer/system/vo_services/vo-services`, whose VO screen carries the subset and draws Chinese text from it

## M PLUS 1

- Source: <https://github.com/google/fonts/tree/main/ofl/mplus1> (`MPLUS1[wght].ttf` at commit `badb95c58fccad31fa1c5c29c5dcbced87d695ec`), from <https://github.com/coz-m/MPLUS_FONTS>
- Copyright 2021 The M+ FONTS Project Authors (https://github.com/coz-m/MPLUS_FONTS)
- License: SIL Open Font License 1.1
- License text: [`LICENSES/MPLUS1-OFL-1.1.txt`](LICENSES/MPLUS1-OFL-1.1.txt), also beside the subset as `scripts/fonts/OFL-MPLUS1.txt`
- Paths:
  - `scripts/fonts/MPLUS1-VF.ttf`, a subset made with fontTools 4.61.1 `pyftsubset` and its default options, variable `wght` kept, to build, not shipped on its own. It holds U+3000 to U+30FF, U+FF00 to U+FFEF, and every other CJK character in `rust/crates/vo-screen/src/` that M PLUS 1 has.
  - `installer/system/vo_services/vo-services`, whose VO screen carries the subset and draws Japanese text from it while the screen is in Japanese

## VO screen

- Source: [`rust/crates/vo-screen/`](rust/crates/vo-screen/), built into `installer/system/vo_services/vo-services` (see "Rust crates in vo-services" above for the crates it links)
- It carries Montserrat (above), Noto Sans SC (above), M PLUS 1 (above), and the path data of the lucide icons in [`rust/crates/vo-screen/src/gfx/icons.rs`](rust/crates/vo-screen/src/gfx/icons.rs), from lucide-react 1.71.0 under the ISC license (some icons MIT, from Feather), with the license text in [`LICENSES/lucide-ISC.txt`](LICENSES/lucide-ISC.txt).

## Valve Oil UI

`ui/` is repository-authored and covered by the repository license, except as follows.

- `ui/src/qidi/` and `ui/src/workers/` port logic from this project's Fluidd fork, <https://github.com/thelegendtubaguy/fluidd> (GPL-3.0-only), as credited in each file's header: the QIDI Box, printer warnings, Valve Oil status and add-ons, bed soak, and the G-code preview parser.
- `ui/src/styles.css` keeps component styles adapted from Beautiful UI, <https://github.com/slev12397/beautiful-ui>, Copyright (c) 2026 Shane Levine, under the MIT License, with Valve Oil's own colors. The full text is in [`LICENSES/Beautiful-UI-MIT.txt`](LICENSES/Beautiful-UI-MIT.txt).
- The build bundles npm packages, chiefly React and React DOM (MIT), lucide-react (ISC), CodeMirror (MIT), xterm.js with its fit, search, and web-links addons (`@xterm/*`, MIT), and the Montserrat typeface from `@fontsource-variable/montserrat` (SIL Open Font License 1.1). Their versions are pinned in `ui/package-lock.json`, and each build writes their license texts to `licenses.md`, which the installer ships with the build.

## OpenSpec-generated workflow files

- Source: <https://github.com/Fission-AI/OpenSpec>
- License: MIT
- License text: [`LICENSES/OpenSpec-MIT.txt`](LICENSES/OpenSpec-MIT.txt)
- Paths:
  - `.agents/skills/.openspec-target`
  - `.agents/skills/openspec/`
  - `.agents/skills/openspec-*/SKILL.md`

## Additional project license

`.agents/skills/qidi-firmware-release-update/SKILL.md` is licensed under the MIT License declared in that file. The full text is available in [`LICENSES/QIDI-firmware-release-update-MIT.txt`](LICENSES/QIDI-firmware-release-update-MIT.txt).

## QIDI stock material

The following paths contain QIDI firmware configuration material:

- `config/`, excluding project-authored additions and the separately identified third-party components above.
- `installer/stock/qidi-max4-defaults/firmwares/*/config/`, excluding the separately identified third-party components above.

Snapshot source: <https://github.com/thelegendtubaguy/Qidi-Max4-Defaults>

No standalone license for the remaining QIDI-authored configuration material was found in the source snapshots. The repository license does not replace or override any QIDI rights in that material. Embedded copyright and license notices remain in effect.
