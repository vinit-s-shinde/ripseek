---
title: Installation & Platform Setup
description: Install ripseek on Windows, macOS, and Linux with Scoop, Homebrew, GitHub Releases, install scripts, or Cargo, configure PATH, and satisfy linker and C compiler prerequisites.
---

`ripseek` ships as one native binary with no runtime, config files, or service to install. Use Scoop on Windows, Homebrew on macOS/Linux, the one-line installer, `cargo binstall ripseek`, a prebuilt release archive, or compile from source with Cargo.

| Platform | Recommended install | Requirements |
| --- | --- | --- |
| Windows | `scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json`, `irm https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.ps1 \| iex`, or prebuilt `ripseek.exe` ([latest release](https://github.com/vinit-s-shinde/ripseek/releases/latest)) | [Scoop](https://scoop.sh/) (optional) |
| macOS | `brew install vinit-s-shinde/tap/ripseek`, `curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh \| sh`, or prebuilt archive ([latest release](https://github.com/vinit-s-shinde/ripseek/releases/latest)) | [Homebrew](https://brew.sh/) (optional) |
| Linux | `brew install vinit-s-shinde/tap/ripseek`, `curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh \| sh`, or prebuilt `ripseek-linux` ([latest release](https://github.com/vinit-s-shinde/ripseek/releases/latest)) | [Homebrew](https://brew.sh/) on `x86_64` (optional) |
| Rust users (prebuilt) | `cargo binstall ripseek` | `cargo-binstall` |
| Any platform (from source) | `cargo install ripseek` or `cargo install --git https://github.com/vinit-s-shinde/ripseek` | Stable Rust (2021 edition) + platform C toolchain/linker |

Building from source compiles small C sources inside the tree-sitter grammar crates. macOS needs the Xcode Command Line Tools, Linux needs `gcc` or `clang`, and Windows needs the MSVC C++ build tools or a compatible linker setup.

## Windows

### Option 1: one-line installer (recommended, no compiler needed)

```powershell
irm https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.ps1 | iex
```

This downloads `ripseek.exe` from the latest GitHub Release to `%LOCALAPPDATA%\ripseek\bin\ripseek.exe`, adds that directory to your user `PATH` if missing, and prints `ripseek --version`.

*(Or install with `cargo binstall ripseek` if you use `cargo-binstall`; Winget manifests for `VinitShinde.ripseek` are maintained under `packaging/winget/`, and automated Winget submission preflights and skips with warnings until the package is accepted upstream in `microsoft/winget-pkgs`.)*

### Option 2: Scoop

```powershell
scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json
```

The Scoop manifest tracks GitHub Releases and is updated automatically on each release.

### Option 3: manual prebuilt release

1. Download `ripseek.exe` from the [latest GitHub Release](https://github.com/vinit-s-shinde/ripseek/releases/latest).
2. Move it to a directory on your `PATH`, for example `C:\tools\ripseek` or `%USERPROFILE%\.cargo\bin`.
3. If you use a custom directory, add it to your user `PATH` once and reopen your terminal:

```powershell
# Add C:\tools\ripseek to the user PATH (run once, then reopen the terminal)
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($userPath -notlike '*C:\tools\ripseek*') {
    [Environment]::SetEnvironmentVariable('Path', "$userPath;C:\tools\ripseek", 'User')
}
```

Verify:

```powershell
ripseek --version
```

### Option 4: build from source with Cargo

Install a recent stable Rust toolchain, then run from a checkout:

```powershell
cargo install --path .
ripseek --version
```

Or install directly from GitHub:

```powershell
cargo install --git https://github.com/vinit-s-shinde/ripseek
```

**Linker prerequisite.** The MSVC Rust target needs a working linker. Install **Visual Studio 2022 Build Tools** with the **Desktop development with C++** workload, then reopen the terminal. This provides `link.exe` and the Windows SDK libraries.

If Cargo reports `linker 'link.exe' not found`, you have two choices:

1. Install the Build Tools workload above and reopen your shell.
2. Point Cargo at the `rust-lld` linker shipped with the Rust toolchain for the current session and set `LIB` to the CRT, UCRT, and UM library directories from a Windows SDK/xwin sysroot. This is session environment setup, not a repository file change. See the [Building on Windows](https://github.com/vinit-s-shinde/ripseek#building-on-windows) section of the README for the full environment pattern.

```powershell
# Shape of the rust-lld fallback (paths vary by toolchain and SDK install)
$env:RUSTFLAGS = '-C linker=C:\Users\<you>\.rustup\toolchains\stable-x86_64-pc-windows-msvc\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
# $env:LIB = '<CRT>\x64;<UCRT>\x64;<UM>\x64'
```

`cargo check` and `cargo clippy` can also need linking for procedural-macro build scripts, so use the same environment for all Cargo commands.

## macOS

### Option 1: Homebrew (recommended)

```bash
brew install vinit-s-shinde/tap/ripseek
```

The Homebrew formula installs the native Apple Silicon build automatically.

### Option 2: one-line installer or prebuilt binary

```bash
curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh | sh
```

Or download `ripseek-macos` manually from the [latest GitHub Release](https://github.com/vinit-s-shinde/ripseek/releases/latest), make it executable, and place it on your `PATH`:

```bash
chmod +x ./ripseek
sudo mv ./ripseek /usr/local/bin/ripseek
ripseek --version
```

If macOS blocks the downloaded unsigned binary, allow it under **System Settings → Privacy & Security** or move it to a location your shell can execute.

### Option 3: build from source with Cargo

Install the Xcode Command Line Tools first; this supplies the C compiler needed by the tree-sitter grammar crates:

```bash
xcode-select --install
```

Then install from a checkout or directly from GitHub:

```bash
# From a local checkout
cargo install --path .

# Or from GitHub
cargo install --git https://github.com/vinit-s-shinde/ripseek
```

## Linux

Run the one-line installer (installs `ripseek-linux` to `~/.local/bin/ripseek` with zero build dependencies):

```bash
curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh | sh
```

On Linux `x86_64`, Homebrew is also supported:

```bash
brew install vinit-s-shinde/tap/ripseek
```

Or download `ripseek-linux` from [GitHub Releases](https://github.com/vinit-s-shinde/ripseek/releases/latest), make it executable (`chmod +x ./ripseek-linux && sudo mv ./ripseek-linux /usr/local/bin/ripseek`), use `cargo binstall ripseek`, or build from source with Cargo (`cargo install ripseek`).

### Debian / Ubuntu

```bash
sudo apt-get update && sudo apt-get install -y build-essential curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
# Restart the shell or source ~/.cargo/env
cargo install --git https://github.com/vinit-s-shinde/ripseek
```

### Fedora / RHEL

```bash
sudo dnf groupinstall "Development Tools"
sudo dnf install rust cargo
cargo install --git https://github.com/vinit-s-shinde/ripseek
```

### Arch Linux

```bash
sudo pacman -S base-devel rust
cargo install --git https://github.com/vinit-s-shinde/ripseek
```

### From a local checkout on any Linux distribution

```bash
cargo install --path .
```

`gcc` or `clang` must be available on `PATH` for the tree-sitter grammar build scripts.

## Install from source with Cargo

The source install pattern is the same on all three platforms:

```bash
# Install the latest commit directly from GitHub
cargo install --git https://github.com/vinit-s-shinde/ripseek

# Or build and install from a local checkout onto PATH
cargo install --path .
```

Cargo installs binaries into `~/.cargo/bin` on macOS/Linux and `%USERPROFILE%\.cargo\bin` on Windows. Make sure that directory is on your `PATH`:

```bash
# macOS / Linux (add to ~/.bashrc or ~/.zshrc)
export PATH="$HOME/.cargo/bin:$PATH"
```

```powershell
# Windows: add %USERPROFILE%\.cargo\bin to the user PATH if Cargo did not
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($userPath -notlike "*$cargoBin*") {
    [Environment]::SetEnvironmentVariable('Path', "$userPath;$cargoBin", 'User')
}
```

## Verify the install

```bash
ripseek --version
ripseek --help
```

`--help` lists the search flags. Each subcommand has its own help page:

```bash
ripseek map --help
ripseek read --help
ripseek edit --help
ripseek err --help
ripseek test --help
ripseek lang --help
ripseek update --help
```

Optional native grammar packs for 23 additional languages and formats are user-scoped and installed separately from the core binary: preview them with `ripseek lang list --available`, install from the official verified catalog with `ripseek lang install <name>`, or install offline from a trusted local catalog/pack with `ripseek lang add <pack-file> --catalog <catalog-file>`. Built-in grammars never require a pack.

### Automatic AI agent setup (runs after install)

The one-line installers (`install.sh` / `install.ps1`) run `ripseek setup --global --yes` automatically after installing the binary. This installs ripseek instructions into any AI agent config directories that already exist on your machine (`~/.claude/CLAUDE.md`, `~/.config/opencode/AGENTS.md`, `~/.gemini/GEMINI.md`, `~/.codex/AGENTS.md`) — it never creates directories for tools you haven't installed.

After installation, your configured agents will know to prefer `ripseek` over shell greps and full-file reads. To preview what setup would change without modifying anything:

```bash
ripseek setup --dry-run
```

To re-run setup for just this project:

```bash
ripseek setup --project
```

## Platform behavior checklist

| Task | Windows | macOS / Linux |
| --- | --- | --- |
| Quote a regex with `<` or `\s` | PowerShell double quotes: `ripseek -a "fn\s+main" src` | Single quotes: `ripseek -a 'fn\s+main' src` |
| Search from a literal subcommand word | `ripseek -a -- "map" .` | `ripseek -a -- map .` |
| Wrap a Node build with `err` | `ripseek err -- npm.cmd run build` | `ripseek err -- npm run build` |
| Pass a Windows drive path + range to `read` | `ripseek read "C:\work\app\main.rs:2-4"` | n/a |
| Add another search root | Pass multiple files/dirs to one call (`ripseek -a "needle" src tests`) | Pass multiple files/dirs to one call (`ripseek -a 'needle' src tests`) |

More details:

- **Multi-path search.** Search mode accepts multiple files and directories in one invocation (mixed freely); `ripseek` walks them with one shared ignore-aware traversal and thread pool. Single-file searches skip the traversal/sort pipeline.
- **`err` on Windows needs `.cmd` shims.** Commands such as `npm`, `npx`, and `yarn` are batch shims; pass `npm.cmd` (and similar) after `err --`.
- **`--` before literal words and leading dashes.** Without it, `map`, `read`, `edit`, `err`, `serve`, and the other subcommands are parsed as subcommands.
- **`read` range parsing is suffix-based.** A Windows drive letter such as `C:\work\file.rs` stays part of the path; only a trailing `:LINE` or `:START-END` is treated as a range.

## Upgrade ripseek

For a standalone copy installed from GitHub Releases, run `ripseek update`. Use `ripseek update --check` to check the latest stable version without replacing your executable, or `--force` to reinstall the same version. Standalone release archives cover Windows x86_64, macOS Apple Silicon, and Linux x86_64; the command refuses package-manager/system locations and never downgrades.

| Installation | Upgrade command |
| --- | --- |
| Homebrew | `brew upgrade ripseek` |
| Scoop | `scoop update ripseek` |
| WinGet (once accepted upstream) | `winget upgrade VinitShinde.ripseek` |
| Cargo | `cargo install ripseek --force` |

## Next steps

- See [Update and recovery](/docs/commands/update/) for standalone updates, reinstalls, and package-manager upgrade commands.
- Follow the [Overview & Quick Start](/docs/) for your first searches.
- Review [Troubleshooting & FAQ](/docs/troubleshooting/) for compile, PATH, and flag issues.
- See every flag and exit code in the [CLI Reference](/docs/cli-reference/).
- Work on the source with [Contributing & Development](/docs/contributing/).
