# WePost Release Signing & Notarization Setup

`.github/workflows/release.yml` automatically signs, verifies, and notarizes release binaries when the following GitHub Actions repository secrets are configured. When unset (e.g., forks or unsigned pre-releases), packaging still succeeds cleanly without failing the workflow.

## macOS (Developer ID Application + Apple Notarization)

| Secret | Description |
| :--- | :--- |
| `APPLE_CERTIFICATE_BASE64` | Base64-encoded `.p12` containing your `Developer ID Application` certificate and private key |
| `APPLE_CERTIFICATE_PASSWORD` | Password protecting the `.p12` archive |
| `APPLE_SIGNING_IDENTITY` | Exact signing identity string, e.g. `Developer ID Application: Your Name (TEAMID)` |
| `APPLE_ID` | Apple ID email used for `xcrun notarytool` |
| `APPLE_TEAM_ID` | 10-character Apple Developer Team ID |
| `APPLE_APP_PASSWORD` | App-specific password generated at appleid.apple.com |

Encode your `.p12` certificate:

```bash
base64 -i DeveloperID.p12 | pbcopy
```

Hardened Runtime entitlements live at [entitlements.plist](./entitlements.plist).

## Windows (Authenticode EV / OV Certificate)

| Secret | Description |
| :--- | :--- |
| `WINDOWS_CERT_BASE64` | Base64-encoded `.pfx` code-signing certificate |
| `WINDOWS_CERT_PASSWORD` | Password protecting the `.pfx` file |

Encode your `.pfx` certificate (PowerShell):

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx")) | Set-Clipboard
```

All three Windows artifacts (`WePost.exe`, `wepost-cli.exe`, and `WePost-<version>-windows-x64-setup.exe`) are signed with SHA-256 and RFC 3161 DigiCert timestamps, then verified via `signtool.exe verify /pa /v`.
