# winget manifest (PKG-06)

The first Stable release is submitted to [winget-pkgs](https://github.com/microsoft/winget-pkgs) by hand from these templates. After that, the `winget` job in `.github/workflows/release.yml` opens a pull request for each Stable release with `winget-releaser`, which needs a `WINGET_TOKEN` secret (a classic PAT with `public_repo`).

To submit the first release:

1. Replace `{{VERSION}}`, `{{REPO}}` (for example `owner/slipstream`) and `{{SHA256}}` (of the release's `Slipstream-stable-Setup.exe`, from `Get-FileHash`; check the asset name on the release page) in the three files.
2. Validate them with `winget validate --manifest packaging/winget`.
3. Test the install with `winget install --manifest packaging/winget`.
4. Copy them to `manifests/s/Slipstream/Slipstream/{{VERSION}}/` in a fork of winget-pkgs and open a pull request.

The installer is Velopack's `Setup.exe`: per-user, no admin rights (PKG-01), silent with `--silent`.
