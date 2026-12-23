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
python -m unittest discover -s scripts/tests -v
python scripts/version.py check
python scripts/release_packaging.py validate
```

When changing the documentation site under `site/`, also run `npm run build` (or `npm.cmd run build` on Windows) and `python scripts/check_site_links.py --dist site/dist` from the repository root. Please include relevant tests with behavior changes and explain user-visible changes in your pull request.

## Automation and CI

GitHub Actions runs Rust tests/builds on Windows, macOS Apple Silicon, and Linux (`ci.yml` with reusable `rust-build.yml`), release-script tests and version validation, packaging manifest validation (`packaging.yml`), site typecheck/build/link/Lighthouse checks (`site.yml`), and security scans (`security.yml`). Tagged releases flow through `release.yml`, `release-publish.yml`, and `winget.yml`; `release-prep.yml` can prepare a reviewable release metadata PR from Conventional Commits, and `benchmark.yml` refreshes cross-platform benchmarks on manual dispatch. See the [ripseek contributing guide](https://ripseek.netlify.app/docs/contributing/) for the full workflow table and release process.

## Project invariants

These constraints preserve ripseek's security and offline-first design:

- The application is **100% offline**: do not add network or HTTP crates or
  network APIs.
- Do not add a `build.rs`.
- Keep `tokio` usage inside `src/mcp/`.
- Keep `Command::new` usage limited to `src/index/impact.rs`, `src/tools/err.rs`,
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
`style`, and `test`. Release notes, highlights, docs tables, and changelog
sections are grouped from Conventional Commits by `scripts/release_prep.py` and
the manual `release-prep.yml` workflow.

For further contribution guidance, see the
[ripseek contributing guide](https://ripseek.netlify.app/docs/contributing/).
