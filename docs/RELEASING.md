# Releasing FontNest

FontNest publishes each release through GitHub Releases with:

- an unsigned Windows NSIS installer (`setup.exe`). It is not Authenticode-signed;
- a Linux AppImage, a `.deb` and an `.rpm`, built on Ubuntu 22.04 so that they run on systems
  whose C library is at least that new.

The Linux job builds through `scripts/linux-release.mjs` rather than calling the Tauri CLI
directly. The AppImage Tauri makes carries Ubuntu 22.04's Wayland libraries, and with those
FontNest's window stays blank on a system whose graphics drivers are newer (Arch, Fedora 44). The
script takes `libwayland-client`, `-cursor`, `-egl` and `-server` out of the AppImage, packs it
again with the tool Tauri used, checks that the result carries none of them and that its binary
is still marked as an AppImage, and signs it again. If any of that fails, the job fails before
anything is uploaded.

Tauri updater signatures are mandatory for all of them and verify that every installed update was
produced with the private FontNest updater key. One key signs both systems.

How an installed copy takes the next release depends on what it was installed from, and the
bundler records that in the binary:

- The Windows installer and the AppImage update themselves: FontNest downloads the new one,
  checks its signature and installs it. Windows closes FontNest while the installer runs; the
  AppImage is replaced where it is and FontNest restarts.
- A `.deb` or `.rpm` install checks the feed and, when there is a new version, sends the person to
  the release page for the new package. Installing a package needs an administrator, and FontNest
  does not handle anybody's password, so it never installs one itself.
- A copy installed any other way (a distribution's own package, a build from source) does not
  check. Whatever installed it updates it.

## One-time GitHub setup

Open the repository's **Settings > Secrets and variables > Actions** page and create these
repository secrets:

- `TAURI_SIGNING_PRIVATE_KEY`: the complete contents of
  `C:\Users\akari\.tauri\fontnest.key`.
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: the password chosen when that key was generated.

To copy the private key without printing it in the terminal, run this in PowerShell:

```powershell
Get-Content -Raw -LiteralPath 'C:\Users\akari\.tauri\fontnest.key' | Set-Clipboard
```

Paste the clipboard contents into the first GitHub secret, then clear the clipboard. Never add
the private key or its password to the repository, an issue, a release, or application code.

Back up the private key and password in a second secure location. Installed copies of FontNest
will reject releases signed by a replacement key.

## Publish a release

1. Move every version file to the new version. `package.json` is the source of truth;
   `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and `src-tauri/tauri.conf.json` follow it:

    ```powershell
    pnpm version:set 0.1.0
    ```

2. Update `CHANGELOG.md` by hand:
    - Rename the `## [Unreleased]` heading to `## [x.y.z] - YYYY-MM-DD` using today's date, and
      start a fresh empty `## [Unreleased]` section above it.
    - Add the version's comparison link at the bottom of the file, and point the `[Unreleased]`
      link at `v<x.y.z>...HEAD`.
    - FontNest shows these notes in **What's new**. It reads the copy on `main` first and falls
      back to the copy compiled into the build, so the changelog must be committed before the
      tag is pushed.
3. Run `pnpm verify`. It starts with `pnpm version:check`, which fails until every file above
   agrees, then runs the type, lint, test and Rust checks. The same version check runs in CI on
   every push, and again in the release workflow with the tag name.
4. Commit and push the release changes.
5. Create and push the matching version tag. For version `0.1.0`:

    ```powershell
    git tag v0.1.0
    git push origin v0.1.0
    ```

6. Watch the **Release FontNest** workflow in GitHub Actions. The Linux job starts when the
   Windows one has finished: both add to the same draft release and the same `latest.json`, and
   doing that at the same moment can lose one system's entries. If the Windows job fails, the
   Linux one does not run; fix the cause and use **Re-run failed jobs** on that run, which runs
   both against the same draft.
7. Open the draft GitHub Release and confirm that it contains:
    - the NSIS `setup.exe` installer and its `.sig`;
    - `FontNest_<x.y.z>_amd64.AppImage`, `FontNest_<x.y.z>_amd64.deb` and
      `FontNest-<x.y.z>-1.x86_64.rpm`, each with its `.sig`;
    - `latest.json`, listing `windows-x86_64` and `windows-x86_64-nsis` for the installer,
      `linux-x86_64` and `linux-x86_64-appimage` for the AppImage, and `linux-x86_64-deb` and
      `linux-x86_64-rpm` for the packages. The package entries are what lets a `.deb` or `.rpm`
      install find out about the release.
8. Review the generated release notes, then publish the draft.

Draft releases are intentionally invisible to the updater's `releases/latest` endpoint. A
release becomes available to installed applications only after the draft is published.

## Bootstrap and test the updater

The first published release containing the updater establishes the trusted public key and feed.
To verify a real update:

1. Publish and install FontNest `0.1.0`.
2. Run `pnpm version:set 0.1.1` and write the changelog section for it.
3. Publish `v0.1.1` with the same updater private key.
4. Launch the installed `0.1.0` build or use **Settings > Check for updates**.
5. Confirm that FontNest offers `0.1.1`, downloads it, verifies it, and closes for installation.

The same check on Linux, once a release with Linux builds is published:

- From the AppImage: FontNest offers the new version, and after **Download and install** the
  AppImage file is replaced and FontNest restarts as the new version. Try it on a recent Arch or
  Fedora as well as on Ubuntu: a blank window there means the AppImage still carries libwayland.
- From the `.deb` or `.rpm`: FontNest says the new version is available, and **Open the release
  page** opens the release in the browser. Nothing is installed until the new package is.

Never replace `latest.json` manually after the workflow has produced it. The release action uses
the generated installer signature and exact uploaded asset URL.
