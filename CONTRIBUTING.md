# Contributing to ripseek

Thanks for helping improve ripseek. Bug reports, documentation, tests, and code
contributions are welcome.

## Building from source

Install a recent stable Rust toolchain (Rust 2021 edition) and a native C
compiler. Tree-sitter grammar crates compile native components, so a C compiler
must be available on `PATH`.

- **Windows:** Install Visual Studio C++ Build Tools with the **Desktop
  development with C++** workload. The MSVC linker and C compiler are required.
- **macOS:** Install the Xcode Command Line Tools with `xcode-select --install`.
- **Linux:** Install `gcc` or `clang` and the platform's standard build tools
  (for example, `build-essential` on Debian or Ubuntu).

Clone the repository, then build and run the CLI:

```sh
cargo build --release
```

On Windows, run `.\target\release\ripseek.exe --help`; on macOS and Linux, run
`./target/release/ripseek --help`.

## Checks before opening a pull request

Run all of these from the repository root:

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo bench --no-run
python scripts/version.py check
```

Please include relevant tests with behavior changes and explain user-visible
changes in your pull request.

## Project invariants

These constraints preserve ripseek's security and offline-first design:

- The application is **100% offline**: do not add network or HTTP crates or
  network APIs.
- Do not add a `build.rs`.
- Keep `tokio` usage inside `src/mcp/`.
- Keep `Command::new` usage limited to `src/tools/err.rs`,
  `src/tools/git.rs`, and `src/tools/hooks.rs`.
- Keep `unsafe` usage within the reviewed allowlist: `MmapOptions::new().map`
  in `src/search/searcher.rs`, `src/tools/read.rs`, and `src/index/store.rs`,
  reviewed `rkyv::access_unchecked` in `src/index/store.rs`, and the
  `OUTLINE_PATTERN` regex literal in `src/search/matcher.rs`. Do not introduce
  other unsafe blocks or expand these exceptions without discussion.

## Commit messages

Use Conventional Commits, for example:

```text
feat(search): add a filter option
fix(map): handle empty source files
docs: clarify the setup instructions
```

Common types include `feat`, `fix`, `perf`, `refactor`, `docs`, `ci`, `chore`,
`style`, and `test`.

For further contribution guidance, see the
[ripseek contributing guide](https://ripseek.netlify.app/docs/contributing/).
