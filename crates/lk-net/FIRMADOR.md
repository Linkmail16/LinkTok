# `firmador.wasm`

TikTok only answers requests that carry the signatures its website makes. This module works them out. It comes precompiled and its source is not in this repository; everything else in LinkTok is.

- It is a WebAssembly module, the same one for every system, run inside the app by [wasmi](https://github.com/wasmi-labs/wasmi).
- It imports nothing: it gets the request and returns the signature. It can't read files or connect to the internet. To check it, `wasm-tools print firmador.wasm | grep import` prints nothing.
- [`src/sign.rs`](src/sign.rs) is how the app calls it, and `cargo test -p lk-net` checks its answers against `tests/firmas.json`.

## License

Copyright (c) 2026 Linkmail. You may copy and share `firmador.wasm`, unmodified, as part of LinkTok or of programs based on it. It comes with no warranty.

Additional permission under section 7 of the GNU GPL version 3: you may combine LinkTok, or a program based on it, with `firmador.wasm` and distribute the result, without having to provide the source of that module.
