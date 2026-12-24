---
title: update
description: Check for a new ripseek release or install a standalone binary from GitHub Releases.
---

```sh
ripseek update --check  # Compare installed and latest stable versions
ripseek update          # Install a newer release
ripseek update --force  # Also allow a same-version reinstall
```

The updater checks the latest stable release on GitHub with no setup. Use `--check` to report the installed and latest versions without downloading an archive. `--force` allows reinstalling the same version. The updater never downgrades.

The release workflow publishes archives for x86-64 Windows, Apple Silicon macOS, and x86-64 GNU/Linux. Installation requires an archive for the running build's target.

## Upgrade by installation method

| Installation | Upgrade |
| --- | --- |
| Standalone official binary or install script | `ripseek update` when the release includes an archive for your platform |
| Scoop | `scoop update ripseek` |
| WinGet | `winget upgrade --id VinitShinde.ripseek --exact` |
| Homebrew | `brew upgrade ripseek` |
| Cargo | `cargo install ripseek --force` |
| cargo-binstall | `cargo binstall ripseek --force` |
| OS distribution or administrator-managed install | Use the original package or installer |

## Verification and recovery

The updater downloads the matching archive from official GitHub release endpoints over HTTPS. It checks the archive size and verifies SHA-256 when GitHub provides a digest. It extracts only the expected executable and checks its platform and architecture before replacing the installed file.

The updater stages beside the running executable and flushes the download before replacing it. On Unix the switch uses an atomic rename. On Windows it moves the old executable to a backup, installs the verified file, and restores the old file if the second move fails. A helper cleans up a successful Windows backup after the updater exits.

If an interruption leaves `.ripseek-update` beside your executable, first make sure no updater or MCP process is still using that installation. If the executable is missing, the Windows recovery copy is `.ripseek-update/previous.exe`. A Unix recovery copy, if retained, is `.ripseek-update/previous`. Restore the previous binary before retrying if the executable is missing. If the current binary is present and usable, remove only the files left in that staging directory after confirming you have a working copy. When the directory is unwritable, use the original installer or package manager.

Restart running `ripseek serve --mcp` processes after installation. Existing processes keep running their loaded version. `update` is CLI-only. Only explicit self-update and language-pack install or update commands use the network.
