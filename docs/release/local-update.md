# Local updater

`scripts/update_mac.py` keeps one installed app, `~/Applications/NewVim.app`, current with `origin/main` (decision D022). It does not run on a schedule yet: see "Scheduling".

## Use

```sh
scripts/update_mac.py              # update from origin/main
scripts/update_mac.py --branch X   # explicit opt-in to a feature branch, for testing
scripts/update_mac.py install-cli  # writes ~/.local/bin/newvim, which runs the installed app with your arguments
```

It prints one `newvim-update:` line per outcome: `up to date`, `deferred`, `updated to <commit>` or `failed, installed app left unchanged`. Exit code is 1 only on failure. Deferral and "another update is running" exit 0.

`install-cli` refuses to overwrite a `newvim` it did not write. The wrapper holds only the app path, so it needs no refresh after an update.

## What a run does

1. Fetches the branch into its own clone, `~/.local/share/newvim-update/src` (never your dev checkout), and resolves the commit.
2. Verifies the installed bundle and stops if the commit equals the one in `installed.json`.
3. Stops (`deferred`) if NewVim is running. This happens before the build so a poll does not load the CPU while you edit.
4. Runs `scripts/bundle_mac.sh` in that clone. Its `target/` is the build cache, so later runs are incremental.
5. Copies the bundle to `~/Applications/.NewVim.app.new`, ad-hoc signs it, and checks the signature, bundle id `dev.newvim.NewVim.prealpha`, signature identifier and executable.
6. Re-checks that NewVim is closed, moves the old app to `.NewVim.app.old`, moves the new one into place and verifies it again.
7. Writes `installed.json` (commit, branch, time), then deletes the staging and old copies.

Any failure before step 6 changes nothing in `~/Applications` except the temporary sibling, which is deleted. A failure during or after the swap moves the old app back. Rollback renames the failed candidate aside before restoring the backup. If a rename fails, the backup is retained. On the next run, recovery restores a missing or invalid installed bundle from the backup before building again.

## Environment

| Variable | Default |
|----------|---------|
| `NEWVIM_APP` | `~/Applications/NewVim.app` |
| `NEWVIM_UPDATE_HOME` | `~/.local/share/newvim-update` (clone, build cache, `installed.json`, `lock`) |
| `NEWVIM_UPDATE_REPO` | this repo's `origin` URL |
| `NEWVIM_CLI` | `~/.local/bin/newvim` |

The first run clones the repo and does a full release build (fat LTO, see `docs/measurements.md`). Select full Xcode first, as for `bundle_mac.sh`.

## Tests

```sh
python3 scripts/test_update_mac.py
```

They use a fake local git remote with a stub `bundle_mac.sh` that makes a tiny real bundle, real `codesign`, and a PATH shim that forces signing or verification failures. They cover: refresh then skip, unchanged app (byte for byte) after a build failure, a signing failure and a wrong bundle id, rollback after a failed post-swap verify, deferral while the app is open and install after it closes, recovery from an interrupted swap, failed process inspection, rollback without recursively deleting the installed directory, and the CLI wrapper. They never build with cargo and never touch `~/Applications`.

## Scheduling (not enabled)

Job 0096 requires the acceptance checks to pass before any automatic run. The unit tests above cover the three listed checks, but run one manual real update first: `scripts/update_mac.py` against a closed app, then open the app and confirm it launches.

When enabled, a user LaunchAgent `~/Library/LaunchAgents/dev.newvim.update.plist` is enough:

- `ProgramArguments`: `/usr/bin/python3`, `<repo>/scripts/update_mac.py`. The script must live somewhere stable; if copying it to the state dir, set `NEWVIM_UPDATE_REPO` to the trusted source URL because that directory is not a Git checkout.
- `StartInterval`: 1800 (seconds), `RunAtLoad`: true, `ProcessType`: `Background`, `LowPriorityIO`: true.
- `EnvironmentVariables`: `PATH` including `~/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin`, and `NEWVIM_UPDATE_REPO` if the clone must not read this repo's `origin`.
- `StandardOutPath` / `StandardErrorPath`: `~/Library/Logs/newvim-update.log`.

Load with `launchctl bootstrap gui/$(id -u) <plist>`, remove with `launchctl bootout`.

## Limits

- "Open" means a process whose command starts with the app's `Contents/MacOS/`. A renamed copy of the binary is not seen, and an app launched between the second check and the swap (milliseconds) is not either.
- The swap is two renames, not one atomic exchange. A crash between them is repaired on the next run.
- Ad-hoc signing only: no notarization, no Developer ID. The installed app keeps the same path, so Gatekeeper treats it as before.
- The updater trusts whatever is on the configured branch: it runs that commit's `bundle_mac.sh`.
- Not exercised by the tests: a real cargo build, real `bundle_mac.sh` output and a real launched app.
