# Distribution: getting PerchWin to people safely

How a release reaches people, how they can check it, and what is still to do. In short: every installer is built by
GitHub Actions from a tagged commit, comes with its SHA-256 sum and a signed build provenance attestation, and goes to
winget. Code signing is applied for (SignPath Foundation) but not in place yet.

## What every release carries

Pushing a `v*` tag runs `.github/workflows/build.yml`, which:

1. checks the tag matches `app/tauri.conf.json`'s version,
2. builds and tests, and builds the NSIS installer,
3. writes `SHA256SUMS.txt`,
4. attests the installer's build provenance with `actions/attest-build-provenance` (a record, signed through GitHub's
   Sigstore instance, that this file was built by this workflow from this commit),
5. publishes the GitHub Release with the installer and `SHA256SUMS.txt`,
6. sends the new version to winget (once the package is there, see below).

### Checking a download

```powershell
gh attestation verify PerchWin_0.4.0_x64-setup.exe --repo YChuan220/perchwin
```

```powershell
(Get-FileHash PerchWin_0.4.0_x64-setup.exe).Hash
```

The hash must match the line in `SHA256SUMS.txt`. The attestation check needs the GitHub CLI and proves more: the file
was built from this repository's source by its workflow, not uploaded by hand.

## winget

Package identifier: `YChuan220.PerchWin`. People install with `winget install YChuan220.PerchWin`.

### First version (by hand, once)

winget-pkgs takes a new package through a pull request. `wingetcreate new` writes its manifest from the installer and
opens that pull request from your GitHub account:

```powershell
winget install Microsoft.WingetCreate
```

```powershell
wingetcreate new https://github.com/YChuan220/perchwin/releases/download/v0.4.0/PerchWin_0.4.0_x64-setup.exe
```

Answers it asks for: PackageIdentifier `YChuan220.PerchWin`, Publisher `YChuan220`, PackageName `PerchWin`, License `MIT`,
ShortDescription `See when Claude Code needs you, answer it from a card beside the taskbar, and jump back.`, installer
scope `user`. Then let it submit (it signs in to GitHub). Automated checks run on the pull request, and a moderator
merges it, usually within days.

Not known until it is tried: whether winget-pkgs takes an installer that is not code-signed without asking for more, and
whether installing through winget skips the SmartScreen prompt. Note the outcome in DECISIONS.md.

### Every later version (automatic)

The `winget` job runs `wingetcreate update ... --submit` on each tag. It needs a repository secret `WINGET_TOKEN`: a
classic personal access token with only the `public_repo` scope (GitHub → Settings → Developer settings → Personal
access tokens → Tokens (classic)). Add it under the repository's Settings → Secrets and variables → Actions. Without the
secret, or before the first version is merged, the job says so and does nothing.

## Code signing: SignPath Foundation

SignPath Foundation signs open source projects for free. The certificate is issued to SignPath Foundation, so Windows
shows it as the publisher, and every release is approved by hand on SignPath before it is signed. Approval is not
guaranteed: projects have been asked for public references (articles, community mentions) and some were turned down. If
it is turned down, the fallback decided on is Certum's Open Source code signing certificate (about €49 a year).

Even when signed, SmartScreen may still warn for a while: Windows builds reputation per certificate from downloads.

### Before applying (checklist)

- [ ] Two-factor authentication on the GitHub account (SignPath requires it for everyone who can change the code or sign).
- [ ] The README links the code signing policy and privacy statement below (done in this change).
- [ ] Every release is built from source by GitHub Actions (done: `build.yml`).
- [ ] All of it is under an OSI licence with no proprietary parts: MIT. The installer does not bundle WebView2; Tauri's
      default fetches Microsoft's bootstrapper at install time when WebView2 is missing.
- [ ] Some public presence helps: the README demo GIF, a post about PerchWin, stars.

### Application draft

Apply at signpath.org (the form may ask for more or less than this):

- **Project**: PerchWin, https://github.com/YChuan220/perchwin
- **What it is**: a Windows tray app that shows when Claude Code needs you (permission requests, questions, finished
  turns) on a card beside the taskbar, lets you answer from the card, and jumps back to the session. Unofficial Windows
  port of Perch (MIT).
- **Licence**: MIT, for all of it. No proprietary components.
- **Build**: Rust + Tauri 2; GitHub Actions on `windows-latest` builds the NSIS installer from the tagged commit
  (`.github/workflows/build.yml`). Artifacts to sign: `perchwin.exe` and `PerchWin_<version>_x64-setup.exe`.
- **Maintainer**: YChuan220 (sole maintainer: writes, reviews, approves and releases).
- **Release cadence**: a few releases a month while young.

### Once approved

SignPath gives an organisation id and a project with a signing policy. The workflow then uploads the unsigned build to
SignPath (`signpath/github-action-submit-signing-request`), waits for the manual approval, and publishes the signed
files. Add that step then, together with a `SIGNPATH_API_TOKEN` secret, and change the README's code signing section to
the exact attribution SignPath asks for.

## Not chosen (for now)

- **Azure Artifact Signing**: individuals only in the US and Canada.
- **Microsoft Store**: the account is free, but an EXE/MSI must be signed first; an MSIX would be signed by the Store,
  but PerchWin's hooks call `perchwin.exe` by path, which is awkward inside an MSIX install. Revisit after signing.
