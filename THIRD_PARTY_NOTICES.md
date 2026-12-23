# RAW decoder

AeroFrame uses rawler 0.8.0, copyright Daniel Vogelbacher, Pedro Côrte-Real and contributors, under the GNU Lesser General Public License version 2.1. The library is used without source changes.

- Upstream: https://github.com/dnglab/dnglab
- Corresponding library source: https://crates.io/api/v1/crates/rawler/0.8.0/download
- License: `licenses/rawler-LGPL-2.1.txt`

Packaged applications include the rawler source crate, its license, and AeroFrame source in `Sources/`. Extract `AeroFrame-source.tar.gz` and build using the included Cargo manifests and lockfiles. To rebuild with a modified rawler, extract `rawler-0.8.0.crate`, edit its source, and add a `[patch.crates-io]` entry pointing `rawler` to that directory in `backend/Cargo.toml`. Build the frontend with `npm ci && npm run build` in `frontend/`, then run `cargo build --release --features standalone --manifest-path backend/Cargo.toml`. Cargo resolves the remaining dependencies from the lockfile. The backend can replace the bundled `aeroframe-server` executable; an updated macOS bundle can be signed with `codesign --force --deep --sign - <app>`.

Container images include these notices, the rawler source crate, and the backend source under `/usr/share/doc/aeroframe/`. Rebuild that backend with its included manifest and lockfile to replace `/usr/local/bin/photo-viewer`.

Raw development produces an sRGB JPEG for viewing. Camera-specific picture styles, DCP/ICC profiles and the camera's own JPEG rendering are separate processing choices.
