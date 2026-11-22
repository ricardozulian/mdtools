# glutin 0.32.3 (vendored, patched)

Upstream: https://github.com/rust-windowing/glutin (Apache-2.0, see LICENSE).

One change, in `src/api/wgl/config.rs` (`find_configs_arb`): the WGL
`ChoosePixelFormatARB` result count is clamped to the buffer capacity
before `Vec::set_len`. Some Windows GPU drivers return the total number
of matching pixel formats, which made the original code read past the
buffer (undefined behaviour; Rust's debug checks abort on it).

Remove this directory and the `[patch.crates-io]` entry in the workspace
`Cargo.toml` once an upstream release contains the fix.
