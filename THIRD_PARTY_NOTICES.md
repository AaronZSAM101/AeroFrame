# RAW decoder

AeroFrame uses rawler 0.8.0, copyright Daniel Vogelbacher, Pedro Côrte-Real and contributors, under the GNU Lesser General Public License version 2.1. The library is used without source changes.

- Upstream: https://github.com/dnglab/dnglab
- Corresponding library source: https://crates.io/api/v1/crates/rawler/0.8.0/download
- License: `licenses/rawler-LGPL-2.1.txt`

Download `AeroFrame-Sources.zip` from the [same release](https://github.com/AaronZSAM101/AeroFrame/releases) as the binary. Its `Sources/` directory contains the rawler source crate, license texts, and AeroFrame source. The About dialog also provides the license texts and links to the project. Extract `AeroFrame-source.tar.gz` and build using the included Cargo manifests and lockfiles. To rebuild with a modified rawler, extract `rawler-0.8.0.crate`, edit its source, and add a `[patch.crates-io]` entry pointing `rawler` to that directory in `backend/Cargo.toml`. Build the frontend with `npm ci && npm run build` in `frontend/`, then run `cargo build --release --features standalone --manifest-path backend/Cargo.toml`. Cargo resolves the remaining dependencies from the lockfile. The standalone executable can run directly. For a desktop build, run `python ops/prepare-desktop-sidecar.py --skip-frontend`, `npm --prefix desktop ci`, then `npm --prefix desktop run build -- --no-bundle --target <host-triple>` on Linux or Windows. This embeds the rebuilt server. The host triple is listed by `rustc -vV`. On macOS omit `--no-bundle` and sign the resulting app with `codesign --force --deep --sign - <app>`. Install DMG build dependencies with `python3 -m pip install -r ops/requirements-dmg.txt`.

Container images include these notices, the rawler source crate, and the backend source under `/usr/share/doc/aeroframe/`. Rebuild that backend with its included manifest and lockfile to replace `/usr/local/bin/photo-viewer`.

Raw development produces an sRGB JPEG for viewing. Camera-specific picture styles, DCP/ICC profiles and the camera's own JPEG rendering are separate processing choices.
