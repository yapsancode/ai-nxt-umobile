# Seeded replay: Windows, Linux and WebAssembly

The reference is the existing seed-42 supermarket test, not a new calibration. Both forks start from 570 simulated seconds of Spot. Respond opens two more tills and eases the rush; the control does nothing. After 420 more seconds, the test measures every tick for 180 seconds.

| Target | Before: overlap steps, respond / control | Fixed: overlap steps, respond / control | Fixed final queue, respond / control |
|---|---:|---:|---:|
| Windows x86-64 MSVC | 0 / 1800 | 0 / 1800 | 20 / 94 |
| Ubuntu x86-64 GNU (WSL) | 1229 / 1800 | 0 / 1800 | 20 / 94 |
| wasm32-unknown-unknown (Node) | not measured | 0 / 1800 | 20 / 94 |

## Why the seed was not enough

On the same rustc (1.97.1) and source, at 2.4 simulated seconds agents 49 and 50 had the same input bits `c0219e5983725adc` to the exponential in neighbour repulsion. The scaled force was `3f10714a6e40e7b2` on Windows and `3f10714a6e40e7b3` on Ubuntu. Feeding the forces back into steering over thousands of ticks changed the actual queue, not just how it was counted. Before the fix, the response ended with 20 waiting on Windows and 37 on Linux.

As a control, substituting only generic `libm::exp` for the force gave 1710 response overlap steps on **both** systems: portable, but the walkway still didn't clear. `sim/src/replay_math.rs` (under `crates/`) therefore uses a portable implementation of the Windows reference kernel for this one force. Its upstream revision and license are in the file. Other host-dependent math in random sampling, geometry, turns and heat uses pinned Rust `libm`. The model, random sequence algorithm, presets, LOS and overlap definitions, and existing assertions were not retuned. Native post-response worst passage/entrance densities matched at 0.1761254641782883 / 0.07920899441028502 people/m².

## Regression checks

- `.github/workflows/ci.yml`: Windows and Ubuntu each run format, Clippy and the locked workspace tests. A separate job builds the browser engine for `wasm32-unknown-unknown`, and another type-checks the web app. The required `validate` check depends on all of them. Running the same Rust regression inside Node WebAssembly is the manual step below; it is not in CI on this branch.
- Targeted native reproduction: `cargo test --locked -p sim --lib opening_tills_in_the_supermarket`.
- WASM: install `wasm32-unknown-unknown` and `wasm-bindgen-cli` at the version in `crates/wasm/Cargo.toml`. Set `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner`, then `cargo test --locked --release --target wasm32-unknown-unknown -p sim --lib opening_tills_in_the_supermarket`.

## Cloudflare assessment

**Solo demo:** build the web WASM bindings before Vite (`npm run build:engine`, then `npm run build` in `web/`). `web/dist/` is a static site: Cloudflare can serve the files; visitors' browsers execute the simulation in a Web Worker. The release module, Node engine smoke test, Vite build, and a Chrome solo session served from the built directory were verified locally. Nothing was deployed.

**Shared live session:** the browser engine is not a Cloudflare Worker request handler. Static hosting does not move the Axum server, SQLite file, staff sessions or shared history. Keep the native backend for that mode, or separately design a Worker entry point and durable session/storage bindings. No edge-runtime CPU or concurrency claim follows from the browser tests.
