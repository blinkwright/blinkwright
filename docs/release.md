# Releases

A tag such as `v0.1.0` makes a draft on GitHub with the packages, their checksums, the notes and `update.json`, which tells the installed versions about it. A maintainer looks at it and publishes it. Users find it on [blinkwright.com/download](https://www.blinkwright.com/download/) and under [Releases](https://github.com/blinkwright/blinkwright/releases).

## Make a release

1. Raise `version` in `Cargo.toml`, run `cargo check`, and write what is new for users under the same number in `CHANGELOG.md`. What is finished before that is collected there under *Next*.
2. Run `cargo xtask boards`. If ST has new or changed boards, `cargo xtask boards --write` takes them over and builds a program for each. Look at the difference, and correct the numbers in [commands.md](commands.md) and `features.toml`.
3. Correct the pages that tell about versions, such as [status.md](status.md), run `cargo xtask check`, and bring all of it to `main`.
4. When the job `mac` of *Check* has passed for the newest commit of `main`, which `main` itself does not wait for, set the tag:

   ```bash
   git tag v0.1.0 origin/main && git push origin v0.1.0
   ```

5. On GitHub, the run of *Release* waits before it signs. Approve it there.
6. Open the draft, download the packages, and try each on a computer without developer tools.
7. Publish the draft as a normal release, not as a pre-release. GitHub leaves pre-releases out of its newest version, so neither the address of the newest package nor the [updates](commands.md#newer-versions-of-blinkwright) would find it. From this moment, all installed versions offer it.
8. Update the page of supported boards on the website, which has the chips and boards of the newest release. A test there fails until it is done.

If something is wrong with the draft, delete it and its tag, correct the problem and begin again. A published release cannot be changed. Make a new version instead.

## What GitHub needs once

- **Settings → Releases**: immutable releases, so that nobody can replace a file later.
- **Settings → Rules**: a rule for tags `v*` that only maintainers can create, change or delete them, and one for `main` that asks for the check `linux`.
- **Settings → Environments**: `release`, with a maintainer as required reviewer, only for tags `v*`, and with these secrets:

  | Secret | What it is |
  | --- | --- |
  | `MACOS_CERTIFICATE` | The certificate *Developer ID Application* with its key, exported as `.p12` and written as Base64 |
  | `MACOS_CERTIFICATE_PASSWORD` | The password of this file |
  | `APPLE_ID`, `APPLE_TEAM_ID` | The Apple account and its team |
  | `APPLE_APP_PASSWORD` | An app-specific password of this account |

- **Settings → Secrets → Actions**: `WEBSITE_DEPLOY_HOOK`, the address that builds the website again.

## How it is made safe

- The programs are built in a job without secrets, because a build runs code of all dependencies. The job that signs only takes the result.
- Actions are named by the hash of their commit, not by a tag that can move.
- The name of a package has no version. So `releases/latest/download/Blinkwright-macos-arm64.dmg` always is the newest.

- The packages for Windows and Linux have no signature yet, so their jobs see no secret. `SHA256SUMS` only shows that a download is complete.

[Decision 27](decisions.md#27-the-package-for-macos) and [29](decisions.md#29-the-packages-for-windows-and-linux) tell what is in the packages and why.

To try the packages without a release, start *Release* by hand for a branch: **Actions → Release → Run workflow**. It signs and publishes nothing, and keeps the packages for three days.
