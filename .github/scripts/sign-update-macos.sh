#!/usr/bin/env bash
set -euo pipefail
umask 077

binary="$1"
proof="$2"
work="$(mktemp -d "${RUNNER_TEMP}/ripseek-macos-sign.XXXXXX")"
chain="$work/signing.keychain-db"
cleanup() {
  security delete-keychain "$chain" >/dev/null 2>&1 || true
  rm -f -- "$work/certificate.p12" "$work/auth.p8" "$work/notary.zip" "$work/notary.json"
  rmdir -- "$work" 2>/dev/null || true
}
trap cleanup EXIT

: "${UPDATE_MACOS_P12:?configure the Developer ID Application PKCS#12}"
: "${UPDATE_MACOS_IDENTITY:?configure the Developer ID Application identity}"
: "${UPDATE_MACOS_NOTARY_KEY:?configure the Apple notarization API private key}"
keychain_password="$(openssl rand -hex 24)"
echo "::add-mask::$keychain_password"
printf '%s' "$UPDATE_MACOS_P12" | base64 -D > "$work/certificate.p12"
printf '%s\n' "$UPDATE_MACOS_NOTARY_KEY" > "$work/auth.p8"
security create-keychain -p "$keychain_password" "$chain"
security unlock-keychain -p "$keychain_password" "$chain"
security import "$work/certificate.p12" -k "$chain" -P "$UPDATE_MACOS_PASSWORD" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -s -k "$keychain_password" "$chain" >/dev/null
codesign --force --keychain "$chain" --options runtime --timestamp --identifier io.github.vinit-s-shinde.ripseek \
  --sign "$UPDATE_MACOS_IDENTITY" "$binary"
ditto -c -k --keepParent "$binary" "$work/notary.zip"
xcrun notarytool submit "$work/notary.zip" --key "$work/auth.p8" --key-id "$UPDATE_MACOS_KEY_ID" \
  --issuer "$UPDATE_MACOS_ISSUER" --wait --timeout 15m --output-format json > "$work/notary.json"
python3 -c 'import json,sys; sys.exit(0 if json.load(open(sys.argv[1]))["status"] == "Accepted" else "Apple did not accept notarization")' "$work/notary.json"
for attempt in 1 2 3; do
  if codesign --verify --strict --check-notarization \
    -R '=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and notarized' "$binary"; then
    shasum -a 256 "$binary" | cut -d ' ' -f 1 > "$proof"
    exit 0
  fi
  if [[ "$attempt" != 3 ]]; then sleep 5; fi
done
echo 'macOS did not verify the notarization ticket for ripseek.' >&2
exit 1
