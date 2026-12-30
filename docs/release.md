# Releases

A tag such as `v0.1.0` makes a draft on GitHub with the packages, their checksums, the notes and `update.json`, which tells the installed versions about it. `update.json.sig` is its signature. A maintainer looks at it and publishes it. Users find it on [blinkwright.com/download](https://www.blinkwright.com/download/) and under [Releases](https://github.com/blinkwright/blinkwright/releases).

## Make a release

1. Raise `version` in `Cargo.toml`, run `cargo check`, and write what is new for users under the same number in `CHANGELOG.md`. What is finished before that is collected there under *Next*, which now gets the number. Compare it with `git log` since the last tag, so that nothing is missing.
2. Run `cargo xtask boards`. It compares the boards of ST, Zephyr, the nRF Connect SDK and the Pico SDK with the newest files, and the versions of ST's drivers with those on GitHub, and tells about newer versions of the SDKs and drivers. `cargo xtask boards --write` takes changes over and builds a program for each new board of ST. Look at the difference, and correct the numbers in [commands.md](commands.md) and `features.toml`.
3. Run `cargo xtask versions`. It names newer versions of the programs that Blinkwright gives orders to. Run `test-board` with those for probes, and add what has passed to `crates/tools/data/tried.txt`. See [decision 58](decisions.md#58-versions-of-others-are-tried-and-not-refused).
4. Correct the pages that tell about versions, such as [status.md](status.md), run `cargo xtask check`, and bring all of it to `main`.
5. When it is there, it has passed on all systems. Set the tag:

   ```bash
   git tag v0.1.0 origin/main && git push origin v0.1.0
   ```

6. On GitHub, the run of *Release* builds all packages and then waits before it signs. Approve it there. If GitHub then has no Mac free, [the job starts again by itself](decisions.md#30-what-comes-to-main-has-passed-on-all-systems), but GitHub may ask for the approval again. So look at the run until the draft is there. What the workflow *Wait for a Mac* reports as an error needs you too.
7. Open the draft, download the packages, and try each on a computer without developer tools. After it is published, let the version before update itself on each system.
8. Publish the draft as a normal release, not as a pre-release. GitHub leaves pre-releases out of its newest version, so neither the address of the newest package nor the [updates](commands.md#newer-versions-of-blinkwright) would find it. From this moment, all installed versions offer it.
9. Update the page of supported boards on the website, which has the chips and boards of the newest release. A test there fails until it is done.

If something is wrong with the draft, delete it and its tag, correct the problem and begin again. A published release cannot be changed. Make a new version instead.

## What GitHub needs once

- **Settings → Releases**: immutable releases, so that nobody can replace a file later.
- **Settings → Rules**: a rule for tags `v*` that only maintainers can create, change or delete them, and one for `main` that asks for the checks `linux`, `linux-arm`, `windows` and `mac`.
- **Settings → Environments**: `release`, with a maintainer as required reviewer, only for tags `v*`, and with these secrets:

  | Secret | What it is |
  | --- | --- |
  | `MACOS_CERTIFICATE` | The certificate *Developer ID Application* with its key, exported as `.p12` and written as Base64 |
  | `MACOS_CERTIFICATE_PASSWORD` | The password of this file |
  | `APPLE_ID`, `APPLE_TEAM_ID` | The Apple account and its team |
  | `APPLE_APP_PASSWORD` | An app-specific password of this account |
  | `BLINKWRIGHT_UPDATE_KEY` | The key for [updates on Windows and Linux](#the-key-for-updates) |

- **Settings → Secrets → Actions**: `WEBSITE_DEPLOY_HOOK`, the address that builds the website again.

## The key for updates

Windows and Linux install a new version by themselves only if `update.json` is signed with the key of Blinkwright. Without a key, *Release* stops, and Blinkwright opens the page for downloads as before. Make it once:

1. `cargo xtask update-key <file>`, with a new file outside of the repository. The secret half goes into this file, and the public half into `assets/update-key.txt`, which is part of the programs.
2. Give the secret to GitHub, for the environment `release`:

   ```bash
   gh secret set BLINKWRIGHT_UPDATE_KEY --env release --repo blinkwright/blinkwright < <file>
   ```

3. Keep a copy where passwords are kept, because GitHub never shows it again. Then delete the file.
4. Commit `assets/update-key.txt`.

**If the key is lost or somebody else has it**, empty `assets/update-key.txt`, make a new one, and publish a version with it. Installed versions refuse everything that is signed with the new key, so their users have to download this version once by hand. Tell them on the website.

## How it is made safe

- The programs are built in a job without secrets, because a build runs code of all dependencies. The job that signs only takes the result.
- Actions are named by the hash of their commit, not by a tag that can move.
- The name of a package has no version. So `releases/latest/download/Blinkwright-macos-arm64.dmg` always is the newest.

- The packages for Windows and Linux have no signature that the systems know, so their jobs see no secret. `SHA256SUMS` only shows that a download is complete. For [updates](decisions.md#28-how-blinkwright-updates-itself), the signature of `update.json` covers them.

[Decision 27](decisions.md#27-the-package-for-macos) and [29](decisions.md#29-the-packages-for-windows-and-linux) tell what is in the packages and why.

To try the packages without a release, start *Release* by hand for a branch: **Actions → Release → Run workflow**. It signs and publishes nothing, and keeps the packages for three days.
