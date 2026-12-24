---
title: update
description: Check for a new ripseek release or securely replace a standalone binary with a verified official release.
---

```sh
ripseek update --check  # Compare installed and latest stable versions
ripseek update          # Install a newer verified release
ripseek update --force  # Also allow a same-version reinstall
```

The check reports GitHub's stable release metadata and writes no files. Installing requires a published signed asset for Windows x86-64, Apple Silicon macOS, or Linux x86-64 GNU, as well as a build containing the official release key. `--force` still requires all checks and cannot downgrade or override package ownership. If a build or release predates signing, use your original installation method.

## Upgrade by installation method

| Installation | Upgrade |
| --- | --- |
| Standalone official binary or install script | `ripseek update` when the release includes a signed asset for your platform |
| Scoop | `scoop update ripseek` |
| WinGet | `winget upgrade --id VinitShinde.ripseek --exact` |
| Homebrew | `brew upgrade ripseek` |
| Cargo | `cargo install ripseek --force` |
| cargo-binstall | `cargo binstall ripseek --force` |
| OS distribution or administrator-managed install | Use the original package or installer |

## Verification and recovery

The updater connects to the official GitHub release endpoints over HTTPS. It verifies the detached Ed25519 signature using the build's embedded key, then checks the asset name, platform, size, executable header, and SHA-256 before switching the installed file. Windows also uses Authenticode. macOS checks Developer ID and Apple notarization, which can require a connection to Apple's trust services. Only after verification does the updater run `--version` in the staging directory to confirm the binary starts and reports the expected version.

The updater stages beside the running executable and flushes the download before replacing it. On Unix the switch uses an atomic rename. On Windows it moves the old executable to a backup, installs the verified file, and restores the old file if the second move fails. A helper cleans up a successful Windows backup after the updater exits.

If an interruption leaves `.ripseek-update` beside your executable, first make sure no updater or MCP process is still using that installation. If the executable is missing, the Windows recovery copy is `.ripseek-update/previous.exe`. A Unix recovery copy, if retained, is `.ripseek-update/previous`. Restore the previous binary before retrying if the executable is missing. If the current binary is present and usable, remove only the files left in that staging directory after confirming you have a working copy. When the directory is unwritable, use the original installer or package manager.

Restart running `ripseek serve --mcp` processes after installation. Existing processes keep running their loaded version. `update` is CLI-only. Network activity starts only when you explicitly invoke it.
