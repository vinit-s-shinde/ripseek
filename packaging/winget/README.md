# Winget manifests

This directory contains the three-file Winget manifest set for
`VinitShinde.ripseek` (Portable `x64` installer using `ripseek.exe`):

- `VinitShinde.ripseek.yaml` — version manifest
- `VinitShinde.ripseek.installer.yaml` — installer manifest with the raw
  `ripseek.exe` URL and SHA-256
- `VinitShinde.ripseek.locale.en-US.yaml` — default-locale metadata

## Automated updates

The manifests are rendered from release archive metadata and validated on every
release:

- **`release-publish.yml`** (called by `release.yml` on `v*` tags) renders the
  three Winget files from `release-assets.json` (using the raw `ripseek.exe`
  SHA-256), validates Scoop, Homebrew, and Winget together, and commits the
  updated reference manifests to `master` alongside
  `packaging/scoop/ripseek.json` and `packaging/homebrew/ripseek.rb`.
- **`winget.yml`** validates the committed manifests and publishes through
  `vedantmgoyal2009/winget-releaser` when all preflight checks pass. It is called
  from `release.yml` after the GitHub Release is published and can also be
  dispatched manually.
- **`packaging.yml`** validates the checked-in Scoop, Homebrew, and Winget
  manifests on packaging changes (structural checks plus cross-manifest version
  consistency; it does not require the manifests to match `Cargo.toml` while a
  release PR is in review).

### Winget publishing preflight

`winget.yml` skips safely with clear workflow warnings when any prerequisite is
missing instead of failing a release:

1. **Token:** configure the `WINGET_TOKEN` repository secret with a PAT that can
   push to your `winget-pkgs` fork and open pull requests. `WINGET_FORK_USER`
   (repository variable) optionally overrides the fork owner; it defaults to the
   repository owner (`vinit-s-shinde`).
2. **Fork:** `WINGET_FORK_USER/winget-pkgs` must exist as a fork of
   `microsoft/winget-pkgs`.
3. **Upstream package:** the package must already exist under
   `manifests/v/VinitShinde/ripseek/` in `microsoft/winget-pkgs`. The initial
   package submission (PR #509517) must be merged before automated updates can
   run.
4. **Release asset:** the published GitHub Release for the tag must include
   `ripseek.exe` at
   `https://github.com/vinit-s-shinde/ripseek/releases/download/<tag>/ripseek.exe`.

## Manual validation and rendering

Validate the checked-in manifests (cross-manifest version consistency):

```powershell
python scripts/release_packaging.py validate --version 1.2.2
```

Or validate only Winget:

```powershell
python scripts/release_packaging.py validate --winget-dir packaging/winget --version 1.2.2
```

Render all three manifests from a release metadata file (for example
`release-assets.json` produced by `packaging.py pack`):

```powershell
python scripts/release_packaging.py render `
  --version 1.2.2 `
  --metadata release-assets.json `
  --winget-dir packaging/winget
```

On Windows with the Winget CLI installed:

```powershell
winget validate --manifest packaging/winget
winget install --manifest packaging/winget
```

Winget schema notes: manifests use schema `1.6.0`, `InstallerType: portable`,
`Architecture: x64`, `LicenseUrl` points at the `master` branch, and
`ReleaseNotesUrl` points at the matching GitHub Release tag.
