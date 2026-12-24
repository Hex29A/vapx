# Changelog

## v0.41.1

Follow-up to the review in v0.39.0 (#126).

### Fixed
- MCP: text a camera wrote inside an error message is marked as untrusted data. The wording from vapx stays outside the marker, and command line output is unchanged.

## v0.41.0

Follow-up to the review in v0.39.0 (#126). **One change can break existing use.**

### Breaking changes
- MCP: every JSON answer that carries something a camera said is wrapped in the untrusted-data marker, so it is no longer bare JSON. Read what is between the two `---` lines.

### Fixed
- MCP: names and values from the camera (parameters, stream profiles, guard tours, privacy masks and the rest) are marked as data, not instructions. New camera answers are marked by default, and these answers are not cut.

## v0.40.0

Follow-ups to the review in v0.39.0 (#126). **One change can break existing use.**

### Breaking changes
- MCP: `get_users`, `list_applications` and `list_audio_clips` wrap their answers in the untrusted-data marker, so the text is no longer bare JSON.

### Fixed
- MCP: these account, application and clip names are marked as data, not instructions.
- MCP: `export_recording` streams to disk instead of reading the whole recording into memory, and a failed download leaves no partial file.

### Internal
- CI pins actions to commits, builds `cross` from a fixed commit and checks the gitleaks download.
- Examples and test data use documentation addresses (RFC 5737).

## v0.39.0

Fixes from a security and code review (#126). **Three changes can break existing use.**

### Breaking changes
- `backup restore` and `template apply` overwrite camera settings, so they now ask for confirmation on a terminal, and fail with `USAGE` elsewhere unless `--yes` is given. `--dry-run` is unchanged.
- MCP: `configure_mqtt` and `o3c_mode` connect a camera to something outside it and now need mode `all`; a server in mode `write` no longer offers them.
- MCP: `--insecure-no-auth` is refused unless `--bind` is a loopback address.

### Fixed
- A failed request no longer prints its query string, which could hold a password.
- `backup restore --dry-run`, `template apply --dry-run`, `template diff` and `diff` show password parameters as `[redacted]`.
- MCP: exported recordings are readable by their owner only, and a tool without a class is refused.
- MCP: the siren notice says that a saved profile has no time limit from this server.
- The install scripts suggest a command that works, and the README examples for `backup restore` and `template` use the right flag.

### Internal
- Dependencies with published advisories are updated.
- CI runs all test files, and builds the macOS binaries on Intel runners.

## v0.38.1

Two fixes found on AXIS OS 12.11 (#124).

- `enroll --selftest` and `selftest` called a method that does not exist (`runSelfTest`); it is `runDeviceSelfTest`. A camera that answers "method not supported" now gives `NOT_SUPPORTED`.
- `net set --dns1/--dns2` wrote the read-only `root.Network.Resolver.NameServer1/2`; they now write `root.Network.DNSServer1/2`.
- A parameter the camera refuses to write is reported as `PARAM_REFUSED`, not as wrong credentials.

## v0.38.0

Passwords in one protected place, a CLI that is safe to script, and errors a program can read (#119). **This release has breaking changes and no compatibility aliases.** Read the migration section first.

### Breaking changes
- **`cameras.yaml` no longer holds passwords.** `pass:` and `${VAR}` in the file are an error (`MIGRATION_REQUIRED`, naming the cameras but never the values). Passwords live in `secrets.yaml` next to the config (mode 0600). Run `vapx config migrate-secrets`.
- **`-p` / `--pass` is removed**, and so is `-p` on every subcommand. A password is never a flag value. Use `--password-stdin`, `--password-file <file>` or `VAPX_PASS`.
- **No more env files or wrapper scripts.** The `${VAR}` substitution, the `env` file and `enroll --pass-env`, `--env-file` and `--pass-inline` are gone.
- **`vapx config add --name N --host H` is now `vapx add H --name N`** (`config add` stays as the same command).
- **`user`, `ssh users` and `pass`: `--pwd <value>` is removed.** Use `--pwd-env`, `--pwd-file` or the new `--pwd-stdin`.
- **The camera is always the first positional argument after the verb**: `acap unsigned <camera> <on|off|status>`, `disk encrypt <camera> <on|off|status>`, `o3c mode <camera> <mode>`. `vapx batch <group> <command>` puts the camera in the same place.
- **Default output is a table on a terminal and JSON otherwise** (it was always JSON). `--format` overrides.
- **Removals need `--yes`**: `acap remove`, `cert remove`, `overlay remove`, `rule remove` and `clip delete` now ask for confirmation (a terminal) or fail with `USAGE` (no terminal) unless `--yes` is given.
- **Exit codes:** 2 for usage errors, 3 for a failed login, 4 for unsupported, 5 for an unreachable camera, 1 otherwise. Errors on a non-terminal are a JSON object on stderr.
- `vapx mcp` reads `secrets.yaml` instead of the environment, and returns error codes and hints in tool errors. A container that used `--env-file` must mount the config directory (with `secrets.yaml`) instead.

### Migration
| Before | Now |
|---|---|
| `vapx info 192.0.2.10 -u root -p pass` | `printf '%s\n' pass \| vapx info 192.0.2.10 -u root --password-stdin`, or `VAPX_PASS=pass vapx info 192.0.2.10 -u root`, or store it with `vapx add 192.0.2.10` and use the name |
| `pass: "${CAM1_PASS}"` in `cameras.yaml` | `vapx config migrate-secrets` (dry run), then `vapx config migrate-secrets --yes` (`--env-file <file>` if the variables are in a file) |
| `vapx config add --name cam1 --host 192.0.2.10` | `vapx add 192.0.2.10 --name cam1` |
| `vapx enroll 192.0.2.10 --pass-env X --env-file f` | `vapx enroll 192.0.2.10` (password goes to `secrets.yaml`) |
| `vapx user add cam1 --pwd secret ...` | `--pwd-env VAR`, `--pwd-file file` or `--pwd-stdin` |
| `vapx acap unsigned on cam1` | `vapx acap unsigned cam1 on` |
| `vapx disk encrypt on cam1` | `vapx disk encrypt cam1 on` |
| `vapx o3c mode oneclick cam1` | `vapx o3c mode cam1 oneclick` |
| `vapx rule remove cam1 --id 3` | `vapx rule remove cam1 --id 3 --yes` |
| `docker run --env-file env ... vapx-mcp` | `docker run -v "$CONFIG_DIR":/config:ro ... vapx-mcp` (the directory holds `cameras.yaml` and `secrets.yaml`) |

Scripts that must not wait for input: set `VAPX_NO_INPUT=1`.

### Added
- **`secrets.yaml`**: one file for all passwords, mode 0600 (vapx refuses a more open file), written atomically with a private backup. Optional keyring backend (`secrets: keyring`, build with `--features keyring`).
- **`vapx config migrate-secrets`** (dry run by default, `--yes` applies), **`set-secret`**, **`get-secret`**, **`remove-secret`**, and **`config check`**, which verifies that config and secrets agree and that permissions are right. `config rename` moves the secret with the camera, and `config remove` deletes it.
- **`vapx add <host>`**: connects, shows model and firmware, suggests a name (model and serial) and a group, and writes the entry and the password together. A factory-default camera is pointed to `vapx enroll`. `--group`, `--name`, `--dry-run`, `--no-verify`. **`--save <name>`** on any command with a camera given by address does the same afterwards.
- **No prompt unless it is safe:** vapx only prompts when stdin and stdout are terminals; `--no-input` and `VAPX_NO_INPUT=1` switch prompts off. It never hangs: a missing password is `MISSING_PASSWORD` at once.
- **Stable error codes** (`USAGE`, `UNKNOWN_CAMERA`, `MISSING_PASSWORD`, `AUTH_FAILED`, `NOT_SUPPORTED` with a `reason` of `camera` or `vapx`, `UNREACHABLE`, ...), each with a message and a hint, as JSON on a non-terminal and text on a terminal. stdout carries data, stderr carries messages.
- **A mistyped camera** is `UNKNOWN_CAMERA` with the closest configured name and a pointer to `vapx add`; vapx no longer asks for a password for it.
- **One grammar** and help that teaches it: `vapx <area> <verb> <camera> [flags]`; every `--help` ends with `EXAMPLES` and never runs anything; a wrong verb or flag suggests the right one (`rule show` suggests `rule info <camera> --id N`).
- **Global `--dry-run`**: reads go out, the first request that would change the camera is reported (secrets hidden) and not sent. `batch --dry-run` does it on every camera.
- **MCP:** the server reads `secrets.yaml` and the config again on every call, so a camera added while it runs works at once; tool errors carry the code and the hint.
- README: sections on secrets, dry run, and agents and automation (`VAPX_NO_INPUT`, exit codes, error codes).

## v0.37.2

Release-only update. The release jobs for v0.37.0 and v0.37.1 were cancelled by the CI provider (no macOS runner available) before binaries were published, so neither has a release. 0.37.2 carries the same code and is the first release with `vapx aoa`.

## v0.37.1

Release-only update. The v0.37.0 release job was cancelled by the CI provider before binaries were published, so 0.37.0 has no release; 0.37.1 carries the same code and is the first release with `vapx aoa`.

## v0.37.0

AXIS Object Analytics scenarios can be read (#117).

### Added
- **`vapx aoa list <camera>`** lists the Object Analytics scenarios: id, name, type, object classes, filters (with their values) and the area or line as vertices. The area is in the camera's -1..1 frame. This answers "which scenario fired, and where is its area".
- **`vapx aoa show <camera>`** prints the whole configuration the camera returns, as JSON (or YAML with `--format yaml`), for backup or for diffing two cameras.
- **MCP tool `get_aoa_config`** (read-only): the scenario summary, or the full configuration with `full: true`. Scenario names are set by whoever can write to the camera, so the answer is marked as untrusted camera data.
- A camera without the application answers that Object Analytics is not available on it.

Changing scenarios (filters, object classes) is not part of this release.

## v0.36.2

Clear errors on AXIS OS 9.80 (#115).

### Fixed
- **Missing APIs say so.** `zipstream`, `viewarea` and `overlay` (CLI and MCP tools) answered a device without the CGI with a bare `HTTP 404`; they now say that the ZipStream, view area or dynamic overlay API is not available on this camera. Only a missing endpoint (HTTP 404, 405 or 501) is reworded; other failures pass through as before.
- **`ssh status`, `enable` and `disable` on a device without SSH** reported the raw `param.cgi` error together with the `ssh.cgi` 404. When the device has neither `root.Network.SSH` nor `ssh.cgi`, the message now says that SSH is not available on this camera.
- **`mqtt events` on AXIS OS 9.80** failed with VAPIX error 2100, because the event bridge was always called with API version 1.2. A refused version is now followed by `getSupportedVersions` and a retry with the newest older 1.x the device lists (1.1, then 1.0 if it lists nothing). If none is accepted, the message names the versions tried. The same applies to `mqtt events --add`, `--remove` and `--clear` and the MCP tools. Devices that accept 1.2 get one request, as before.

## v0.36.1

Firmware compatibility test script and recorded AXIS OS 10.12 responses (#113).

### Fixed
- **`user list` on AXIS OS 10.x lists only the accounts.** That firmware prints every system group and puts system users (`sdk`, `vdo`, `ptzadm`, `debugar`) in the role lines; they came out as accounts, about 70 of them in `get_users` and the MCP account list. When the list carries the system groups, the accounts are now `root` and the members of `users`. `user remove` no longer counts such a system user as another admin, so the last-admin check holds on 10.x. Newer firmware is unaffected. `user list --all` still shows everything.

### Added
- **`scripts/fw-compat.sh`**: a smoke test that runs a fixed set of read-only commands against one camera, and with `--write` reversible changes checked against a parameter baseline, and reports pass, n/a or fail per command. It applies the support levels: full from AXIS OS 10.12, reading only from 8.40, nothing below.
- **Recorded AXIS OS 10.12 responses** in `src/vapix/testdata/axisos-10.12/` (sanitized), with tests that run the older-firmware code paths against them: MQTT API 1.5, no certificate API, the user list with system groups, SOAP action rules, disks without `properties.cgi`, SSH without the account API.

## v0.36.0

Findings from a firmware test of an AXIS M1075-L, AXIS OS 11.11 to 12.11 (#110, #111).

### Fixed
- **`fw upgrade --wait --auto-commit` no longer gives up while the camera finishes booting.** For about a minute after the upgrade reboot the firmware API answered `500 "The system hasn't finished booting yet."`, while `systemready` already said yes. The commit was tried once, so the firmware stayed uncommitted and the camera rolled back after ten minutes. The status and the commit are now retried on that answer (and on HTTP 503) until `--wait-timeout`. A commit that still fails exits non-zero and says that the firmware is uncommitted and how many seconds are left before the rollback. The same applies to the `firmware_upgrade` MCP tool.
- **`fw commit` retries** the same answer for up to 120 seconds.

### Added
- **`enroll --pass-env NAME`** writes `pass: "${NAME}"` to cameras.yaml and appends `NAME=<password>` to an env file (`env` next to cameras.yaml, or `--env-file PATH`), created with mode 0600. When that file already exists it is the default, as `VAPX_PASS_<CAMERA NAME>`; `--pass-inline` keeps the password in cameras.yaml as before. A taken name, or a password with characters that a shell and a Docker env file read differently, stops the enrollment before the camera is touched.
- **`enroll --selftest`** runs the device self-test before the account is created, the only time the camera allows it, and includes the result in the output.

## v0.35.3

Fixes from a firmware test on AXIS OS 10.12 (#108).

### Fixed
- **`mqtt` commands use the API version the camera reports.** They always sent `apiVersion` 1.6, which AXIS OS 10.12 (`mqtt-client` 1.5) refuses with error 2100. `status`, `configure`, `enable` and `disable` now take the version from API discovery, never newer than 1.6, and send 1.6 when discovery does not answer.
- **`--https` answers a Digest challenge.** Basic was sent unconditionally, so a camera with a digest-only HTTP authentication policy (the hardened default) always answered 401 over HTTPS. A 401 with a Digest challenge is now answered with Digest, also for firmware uploads. Cameras that accept Basic still get a single request.
- **`user list` and the account list leave out the web-access groups** (`wwwa`, `wwwaop`, `wwwaovp` and so on) that AXIS OS 10.x prints among the real accounts. They also no longer count as extra admins when `user remove` checks for the last admin.
- **`user add`, `user update` and `user remove` print plain text** instead of the HTML page AXIS OS 10.x answers with.
- **`cert list` on firmware before AXIS OS 12** says that certificate management needs AXIS OS 12 and that older firmware uses the SOAP certificate service, which vapx does not support, instead of suggesting that an API is missing.
- **`streamstatus` on firmware without the Stream status API** checks API discovery first and skips `streamstatus.cgi` when it is not listed. It then reads the legacy `connection_list.cgi` (source `connection_list_cgi`) before falling back to the configuration parameters. The rows come as objects with `ip`, `protocol`, `service`, `port`, `pid` and `process`; the header row is left out. Verified against a 10.12 camera.
- **`get_geolocation` on AXIS OS 10.12** returns the position (`Lat`, `Lng`, `Heading`, `Text`, `ValidPosition`, `ValidHeading`) instead of `{"Success": "\n"}`. The 10.12 answer nests its values; every leaf element is read now. A `Failure` answer is an error.

### Documentation
- README: firmware support levels (full from AXIS OS 10.12, read-only 8.40 to 9.80, nothing below).
- README: troubleshooting for `Illegal instruction` with `--https` on a virtual machine CPU without AVX (the cause is in the TLS library; not fixed in vapx).

## v0.35.2

Fixes from a smoke test of five cameras on AXIS OS 12.11, 13.0 and 13.2 (#105).

### Fixed
- **`remove_stream_profile` works.** It sent the profile under `streamProfile`; the camera wants `streamProfileName` for `remove` (error 2003 before). A profile created with `create_stream_profile` can now be removed.
- **`signedvideo status|enable|disable` find the setting.** The fallback read a `root.SignedVideo` group that does not exist; the switch is `Image.I<n>.MPEG.SignedVideo.Enabled`, one per video channel, and the fallback now reads and sets those.
- **`streamstatus` lists live streams.** It asked `streamstatus.cgi` for `getStreamStatus`, which the API does not have (the camera answered "Method not supported"), then tried a WebSocket source that does not exist. It now calls `getAllStreams` and falls back to the configuration parameters as before.
- **`audit` and `fleet_health` show the model.** They looked for a `Model` property; the product number is `ProdNbr`. `config add` shares the lookup.
- **`ptz query` and the other PTZ commands on a fixed camera** say "This camera has no PTZ" instead of "Camera 1 does not map to any serial port".
- **`vmd` and `get_motion_config` on a camera without VMD** point to AXIS Object Analytics (`vapx acap list`) instead of only saying "not available".
- **`add_privacy_mask` no longer claims to detect rotation.** It converts only when `mask_rotation` or `mask_mirror` is set for the camera. When the camera reports a rotation and none is set, the result carries a warning to check the mask against a snapshot, because firmware versions differ in which coordinates they take.

### Added
- `rule list` reads the action rules over SOAP (`/vapix/services`, `GetActionRules`) on cameras that have no JSON action API, which is every firmware tested. The other `rule` subcommands still say that the action API is SOAP-only.
- MCP `poll_events` takes `max_events` (1-500, default 50) and reports `limit_reached`. A camera first sends its whole current state, 80 events or more, which filled an assistant's context.
- MCP: a call that leaves out a required argument and passes one the tool does not have (`id` for `light_id`, say) is told which argument is unknown and which the tool takes.

## v0.35.1

### Fixed
- `--config FILE` that names a file that does not exist is an error (#103). It used to be ignored without a word, and the default config (or `$VAPX_CONFIG`) was read or written instead; `enroll` then wrote the new camera, with its password, to the default file. Now the command stops with `CONFIG_NOT_FOUND` before anything is sent. Commands that create the file (`enroll`, `config add`, `config init`) create it at the given path and never at the default location, and `enroll --dry-run` shows that path.

## v0.35.0

CLI hardening from a review of the command-line side (#101).

### Changed
- **`fw upgrade --wait` checks the camera before it commits.** It used to sleep five seconds and take the first answer for "back online", which could be a camera that had not rebooted yet, and `--auto-commit` then committed without looking at the version. Now the camera must be seen going down (up to 90 s) and coming back, its active firmware is compared with the version the upload reported, and `--auto-commit` commits only when they match. On a mismatch, or a camera that never rebooted, it fails and leaves the camera's rollback timer running. The result has `activeVersion` and `versionVerified`. The MCP `firmware_upgrade` tool does the same.
- **`fw upgrade --factory-default` asks like `fw factory-default` does.** It is now `none|soft|hard` (an unknown value is refused before anything is sent), and `soft` or `hard` needs `--yes` or an answer in a terminal. `fw factory-default --mode` takes `soft|hard` the same way.
- **`disk format` reports `formatted` only with evidence.** The camera must report a finished format job, or the disk must show the new file system or have lost its oldest recording; an old recording still on the disk is an error. The result has `verified`, `jobReported` and, when the camera reports another file system than asked for, a `warning`. Answers to format, mount, unmount and the encryption switch that are neither XML nor JSON (an HTML error page with status 200, for instance) are errors, not success.
- **A failed `disk format` mounts the disk again.** The disk is unmounted before the format; when the format then fails, vapx mounts it again so the camera can go on recording and says how the disk is left, or that it could not be mounted.
- **`user remove` and `ssh users remove` ask first.** They need `--yes` (or an answer in a terminal) and have `--dry-run`. `user remove` also refuses the account vapx logs in with and the last admin account, unless `--force`, and an account that does not exist is reported with the accounts there are.
- `--pwd` still works, and now warns that it shows in the process list.

### Added
- `--pwd-env VAR` and `--pwd-file FILE` (mode 0600) for the password of `user add`, `user update`, `ssh users add`, `ssh users passwd`, `pass` and `enroll`. Without any of the three, a terminal gets a prompt (asked twice); a script gets an error that names the options.

### Security
- `backup save` and `template create` write their file with mode 0600, also over an existing open file: both hold every parameter of the camera, passwords included. A file that already exists is restricted before it is overwritten.
- `enroll` no longer prints the generated password in the error when the login with the new account fails or the config cannot be written. The password is saved in a 0600 file (the `--out` file, or `enroll-<host>.recovery.json` in the config directory) and the message names it; it is printed only if no file could be written. The `--out` file is created with mode 0600 from the start instead of being restricted afterwards.

## v0.34.0

### Changed
- **`vapx mcp --transport http` is read-only by default** (#94). Only the tools that change nothing are offered; start the server with `--mode write` or `--mode all` (or `VAPX_MCP_MODE`) to offer more. Over stdio the default is `all`, as before. The container image runs HTTP, so it needs `-e VAPX_MCP_MODE=write` (or `all`) to keep its write tools.
- `reboot_camera`, `activate_siren` and `set_io_port` run only with `confirm: true`. A siren runs for at most 120 seconds and for 30 seconds when no duration is given (it used to run until stopped).
- `activate_siren`, `set_io_port`, `imaging_set`, `start_guard_tour` and `stop_guard_tour` now carry the destructive hint, like `param_set` and `set_motion_config`. `snapshot_all` and `poll_events` are marked read-only.
- `get_system_log`, `get_audit_log`, `list_overlays` and `poll_events` wrap what the camera controls in an `<untrusted-camera-data>` marker (with a random id) and cut it at 20 000 characters, so a client does not take text from a log or an overlay for instructions.

### Added
- `--mode read|write|all` / `VAPX_MCP_MODE` and `--allow tool,tool` / `VAPX_MCP_ALLOW` for `vapx mcp`: a server-side policy that a prompt injection cannot change. Tools outside it are not listed and are refused when called by name; a misspelt name in the allowlist stops the server at start-up.
- `allow_io_ports` per camera in `cameras.yaml`: the only outputs `set_io_port` may switch on that camera.
- Global `--https` (or `VAPX_HTTPS=1`): use HTTPS/WSS for a camera given with `-u/-p`, which used to be plain HTTP only; default port 443. Combine with `-k` for a self-signed certificate.

### Fixed
- Debug and trace logs no longer leak secrets (#95). `-vv` used to print every JSON request body, which includes the MQTT password from `configure_mqtt`, and `-vvv` printed whole responses; query strings and WebSocket session tokens were logged too. Now only the method, the path and the parameter names are logged. `Credentials` no longer derives `Debug`, so a stray `{:?}` cannot print the password.
- Writes are no longer repeated when the answer is unclear (#96). `post_json`, `post_form_text` and non-GET `rest_json` retry only when the connection could not be made; a timeout or a 5xx answer is reported, since the camera may already have acted (a duplicate user, rule or overlay). Reads are retried as before.
- `reboot` (MCP and `system::reboot`) falls back to the legacy `restart.cgi` only when the camera says it has no such API (HTTP 404, 405, 501 or "not supported"), and the legacy call is sent once. A timeout, a refused login or a 500 is reported as it is, so the camera cannot be rebooted twice.
- `wss://` now works: the event and stream-status WebSockets use TLS on HTTPS cameras, with the same trust roots as the HTTP client, and honour `verify_ssl` / `-k`. The TCP connect and the handshake have timeouts, so a silent camera cannot hang the command.
- `get_bytes` (snapshots) refuses a response over 64 MiB.
- `sanitize_error_body` no longer panics when byte 200 falls inside a multi-byte character.
- Every MCP tool call has an overall deadline (600 s, `VAPX_MCP_TOOL_TIMEOUT` seconds to change it); on a timeout the client gets an error that says the camera may still have carried the action out.

## v0.33.0

### Added
- `vapx acap install` and `vapx acap upgrade`: install an ACAP application from a .eap package (a file or an https URL), or replace the installed one. The package's manifest.json or package.conf is read first, so vapx says whether it is an install, an upgrade (from which version to which), a reinstall or a downgrade before anything is sent; `--dry-run` stops there. The camera allows downgrades, vapx asks for `--allow-downgrade`. `upgrade` refuses an app that is not installed. Give `--eap` once per architecture and each camera gets the package that fits (`Properties.System.Architecture`), also in `vapx batch`. After the upload the listed version is checked; `--start` starts a new install. Every `Error: N` from the camera is explained (unsigned package, not compatible, vendor mismatch, another upload in progress …).
- `vapx acap license --app NAME --key FILE` (or `--remove`) installs or removes a license key, with the camera's error codes explained.
- `vapx acap unsigned status|on|off`: the AllowUnsigned setting (AXIS OS 11.2 and later; unsigned apps are refused by default from AXIS OS 12). `on` needs `--yes`.
- MCP tool `install_application` (100 tools): .eap files on the server, one per architecture; `dry_run` shows the plan, otherwise it needs `confirm`.

## v0.32.1

### Fixed
- `vapx batch` ignored `--format csv` and `--format table`: the result was always the JSON envelope, and a `--format` after the command went to each camera instead of to the batch. Now `--format` works wherever it is given, every camera is asked for JSON, and csv/table give one row per camera (`camera`, `success`, the fields of the answer flattened to dotted columns, `error`). Results come in the order the cameras were given.

## v0.32.0

### Added
- `vapx o3c` (alias `cloud`), a command group for O3C, the One-Click Cloud Connection (#89): `status` (the mode, whether the server list still points at the Axis dispatcher or has been assigned to a service, and the proxy), `mode always|oneclick|off` (sets `root.RemoteService.Enabled` and reads it back; `off` needs `--yes`) and `oak` (the owner authentication key from `oak.cgi`, printed with the serial number since registration needs both; `--only-oak` prints just the key).
- MCP tools `o3c_status` and `o3c_mode` (99 tools); `off` needs `confirm`. The OAK is CLI-only on purpose.

## v0.31.0

### Added
- `vapx disk retention` shows and sets how long recordings are kept on a disk (#87): `--max-age` (0 to 7000 days, 0 is no age limit) and `--policy fifo|none`, for one disk or `--disk all`. It uses the Disk properties API (`disks/properties/setcleanupmaxage.cgi` and `setcleanuppolicy.cgi`), which AXIS OS 13 requires because the `Storage.Sn.CleanupMaxAge` and `CleanupPolicyActive` parameters were removed there, and falls back to those parameters on firmware without the API. The result is read back from the camera. A change that can remove recordings the camera keeps today (a new or shorter age limit) needs `--yes`.
- `vapx disk status` shows each disk's retention.
- MCP tool `disk_retention` (97 tools); a new or shorter age limit needs `confirm`.

## v0.30.0

### Added
- `vapx disk`, a command group for the SD card (#82): `status` (encryption, file system, health, usage, number of recordings and their dates), `format` (ext4 by default, xfs or vfat; follows the job to the end), `encrypt on|off` (unmount, switch, mount, and a check that the card reports the new state), `passphrase` (change the passphrase, the recordings stay), and separate `mount` and `unmount`. Disks of the network-share kind are refused.
- `disk format` and `disk encrypt` erase every recording, so without `--yes` they only print what would be erased (number of recordings, used space in GB, oldest and newest start time) and change nothing. They work with `batch`, where the run without `--yes` shows the loss per camera.
- The passphrase is never a command-line value: it comes from `VAPX_DISK_PASSPHRASE` (`VAPX_DISK_NEW_PASSPHRASE` for the new one), another variable named with `--passphrase-env`, or a file (`--passphrase-file`, refused on Unix if others can read it). It is sent in a POST body, never in a URL, and is not printed or logged.
- MCP tools `disk_status` (read-only), `disk_format` and `disk_encrypt`. The last two only run with `confirm: true`, are marked destructive, and take no passphrase argument: the server reads `VAPX_DISK_PASSPHRASE` (or the file named by `VAPX_DISK_PASSPHRASE_FILE`) from its own environment. Changing the passphrase, mount and unmount stay CLI-only. The server now has 96 tools.

### Notes
- The encryption calls (`enablediskencryption.cgi`, `disablediskencryption.cgi`, `changediskpassphrase.cgi`), `format.cgi`, `job.cgi`, `mount.cgi` and `unmount.cgi` are written from the VAPIX Disk management and Disk properties descriptions and tested against stand-ins. Status was checked against a real camera; confirm the erasing calls on a test camera before relying on them.

## v0.29.1

### Security
- Updated `webpki-roots` from 1.0.7 to 1.0.10. The release binaries embed their trusted roots through this crate, and 1.0.7 still trusted emSign ECC Root CA - G3, which browsers and operating systems have distrusted after eight of its intermediate CAs were found to have recoverable private keys (October 2026) (#80). The practical risk is low, since cameras mostly present self-signed or private-CA certificates, but an attacker on the network path could have presented a certificate issued under those intermediates. A test now checks the locked version.

### Changed
- The MCP server is now an optional Cargo feature, `mcp`, on by default (#77). Release binaries are unchanged. `cargo install --git https://github.com/Hex29A/vapx --no-default-features` builds a CLI-only binary, about 2 MB smaller (5.2 MB instead of 7.1 MB, x86_64 Linux release profile); `vapx mcp` in such a build says that it was compiled without MCP support. CI builds, tests and lints the CLI-only variant too.

## v0.29.0

### Added
- `vapx mcp` is now the recommended MCP server (#60, closes #61): the README has a migration section for users of the Python vapx-mcp (same tool names and parameters; SSE is gone; HTTP needs a token) and a container example. A `Dockerfile` builds an image that runs `vapx mcp --transport http` as a non-root user with the config directory mounted at `/config` and no `VOLUME` over it, and CI builds it and calls `tools/list` with and without the token.
- `VAPIX_CONFIG` (the Python server's name) works as an alias of `VAPX_CONFIG`, and `VAPX_MCP_ALLOWED_HOSTS` sets the extra accepted Host values of `vapx mcp --transport http`.
- `vapx mcp` has 15 tools for features of the CLI that the Python vapx-mcp server never had (#59, part of #61): `firmware_status`, `firmware_check`, `firmware_upgrade` (needs `confirm: true`), `param_get`, `param_set` (explicit keys only, protected groups refused), `imaging_get`, `imaging_set`, `fleet_health`, `security_audit`, `backup_params`, `diff_params`, `cert_list`, `stream_urls` (no credentials in the URLs), `selftest` and `zipstream_status`. Secrets in parameter values are shown as `[redacted]`. Factory default, passwords, users, SSH accounts, network settings and enrolment stay CLI-only. The README lists every tool, read or write.
- `vapx mcp` has all 78 tools of the Python vapx-mcp server (#58, part of #61): the write tools (PTZ, I/O, lights, overlays, privacy masks, view areas, stream profiles, MQTT, day/night, motion detection, NTP and time zone, geolocation, capture mode, audio, analytics producers, guard tours, siren, Clear View, ACAP start/stop/restart), `snapshot_all`, `poll_events`, `export_recording` and `reboot_camera`. Arguments are validated against the tool schemas before a camera is called. Tools carry read-only/destructive annotations, and disruptive ones say so in their description. `reboot_camera` is sent once, like `vapx fw reboot`. `export_recording` only writes plain file names under `$VAPX_MCP_EXPORTS_DIR`.
- `cameras.yaml` accepts `mask_rotation` and `mask_mirror` per camera, used by `vapx mcp` to convert privacy mask polygons.
- **`vapx mcp`**, an MCP server inside the CLI (#57, part of #61). It serves over stdio or Streamable HTTP (`--transport http --bind <addr:port>`), with a bearer token from `VAPX_MCP_TOKEN` required for HTTP (`--insecure-no-auth` to opt out; no default bind address). This first step has the 37 read-only tools of the Python vapx-mcp server under the same names, parameters and descriptions. Write tools, CLI-only features and the switch-over follow in #58 to #60.
- Shared by the CLI and the tools: `vapix::params` (parse and diff), `vapix::streamurl`, the audit and fleet health reports, and ZipStream parsing moved into the library.
- `vapix` library functions for the tools: system and audit log, date/time and NTP info, geolocation, orientation, capture modes, stream profiles, privacy masks, guard tours, siren, Clear View, analytics producers, light control, motion detection, day/night, audio devices, structured user and I/O port lists, a filtered recording list and recording export properties. ACAP application listings now also carry `license_name`, `signature`, `config_page` and `resources`.
- `vapx reboot <camera>` is a top-level alias for `vapx fw reboot` (#55).

### Fixed
- `vapx cert self-sign`, `cert csr` and `cert remove` work on AXIS OS 12 and 13, through the certificate REST API (#72). Cameras without that API are still asked through the legacy one. `self-sign` takes `--alias` (default: the common name), `--key-type` and `--keystore`; the camera makes the key pair, and the stored certificate is shown. `csr` now makes the request for the key of an existing certificate (`--alias`; `--cn`, `--org` and `--country` replace its subject when given), because the REST API has no call that makes a key and a request in one step; the legacy API still does, and still needs `--cn`. `remove` looks in both collections, says which one it removed from, and refuses an alias that exists in both until `--kind certificate|ca` is given. Subject alternative names are not supported yet. The write calls follow the API description and are tested against recorded-style stand-ins; confirm them on a test camera before relying on them.
- `vapx cert list` and `vapx cert info` (and the MCP tool `cert_list`) work on AXIS OS 12 and 13, where `certificate.cgi` no longer exists. They use the certificate REST API `/config/rest/cert/v1` and fall back to the old API only when the camera has no REST one. The list now shows subject, issuer, validity, serial and whether each certificate has expired, for server/client and CA certificates, plus the keystores; `cert info --id <alias>` adds the PEM text. `cert self-sign`, `cert csr` and `cert remove` followed in #72.
- Log messages (such as `WARN Retryable error`) go to stderr instead of stdout, so they no longer end up in the JSON a command prints (`vapx ... | jq`) or in the stdio stream of `vapx mcp` (#59).
- `vapx fw reboot` no longer prints `WARN Retryable error` / `Retry 1/2` on a successful reboot. Reboot and factory default are now sent exactly once: a connection that closes or times out after the request went out counts as accepted, since a rebooting camera drops the connection before it replies. Before, the retry could reboot the camera a second time (#55).
- `vapx fw reboot --wait` first checks that the camera really goes down, polls quietly, and reports `Camera back online after N s`. If the camera keeps answering for 30 s it reports that the reboot may not have started (#55).
- `vapx ... | head` no longer ends in `Aborted` (SIGABRT) when the reader closes the pipe early. vapx now restores the default SIGPIPE behaviour on Unix and stops quietly, like other command-line tools (#52).

### Changed
- Release builds unwind on a panic instead of aborting (`panic = "abort"` is gone from the release profile). In `vapx mcp` a panic inside one tool call is now answered as an error for that call, as the server already intended, and the server keeps running for the other cameras and clients; before, it took the whole process down. The binary is a little larger.
- `vapx fw factory-default` asks for confirmation (type `yes`) and refuses to run without a terminal unless `--yes` is given (#55).
- The README header matches vapx.29a.se: logo, the same one-line description and a link to the site.
- The README opens with three short demos: adding a camera with `vapx config add`, `vapx info` with its default output, and a sensor round (system readiness, temperature, day/night, API discovery).

## v0.28.2

### Security
- Dependency update: `quinn-proto` 0.11.14 → 0.11.19 (high) and `rustls` 0.23.40 → 0.23.46 (medium), which closes the two open Dependabot alerts. No code changes.

## v0.28.1

### Changed
- The install scripts end with `Next: vapx info <ip> -u root -p <password>` instead of `vapx config add`, so the first thing suggested is a quick test against a camera. It matches the new "Test a camera" box on vapx.29a.se.

### Site
- vapx.29a.se has a "Test a camera" box: IP, user and password build a ready `vapx info` command, quoted for sh or PowerShell after the selected tab. Nothing typed leaves the page.
- Copy buttons work where `navigator.clipboard` is missing (iOS in-app browsers such as Telegram's).
- The dome logo from #45 is on main, and unknown paths answer 404 instead of 500.

## v0.28.0

### Added
- **`vapx ssh status` shows how SSH logins work on the device**: `firmware` (the AXIS OS version) and `login`, which is `root` before AXIS OS 11.5 (SSH as root only), `root+accounts` on 11.5 to 11.x, and `accounts` from 12.0, where root can no longer log in over SSH. The boundaries are the ones Axis documents for ACAP development.
- **SSH accounts on AXIS OS 11.5 to 11.x**: the `users` commands now use the `v1` beta account API (`config/rest/ssh/v1beta`) when a device reports that but not `v2`, taking the path from the device's own discovery answer. Same operations and fields as `v2`, which is still preferred when both exist. Verified on devices only for the `v2` path (12.11, 13.1); the `v1` choice is unit-tested against the discovery answer of a P3245-LV on 11.11.

### Changed
- On a device without an account API, the `users` commands now say that SSH there logs in as root only and point to `vapx ssh enable` and the root password, instead of only "no SSH account API v2".

## v0.27.0

### Added
- **Install scripts**: `install.sh` (Linux, macOS) and `install.ps1` (Windows) pick the right release binary, verify it against `SHA256SUMS`, and install to the user's own directory without sudo or admin. The same command updates; `VAPX_VERSION` pins a version, `--uninstall` / `VAPX_UNINSTALL` removes it. See "Install" in the README.
- **macOS and Windows binaries** in every release: `aarch64-apple-darwin`, `x86_64-apple-darwin` and `x86_64-pc-windows-msvc`. On Windows there are no Unix mode bits, so `cameras.yaml` is not chmod-ed; it lives under the user profile, whose default ACL already limits it to the user.
- **vapx.29a.se**: a small landing page, and the short install URLs `vapx.29a.se/install` and `vapx.29a.se/install.ps1`. They serve the scripts from the latest GitHub release, so what gets piped into a shell is exactly what was tagged. Source in `site/` (a Cloudflare Worker).
- **Homebrew**: `brew install hex29a/tap/vapx` (macOS and Linux). Release CI regenerates the formula in Hex29A/homebrew-tap from `SHA256SUMS`.
- **`SHA256SUMS`** published with each release, covering all binaries and both install scripts.
- **LICENSE** file (MIT, as `Cargo.toml` already declared).

### CI
- gitleaks scans the full history before anything is built for release.
- Pull requests now build on Windows and macOS too, and shellcheck `install.sh`, so platform breakage shows up before a tag.

## v0.26.0

### Added
- **`vapx ssh status | enable | disable`** and **`vapx ssh users list | add | passwd | remove`**: switch the SSH service on or off and manage SSH accounts. The service switch is the parameter `root.Network.SSH.Enabled`. Accounts go through the Device Configuration REST API `config/rest/ssh/v2/users`, because the old `ssh.cgi` has no user methods — so account management needs a device that reports `ssh.v2` (Axis documents SSH Management as added in November 2024; the exact AXIS OS release is not stated). `ssh status` lists the API versions the device reports (`account_api`), and the `users` commands stop with a clear message if `v2` is missing. The service switch falls back to `ssh.cgi` (`getSshInfo` / `setSshConfiguration`) if the parameter is rejected. The password is sent in the JSON body, never in the URL, and request bodies are not logged. Account names are restricted to `a-z A-Z 0-9 _ - .` since they become a URL path segment. Written against a Q1726 on AXIS OS 12.11; `ssh status` and `users list` read correctly on M3128-LVE and M2035-LE (12.11) and Q3556-LVE and M2035-LE (13.1). Devices answer discovery with the version keys at the top level (`{"v2": {...}}`), not under `ssh` as the documentation shows, and both shapes are read. On AXIS OS 9.80, which has no account API, the `users` commands say so instead of a bare HTTP 404, and `passwd` or `remove` of an account that does not exist says that. Tried end to end (add, list, passwd, remove) with a throwaway account on a Q3556-LVE (13.1) and an M3128-LVE (12.11). `status`, `enable` and `disable` also verified on 11.11 (P3245-LV, which reports only the `v1` beta account API, so `users` refuses), 10.12 (M1137) and 8.40 (Q6154-E). The `ssh.cgi` fallback has not been needed on any tested release and is verified only against a mock. See "SSH: firmware support" in the README.

### Fixed
- **Digest authentication now works for `PATCH` and `DELETE`, and for paths outside `/axis-cgi`.** The auth layer knew only `GET` and `POST` and silently sent everything else as `GET`, and it computed the Digest response for the URI `/` whenever the path did not contain `/axis-cgi` — which would have made every `config/rest/...` call fail with 401 over HTTP.

## v0.25.0

### Added
- **`vapx config remove <name>`** (aliases `delete`, `rm`): decommission a camera in one step — its entry, every group that lists it, the comment lines that belong to it, and its keyring secret. Removing a camera was the one config edit still done by hand, and hand-editing is where a stray indent silently breaks the file for every other camera. Comments directly above an entry describe *that* camera ("ny 2026-07-06, flyttas till .22 vid driftsättning"); left behind they document something that no longer exists, so an unbroken run of them goes with the entry — a comment separated by a blank line reads as a section heading and stays. A group left with no members is written as `group: []`, which YAML would otherwise read as null. Destructive, so it asks for the camera name back before writing, and refuses to run without `-y` when there is no TTY. Same guarantees as the other config writes: re-parsed before replacing the original (exactly one camera gone, every other camera and group membership intact), atomic, backed up, chmod 600.

## v0.24.0

### Added
- **`vapx config group list | add | remove`**: manage group membership from the CLI. `add_to_group` already existed but was reachable only through `vapx enroll --to-group`, so putting an existing camera into a group meant hand-editing YAML — the same gap `config rename` closed for names. `add` refuses a camera that is not in `cameras.yaml` (a group of names that resolve to nothing is worse than an error) and a group that does not exist; `remove` is idempotent. Removing the last member writes `group: []` rather than a bare key, which YAML would otherwise read as null and the config would refuse to parse.

## v0.23.0

### Added
- **`vapx config rename <from> <to>`**: rename a camera and update every group that references it, in one step. The name `enroll` derives (`p1447-le-000006`) is always provisional — real names describe where a camera is — and renaming previously meant hand-editing YAML. Same guarantees as the other config writes: validated by re-parsing (camera count, group membership and ordering must be preserved), atomic, backed up, chmod 600, comments intact. A camera whose name merely *contains* the old one is left alone.
- **`vapx user list --all`**, and role-group filtering by default: AXIS OS 10.x and older return all ~169 system groups, which buried the five that describe access. The default output now shows only role groups, with a note on stderr; `--all` restores the full listing. Newer firmware is unaffected.

### Fixed
- **A camera older than AXIS OS 9.50 now says so.** `systemready.cgi` does not exist below 9.50, and the resulting 404 surfaced as "Could not reach \<host\> — HTTP 404", which blames the network for what is really firmware age. The error now names the 9.50 requirement and points at `vapx user add --initial` as the manual path. Genuine connection failures are unchanged.

## v0.22.0

### Added
- **`vapx enroll <host>`**: set up a factory-default camera in one step — detect that it needs setup, generate a password that satisfies the device's own policy, create the initial administrator account, verify the login works, derive a config name from model and serial, and write the entry to `cameras.yaml`. Verified end-to-end against a factory-defaulted M1137 Mk II (AXIS OS 12.11.77).
  - `--name` to choose the config key, otherwise derived as model plus serial tail (`m1137-mk-ii-f09697`), with collision fallback to the full serial.
  - `--to-group` to file the camera in an existing group. Without it the camera joins no group: a group is a target for `vapx batch`, and a freshly enrolled camera is usually still on the bench. A non-existent group is refused *before* the camera is touched, since the account cannot be created twice.
  - `--role` (default `admin`) always includes PTZ — the initial account is documented as requiring Administrator with PTZ on every generation.
  - `--account` (default `root`): AXIS OS older than 11.5 accepts no other name for the first account, and the version cannot be read before that account exists.
  - The password is **masked by default**. Use `--reveal` to print it, or `--out <file>` to write the full result to a 0600 file. If the config write fails, the credentials are still reported — the camera is never left with a password nobody has.
  - `--dry-run` reports the device state, policy and plan without touching camera or config.
  - **Firmware support**: verified end-to-end on both sides of the 11.5 boundary — AXIS OS 12.11 (M1137 Mk II), 11.11 and 10.12 (P1447-LE), each factory-defaulted and enrolled from scratch. The 10.12 run confirms the stricter pre-11.5 rules for the initial account (`root`, Administrator with PTZ, no `comment`) are satisfied. Below AXIS OS 9.50 enroll cannot work at all, since `systemready.cgi` does not exist. See "Enroll: firmware support" in the README.
- **`vapx systemready <host>`**: readiness and factory-default state, over the one VAPIX endpoint that answers **without credentials**. Reports `needsetup` (no initial account yet) and `passphrasepolicy`. `--until-ready` polls while a camera boots; `--after-bootid` waits for a *different* boot, because a camera told to reboot keeps answering "ready" for several seconds before it goes down.
- **`vapx user add --initial`** (primary group `root`, for the first account on a factory-default device) and **`--strict-pwd`** (enforce the VAPIX password standard).

### Fixed
- **`-u`/`-p` bypassed the `cameras.yaml` lookup**: supplying credentials made `credentials::resolve` return before the config was consulted, so a configured camera *name* was resolved as a DNS hostname instead of its host. `vapx info m1137 -u x -p y` failed with a DNS error. The config is now consulted first; explicit flags still override the stored user and password — they override the credentials, not the address.

### Security
- **`pwdgrp.cgi` writes now go in the request body, not the URL.** Creating or updating an account put the password in the query string, where it lands in the camera's access log and in any error message that echoes the URL. Axis documents this explicitly: "It is not advisable to create user access data in the URL." `add` and `update` now POST form-encoded; only the field *names* are logged.

## v0.21.4

### Fixed
- **`vapx config add` wrote the camera into the wrong section and corrupted the config**: the entry was inserted immediately before the `groups:` line, but the template written by `vapx config init` has a `profiles:` section between `cameras:` and `groups:`. The new camera therefore landed inside the `profiles:` block, directly after a flow mapping, and the file stopped parsing — `vapx config check` reported `CONFIG_INVALID` and every subsequent command lost all cameras. Configs without a `profiles:` section happened to escape this.

### Changed
- **Config writes are now safe by construction** (`src/config/writer.rs`): the entry is placed at the end of the `cameras:` block, the edited document is re-parsed *before* it replaces anything (an edit that would not parse, or that would drop an existing camera, is refused and the file is left untouched), the write lands atomically via a temp file in the same directory, the original is kept as `cameras.yaml.bak`, and the config is chmod 600 — it holds passwords in plain text. Comments and camera order are preserved, so hand-maintained notes in the file survive.
- **`config add` warns when no password is given**: such an entry is unusable. (At the time this shipped, it also made the vapx-mcp server refuse the whole config. That is no longer the case — since vapx-mcp v1.8.2 the bad entry is skipped and the remaining cameras load normally.)

## v0.21.3

### Fixed
- **Storage health/info fell back to a method that omits sizes** (#37): when `disks/properties.cgi` returned 404, both fallback paths used the modern JSON `listDisks`, which drops `totalsize`/`freesize` on some AXIS OS 12.x firmware — so the fields were silently missing. They now use the classic `disks/list.cgi` XML endpoint, which does carry them. Verified against two cameras on AXIS OS 12.11.37.
- **`log report` timed out over WAN links** (#38): a server report runs to several hundred KB and took 30-35s to generate and download, against the general 10s timeout. The default for `Report` is now 120s; `--timeout` still overrides.

## v0.21.2

### Fixed
- **MQTT event publication sent the wrong params shape**: `configureEventPublication` expects `eventFilterList` (and the other config fields) directly under `params`, but v0.21.1 wrapped them in a `params.eventPublicationConfig` object, so cameras responded `VAPIX error 2103: Required parameter missing: params.eventFilterList`. The config object is now passed directly as `params`. Verified end-to-end against a live AXIS camera: `--add` / `--clear` succeed and the filter round-trips through `getEventPublicationConfig`. (Note the API asymmetry: the read method nests the config under `eventPublicationConfig`, the write method does not.)

## v0.21.1

### Fixed
- **MQTT event publication used the wrong VAPIX method**: `vapx mqtt events <host> --add/--remove/--clear` POSTed `method: "setEventPublicationConfig"`, which all cameras reject with `VAPIX error 2102: Method not supported`. The correct method is `configureEventPublication` (same endpoint/params; the read method `getEventPublicationConfig` was already correct and is unchanged).

## v0.20.0

### Changed
- **Centralized `CameraArgs`**: All camera-connection flags (`host`, `-u`, `-p`, `-k`, `--port`, `--plain`, `--timeout`) now come from one shared `clap::Args` struct in `cmd/mod.rs`. As a side effect, `clip`, `viewarea`, `signedvideo`, and `mqtt` now support `--plain` output.
- **Output consolidation**: Introduced `format::output(data, plain)` to replace repeated plain/JSON branches across `storage`, `rule`, `cert`, `overlay`, `fw`, `info`, and `streamstatus`.
- **Parameter parsing reuse**: `storage` and `param list` now share the `param_to_json()` parser.
- **Internal cleanup**: Extracted multipart-body helpers in `client.rs` (deduplicating three upload methods); decomposed the large `fw` and `audit` command handlers into focused functions.
- **Removed unused `thiserror` dependency** (the codebase uses `anyhow` throughout).

### Added
- **`vapx mqtt events` filter management**: `vapx mqtt events <host>` still shows the event publication config; passing `--add <topic>` (repeatable), `--remove <topic>`, and/or `--clear` now performs a read-modify-write that changes only `eventFilterList` (other fields like `topicPrefix`/`appendEventTopic` are preserved). `--add` is idempotent on `topicFilter`, with `--qos` (0-2) and `--retain` (none|property|all). Backed by a new `setEventPublicationConfig` call in `vapix/mqtt.rs`. Enables Axis Object Analytics events to actually be published to MQTT (Axis only starts publishing once a filter is set).
- Offline unit-test coverage for error sanitization, value encoding, parameter parsing, and TLS-default behavior.

## v0.19.0

### Security
- **TLS verification secure by default**: `verify_ssl` now defaults to `true` for HTTPS connections (previously `false`). A warning is printed when certificate verification is disabled. Use `-k`/`--insecure` per command, or `verify_ssl: false` in `cameras.yaml`, to opt out. **Behavior change**: HTTPS cameras with self-signed certificates now require `-k`/`--insecure` or `verify_ssl: false`.
- **Sanitized firmware/clip error responses**: Error bodies from multipart upload endpoints (`fw upgrade`, `clip upload`) are now passed through `sanitize_error_body()` like all other endpoints, stripping raw HTML/server internals from error output.
- **Missing env-var warning**: Unset `${VAR}` references in `cameras.yaml` now log a warning instead of silently substituting an empty string (which could create empty passwords).

### Changed
- **Replaced unmaintained `atty` dependency** with `std::io::IsTerminal` (Rust standard library), resolving RUSTSEC-2021-0145.

## v0.18.0

### Fixed
- **Firmware upload: preemptive auth**: Digest authentication now probes with an empty request before sending the firmware body, eliminating the double-upload that caused 50 MB uploads to take ~128s and timeout. Upload time is halved (closes #33).

### Added
- **`fw_timeout` config field**: Per-camera `fw_timeout` in `cameras.yaml` overrides the general `timeout` for firmware operations. Default firmware timeout increased from 120s to 300s (closes #34).
- **Firmware upload progress bar**: `vapx fw upgrade` now shows a byte-progress bar with transfer speed instead of a spinner during upload (closes #35).
- **`--auto-commit` flag**: `vapx fw upgrade --wait --auto-commit` automatically commits firmware after the camera reboots successfully, eliminating the manual `vapx fw commit` step. Requires `--wait` (closes #36).

## v0.17.2

### Added
- **`enabled` flag**: Cameras in `cameras.yaml` now support `enabled: false` to skip them in `batch`/`watch`/`health` without removing them from the config. Defaults to `true` for backward compatibility (closes #31).
- **Config reference table**: README now includes a complete field reference table for `cameras.yaml` (`defaults`, per-camera fields, `profiles`, `groups`). The `vapx config init` template has been expanded with all fields commented out and annotated (closes #32).

## v0.17.1

### Fixed
- **`stream nexus` removed**: The `vapx stream nexus` subcommand has been removed. Device Data Hub (`ws-data-stream`) is a pub/sub data system, not a video streaming endpoint — the URL always returned HTTP 400 (closes #29).
- **`selftest` test**: Fixed integration test to handle tracing output (WARN lines) that could pollute stdout and cause JSON parse failures.

### Changed
- **Shared helpers**: Extracted `resolve_cam` and `make_client` into `cmd/mod.rs`, replacing 8 duplicate implementations across storage, cert, rule, fw, overlay, clip, mqtt, and signedvideo modules (closes #27).
- **Shared `resolve_targets`**: Extracted duplicated group/camera resolution logic from batch, watch, and health into `cmd/mod.rs` (closes #28).
- **Discover hints**: All "not available on this camera" error messages now suggest `vapx discover` to check supported APIs (closes #30).

## v0.17.0

### Added
- **`stream nexus`**: Generate a Nexus (WebSocket video) stream URL — `vapx stream nexus <camera>` returns `ws://…/vapix/ws-data-stream?wssession=<token>&sources=video` with a fresh session token (closes #26). Use `--no-fetch-token` to emit a URL template with a `<TOKEN>` placeholder (no network call) for scripting and documentation. HTTPS cameras emit `wss://` automatically.

### Fixed
- **`streamstatus`**: No longer presents `param.cgi` stream-config parameters as if they were live statistics (fixes #25). The command now:
  1. tries `streamstatus.cgi` over HTTP,
  2. then `/vapix/ws-data-stream?sources=streamstatus` over WebSocket,
  3. finally falls back to `param.cgi root.Image.I0.Stream.*` with an explicit `note` clarifying that `0` means *unlimited*, not *no active streams*, and a `source: "param_cgi_fallback"` marker.
  Every response now includes a `source` field identifying which path produced the data.

### Changed
- Extracted shared WebSocket helpers (`get_ws_session`, `build_ws_url`, `build_nexus_url`) into `src/vapix/ws.rs`. `vapix events` now uses this helper.

## v0.16.2

### Fixed
- **`storage health` / `storage info`**: Fall back to `disks/list.cgi` data when `disks/properties.cgi` returns 404 (fixes #23). Cameras running AXIS OS 12.x (e.g. M3128-LVE) that don't support `properties.cgi` now return disk health data from `list.cgi` instead of errors.
- **`signedvideo status` / `enable` / `disable`**: Fall back to `param.cgi` (`root.SignedVideo` / `root.Properties.API.SignedVideo`) when `signedvideo.cgi` returns 404 (fixes #24). Cameras where the CGI endpoint is absent but signed video parameters exist now return status via param.cgi.

## v0.16.1

### Fixed
- **`storage recordings`**: Add `maxnumberofrecordings=1000` parameter so all recordings are returned, not just one. New `--max <N>` flag to control the limit.

### Changed
- **`info`**: Replace useless `WebURL` (always "https://www.axis.com") with `DeviceURL` showing the actual camera URL (e.g. `"http://192.0.2.10"`).

## v0.16.0

### Fixed
- **`clip`**: Rewrote to use the correct VAPIX Media Clip API.

### Changed
- **`clip list`**: Now reads clips from `param.cgi?group=MediaClip`.
- **`clip play` / `clip delete`**: Accept either a clip name or integer ID.
- **`clip upload`**: Field name is now the clip display name. Accepts `--name` to override.

### Added
- **`clip stop`**: New subcommand to stop any currently playing clip.

## v0.15.0

### Added
- **`clip`**: Audio clip management (list, play, upload, delete). New VAPIX module: `vapix/audio_clip.rs`.

## v0.14.0

### Added
- **`hw trigger`**: New subcommand to activate/deactivate I/O output ports via `io/port.cgi`. Supports `--state active|inactive|on|off` and `--pulse <ms>` for timed pulses. Port must be configured as output (`hw set --direction output`) before triggering.

## v0.13.1

### Fixed
- **HTML in error messages**: APIs returning 404 no longer dump raw HTML pages into JSON error output. The `VapixClient` now extracts the `<title>` text from HTML responses for clean error messages. Affects `viewarea`, `zipstream`, `signedvideo`, `storage health`, and any other command hitting unsupported APIs.
- **`ptz info` error handling**: Returns proper JSON error envelope when PTZ is disabled instead of raw text to stdout.
- **`zipstream` error detection**: Made case-insensitive ("Not Found" vs "not found") so error responses are correctly caught regardless of server response casing.

## v0.13.0

### Changed
- **`acap start/stop/restart/remove`**: Package name is now a positional argument instead of `--package` flag.
- **`ptz preset --save`**: New `--save` flag to save current position as a named preset.
- **`ptz query`**: Added `attributes` and `auxiliary` query types.

### Fixed
- **`storage list`**: Recordings now parsed via XML (roxmltree) instead of fragile text parsing.
- **`storage health`**: Added disk health subcommand for disk properties.
- **`hw show`**: Falls back to legacy `param.cgi` when `portmanagement.cgi` is unavailable.

## v0.12.0

### Added
- `streamstatus` — stream status and parameters
- `selftest` — device self-test (preview mode)
- `signedvideo` — signed video management (status, enable, disable)
- `zipstream` — ZipStream compression profiles (status, set)
- `viewarea` — view area management (list, get, set geometry)
- `mqtt` — MQTT client management (status, configure, enable, disable, events)

## v0.11.0

### Added
- `temp` — temperature sensor readings
- `daynight` — IR-cut filter mode
- `imaging` — image sensor settings (brightness, contrast, exposure, WDR)
- `light` — IR illuminator status and intensity
- `vmd` — video motion detection configuration
- `audio` — audio source configuration

## v0.10.1

### Fixed
- `storage list` fallback for cameras without modern disk API
- `fw check` argument handling
- `cert` and `rule` error responses
- `config path` XDG resolution

## v0.10.0

### Added
- `rule` — action rule management (list, info, enable, disable, remove, templates)
- `storage` — SD card and edge storage management (list, recordings, params)
- `health` — fleet health check (parallel, model/firmware/latency/issues)

## v0.9.0

### Added
- `log` — system/access log viewer
- `stream` — RTSP/MJPEG/snapshot URL builder
- `template` — desired-state parameter templates (create, apply, diff)
- `audit` — security posture audit
- `cert` — certificate management (list, self-sign, CSR, remove)
- `watch` — multi-camera event monitoring (threaded)
- `fw check` — firmware version comparison
- `diff --group-diff` — diff reference camera against entire group
- Output formats: `--format table|csv|yaml`
- Time-lapse snapshots: `snap --interval/--count`

## v0.8.0

### Added
- `discover` — API discovery
- `diff` — parameter diff between two cameras
- `backup` — parameter backup/restore
- `overlay` — text/image overlay management
- Progress bars for batch and firmware operations
- `--filter` flag for extracting specific JSON fields
- Config profiles (`--profile`)
- OS keyring secrets backend (`--features keyring`)

## v0.7.0

### Added
- `fw upgrade/commit/rollback/reboot/factory-default` — full firmware lifecycle
- `events` — real-time event streaming via WebSocket

## v0.6.0

### Added
- `batch` — run command on multiple cameras in parallel
- `mangen` — man page generation
- `config add` — add camera with connectivity verification

## v0.5.0

### Added
- `time` — NTP/timezone management
- `hw` — I/O port management
- `completions` — shell completions (bash, zsh, fish)

## v0.4.0

### Changed
- All commands output JSON envelope format (`{"status":"ok","data":{...}}`) for agent-friendly consumption.

## v0.3.0

### Added
- `pass` — password management
- `net` — network configuration (show, set)

## v0.2.0

### Added
- `ptz` — PTZ control (move, goto, preset, query, info)
- `param` — parameter management (list, get, set)
- `user` — user account management (list, add, update, remove)
- Retry with exponential backoff (3 attempts on 5xx/timeout)
- Per-command timeout defaults

## v0.1.0

### Added
- `info` — device identification
- `snap` — JPEG snapshot
- `fw` — firmware status
- `acap` — ACAP application management (list, start, stop, restart, remove)
- `config` — cameras.yaml management (path, check, list, init)
- Digest/Basic auth auto-negotiation
- cameras.yaml with environment variable substitution
- CI pipeline with cross-platform release builds
