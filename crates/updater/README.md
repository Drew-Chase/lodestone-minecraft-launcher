# lodestone_updater

The launcher's update check. It asks GitHub for the newest release of `Drew-Chase/lodestone-minecraft-launcher`, downloads
the file that this system installs from, and checks the download against the release's `SHA256SUMS.txt` before anything
unpacks or runs it.

| System | File downloaded | How it is put in place |
|---|---|---|
| Windows (installed copy) | `Lodestone-<tag>-setup.exe` | Run silently and elevated with `/S`; the setup starts the launcher again |
| Linux | `Lodestone-<tag>-linux-x86_64.tar.gz` | The executable is unpacked and renamed over the running one; the launcher restarts |
| macOS | `Lodestone-<tag>-macos-universal.zip` | `Lodestone.app` is copied beside the running bundle and swapped in; the launcher restarts |

The crate has no UI. The launcher decides when each step runs: the check at launch and then periodically, the download in
the background, and the install when the user asks for it.

- `check` and `Answer`: the release check. It sends the tag of the last answer, so GitHub can answer `Unchanged` without a body.
- `newer`: the version comparison.
- `Payload`: the file each system takes, named as the release workflow names it.
- `fetch_asset` and `verify_file`: the download, verified before it is renamed into place.
- `installed_with_installer`: whether the running Windows launcher came from the installer.
- `run_silent_elevated`: starts the Windows installer with `/S` under the UAC prompt.
- `can_write_to`, `extract_executable`, `extract_bundle`, `replace_executable`, `replace_bundle`: the Unix placement. Each copy is made beside its target, so the final step is one rename.
- `relaunch_after_exit`: starts the launcher again once the process that asked has ended.

## Signed checksums

`SHA256SUMS.txt` is signed with [minisign](https://jedisct1.github.io/minisign/), and the launcher checks the signature
(`SHA256SUMS.txt.minisig`) against the public key in `release.pub`, which is built into it. While `release.pub` is empty,
no signature is required and the checksums are trusted as before. Once it holds a key, a release without a valid
signature is refused, so the key and the signing step must land together.

The release workflow (`.github/workflows/release.yml`) signs the list when the `MINISIGN_SECRET_KEY` secret exists. It
fails the release when `release.pub` holds a key but the secret is missing, and it skips signing with a warning while
both are empty.

To turn signing on, once:

1. Generate the key pair on a trusted machine, with a password: `minisign -G -p crates/updater/release.pub -s lodestone.key`
2. Store the private key and its password as repository secrets:
   `gh secret set MINISIGN_SECRET_KEY < lodestone.key` and `gh secret set MINISIGN_PASSWORD`
3. Keep `lodestone.key` offline (a password manager or an encrypted drive). It is never committed.
4. Commit `crates/updater/release.pub`. The next tagged release is signed, and launchers built from then on require it.

`just dist` uploads a machine's own files and checksums without a signature, so once a key is configured, publish through
the release workflow (or sign `SHA256SUMS.txt` by hand with `minisign -S` and upload the `.minisig`).

Code signing of the binaries themselves (Windows Authenticode, macOS notarisation) is not done: both are paid services
(Azure Trusted Signing, an Apple Developer membership), and the project takes on none for now. It waits in the backlog.
