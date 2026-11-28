# crossterm 0.29.0 (vendored, patched)

Upstream: https://github.com/crossterm-rs/crossterm (MIT, see LICENSE).

One change, in `src/event/source/unix/mio.rs` (`UnixInternalEventSource::try_read`,
the tty read loop):

- A 0-byte read returns an `UnexpectedEof` error.
- A read error other than `WouldBlock` or `Interrupted` (for example `EIO`
  after a hangup) returns that error.

When the terminal window closes, the tty gives 0 bytes (or `EIO`) on each
read. The original loop ignored both and read again forever: the editor
used a full CPU core, never saw its event loop again, and kept its crash
recovery lock. A process gets no `SIGHUP` when a non-interactive shell
started it (for example `foot -e bash -c '...'`), so the error from the
read is the only signal.

The `docs` folder and `CHANGELOG.md` are not copied.

Remove this directory and the `[patch.crates-io]` entry in the workspace
`Cargo.toml` once an upstream release contains the fix.
