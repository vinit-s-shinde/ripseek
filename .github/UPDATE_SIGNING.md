# Release signing for self-update

`ripseek update` trusts an Ed25519 public key embedded at build time. There is no built-in development key. Establish the production key offline and keep the private key out of Git, Cargo builds, ordinary CI, and logs. Publishing remains optional until signing is provisioned.

## Enable signed releases

1. Create a dedicated Ed25519 signing key in your secured release environment. The manifest signer uses an unencrypted PKCS#8 PEM private key from the secret `RIPSEEK_UPDATE_PRIVATE_KEY`. Store an offline recovery copy according to your release policy. Limit who can edit secrets, repository variables, and release tags.
2. Set the repository variable `RIPSEEK_UPDATE_PUBLIC_KEY` to the 64 hex characters of the raw Ed25519 public key, without the ASN.1 prefix or whitespace. You can export the public key with `openssl pkey -in release-key.pem -pubout -outform DER` and extract its final 32 bytes. Verify this value independently before embedding it in releases.
3. Tag a stable release through the existing release workflow. The native build checks `--version` before packaging. The signing job verifies that the private key corresponds to the configured public key, then signs the exact JSON bytes with OpenSSL. The manifest and its detached 64-byte signature are uploaded with the final raw assets.

The manifest `ripseek-update-v1.json` binds the tag and each raw asset's fixed target triple, filename, byte count, and SHA-256. Linux needs the detached Ed25519 signature and SHA-256. Windows and macOS enter the manifest only when native signing succeeds and the platform proof hashes match the packaged files. Ordinary installers and package archives remain available when update signing is off. A partially configured manifest key pair fails publication.

### Windows Authenticode

Set `RIPSEEK_SIGN_WINDOWS` to `true`. Configure `UPDATE_WINDOWS_PFX` as a base64 PKCS#12 containing a trusted, exportable Authenticode signing identity and `UPDATE_WINDOWS_PASSWORD` as its password. The Windows job signs and timestamps with the Windows SDK, verifies the resulting file, and publishes a digest for the manifest job. If your signing provider requires hardware or a hosted signing service, integrate that provider in the Windows signing step before enabling it. The updater checks Authenticode using Windows trust policy.

### macOS Developer ID and notarization

Set `RIPSEEK_SIGN_MACOS` to `true`. Configure these Actions secrets and variables:

| Type | Names |
| --- | --- |
| Secrets | `UPDATE_MACOS_P12` (base64 Developer ID Application PKCS#12), `UPDATE_MACOS_PASSWORD`, `UPDATE_MACOS_NOTARY_KEY` (API private key PEM) |
| Variables | `UPDATE_MACOS_IDENTITY`, `UPDATE_MACOS_KEY_ID`, `UPDATE_MACOS_ISSUER` |

The macOS job signs the standalone Mach-O with a secure timestamp and hardened runtime, submits it to Apple notarization in a temporary ZIP, and verifies the notarization ticket before emitting the proof hash. The updater verifies the signature and ticket for the Mach-O directly. A failed or unreachable notarization check leaves the installed binary in place.

### Rotation and first use

The first release with the key must be installed through your package manager or a separately trusted manual download. Changing the key breaks automatic trust from releases built with the old key. Distribute the first build with a new key through an independently trusted installation path. Do not replace manifest assets of a published tag in place.
