# Changelog

Notable changes to `bsdkrun` and its SDKs. Roughly [Keep a Changelog][kac], and
[semantic versioning][semver] — with the caveat that this is 0.x, so a minor
may still change behaviour.

Entries before 0.10.0 were written from the git history after the fact, so they
describe what each release contained rather than what its notes said at the
time.

**The SDKs version independently of the CLI.** They talk to `bsdkrund` over
gRPC/GraphQL and gain features on their own schedule, so `bsdkrun 0.10.0` does
not imply `bsdkrun-sdk 0.10.0`. Each release below lists the SDK versions that
shipped alongside it.

[kac]: https://keepachangelog.com/en/1.1.0/
[semver]: https://semver.org/spec/v2.0.0.html

## [Unreleased]

## [0.12.7] — 2026-12-30

### Fixed

- **OpenBSD network start, this time with the change on board.** 0.12.6 was
  built before the virtio-net reset fix reached the `feat/pvh-boot` libkrun
  branch it builds from; 0.12.7 is built against that commit (2199bab2).

## [0.12.6] — 2026-12-30

### Fixed

- **OpenBSD network start.** The guest resets its virtio-net device while
  bringing the interface up; libkrun now stops the device worker on reset
  and keeps the backend for reactivation instead of leaving the device
  dead, so the terminal image reaches multi-user with networking and its
  agent answers. Socket-buffer-full writes on unixgram backends are
  retried on Linux (EAGAIN) as they were on macOS (ENOBUFS).

## [0.12.5] — 2026-12-29

### Added

- **OpenBSD terminal image.** A disk-backed OpenBSD/amd64 system with the
  base and comp sets, native packages (bash, git, GNU tar and friends) and
  the guest agent, built and verified from FFS by the `openbsd-amd64`
  release workflow beside the RAM-disk console, with a kernel that boots
  the disk profile with multi-user kernel statistics.
- **Pseudo-terminals for remote agent shells** in the OpenBSD guests.

### Fixed

- OpenBSD guest monitoring.
- Linux release binaries are rebuilt against the current `feat/pvh-boot`
  libkrun instead of a cached tree.

## [0.12.4] — 2026-12-21

- Boot OpenBSD 8.0 amd64 on Linux/KVM with `bsdkrun openbsd --cpus 4`.
  The RAM-backed guest supports 1–32 vCPUs, DHCP, DNS and guest agent
  commands. Releases include the kernel, FFS root image and native agent.
- FreeBSD amd64 images now build and load ZFS modules matching the guest kernel.

## [0.12.3] — 2026-12-20

### Added

- **Remote block disks (`ukdisk://`).** `--attach-disk ukdisk://HOST:PORT`
  attaches an Unkernel disk export to Linux, FreeBSD and NetBSD guests as a
  virtio-blk device, with the usual `:ro` and Linux `:/guest/path` suffixes.
  The host-side `unkernel-disk-mount` helper (on `PATH`) holds a single
  connection and presents a fixed-size raw device; closing its control pipe
  releases the mount even if libkrun exits the process. The URI is recorded
  verbatim (bracketed IPv6 included) and reconnected on stop/start. See the
  README for the security and interrupted-write caveats.
- **Externally managed networking and disks.** For embedding bsdkrun under
  another orchestrator: `BSDKRUN_EXTERNAL_NET` attaches the guest NIC to a
  caller-owned Unix socket (with `BSDKRUN_EXTERNAL_AGENT_PORT` for the agent
  forward), `BSDKRUN_EXTERNAL_ROOTFS` / `BSDKRUN_EXTERNAL_BSD_DISK` supply the
  root, `BSDKRUN_EXTERNAL_ROOT_OVERLAY` keeps a Linux virtio-fs root's writes
  on an ext4 overlay disk, and `BSDKRUN_MANAGED_DISKS` attaches several
  token-authenticated remote disks. `bsdkrun probe` advertises each feature.

### Changed

- **Default Linux kernel is 7.3.10** (from 7.3.5, via 7.3.8). On x86_64 the
  SMP build is selected, because the original 7.3.10 x86 image cannot
  enumerate libkrun's MP table.

### Fixed

- **Writes into an image rootfs stay inside it.** Injecting the agent and
  init now resolves each path component and refuses to follow a symlink out
  of the image, replacing a symlinked target instead of writing through it.
- **The ext4 root overlay survives reboots.** The agent strips stale
  `trusted.overlay.origin` handles from the upper layer before each mount,
  since they point at inodes of a previous virtio-fs session; metadata-only
  copies fail the boot rather than materialising as empty files.
- **BSD shutdown no longer hangs on a guest whose agent never started.**
  The poweroff request through the agent is now bounded.
- **Volume removal** force-removes read-only directories (Nix-built images
  ship `0555` trees), and images without `/nix` no longer trip the Nix
  store unlock.
- **CI: the Dagger fixture is pinned** (`docker:29.10.0-dind`, Dagger
  v0.21.12), connects straight to the engine socket inside the VM, and
  surfaces the first engine error instead of retrying for ten minutes.

## [0.12.2] — 2026-11-21

### Fixed

- **Linux guests delegate available cgroup v2 controllers to Docker.** Enable
  controllers in the parent hierarchy before binding the workload's subtree
  over `/sys/fs/cgroup`. Previously that subtree exposed no controllers,
  leaving nested containers without memory accounting files such as
  `memory.max`; TiDB failed during startup when probing them. The existing
  workload delegation is preserved, with controller setup checked before the
  bind mount.
- **GitHub Actions CI example authenticates Bun setup.** Pass the GitHub
  token through FluentCI to avoid unauthenticated GitHub API rate limits.

## [0.12.1] — 2026-11-20

### Fixed

- **Guest-formatted ext4 disks survive restart on macOS and Linux.** The
  formatter's optimized zeroout path could truncate a raw backing image by
  64 KiB. Its first mount still succeeded, but the next boot rejected ext4
  with "bad geometry", leaving Docker's image store on virtio-fs. Automatic
  formatting now disables discard and uses libext2fs's explicit-write
  fallback (`UNIX_IO_NOZEROOUT=1`); filesystem growth uses the same fallback.
  Existing filesystems are not reformatted. The live attach-disk test now
  checks image size, the actual ext4 mount and marker persistence across
  repeated restarts after in-guest formatting.

## [0.12.0] — 2026-11-20

ZFS volumes: a zpool on a sparse disk image that any Linux, FreeBSD or NetBSD
machine can hold, branched copy-on-write with `zfs clone`, and driven from
the CLI, the daemon and every SDK. The default Linux kernel moves to 7.3.5,
which carries OpenZFS. Around it, a run of guest-side fixes for what the
newest images and hosts changed underneath us.

### Added

- **`bsdkrun zfs`.** `create`, `ls`, `branch`, `attach`, `detach` and
  `destroy` manage volumes — one zpool each, on a sparse image under the
  state directory — and their branches, which are `zfs snapshot` + `zfs clone`
  datasets inside the pool: `bsdkrun zfs branch data feature` costs nothing
  and diverges on write. A pool is held by one machine at a time; a running
  holder blocks a second attach, a stopped one is displaced. `--zfs
  VOL[@BRANCH][:/mount]` on `linux`, `freebsd` and `netbsd` attaches at boot,
  `attach` on a stopped machine takes effect at the next start, and a branch
  can be attached to a running holder live. When no machine holds the pool a
  FreeBSD helper VM does the branching and destroying. NetBSD machines are
  prepared once with the kernel's own `zfs` and `solaris` modules; Linux
  guests get `zpool` from the image's package manager when it is missing
  (apk, apt-get with Debian's contrib, dnf, zypper, pacman). The daemon
  exposes it over gRPC and GraphQL, and the TypeScript, Python, Rust, Go,
  Gleam, Clojure, Elixir, Ruby and Scala SDKs each gain a `zfs` namespace.
  SDK versions shipping with it: `@bsdkrun/sdk` 0.8.0, `bsdkrun` (PyPI) 0.7.0,
  `bsdkrun-sdk` (crates.io) 0.5.0, `bsdkrun` (Gleam, Hex) 1.7.0,
  `io.github.tsirysndr/bsdkrun` (Clojars) 0.6.0, `bsdkrun_ex` (Hex) 0.7.0,
  `bsdkrun` (RubyGems) 0.7.0, `io.github.tsirysndr::bsdkrun` (Scala) 0.4.0,
  and the PureScript SDK's first 0.1.0.
- **Default Linux kernel 7.3.5**, built by vmlinux-builder with OpenZFS in
  the kernel, so a Linux guest needs only the userland. A machine restarts on
  the kernel it was first booted with, recorded per machine.
- **PureScript SDK.** Pipe-friendly, `Aff`-based, with the same streaming and
  transport behaviour as the others.

### Changed

- **`bsdkrun ci` runs composer projects on `php:8.4-cli-alpine`** — or the
  newer line a project's `require.php` asks for — with composer, unzip and
  mbstring set up in a first step, instead of `composer:2`, which tracks the
  newest PHP the day it is built (8.6 since 2026-11-19, which Laravel's
  session handler turns into a 500 on every request, and whose build dropped
  mbstring, without which PHPUnit does not start).
- **BSD guests take their clock from the host** when the agent comes up and
  the guest is more than two minutes off. libkrun gives the guest no RTC it
  can trust, and a NetBSD that boots with its image's build date fails every
  TLS handshake with "certificate is not yet valid".

### Fixed

- **A blank attached disk formats on images without e2fsprogs.** `docker:dind`
  dropped it with Docker 29, so a dagger run's `/var/lib/docker` disk stayed
  unformatted and dockerd silently landed on virtio-fs, where the engine
  died with "mount callback failed … read-only file system". The init now
  fetches a missing tool from the image's package manager (the same helper
  that fetches `zpool`), and only treats a disk as blank when its first 64 KiB
  are zero as well as `blkid` printing nothing — an image without blkid gave
  the same empty answer for a full disk.
- **Nix guests work on Linux hosts again.** Nix 2.36 skips its
  chmod-before-rename as root and creates its build directories with mode
  0000, counting on CAP_DAC_OVERRIDE; the unprivileged virtio-fs server has
  none. The bundled libkrun now renames a read-only directory it owns on the
  guest's behalf, and the init mounts a tmpfs on `/nix/var/nix/builds` when
  the rootfs is virtio-fs (outputs are built in `/nix/store` itself, so only
  scratch space moves).
- **Long dialogs in the web UI scroll inside the modal** instead of
  overflowing it.
- The daemon's own test suite finds `bsdkrund` under cargo 1.100's new
  target layout, and the workspace is clippy-clean under Rust 1.100.

## [0.11.4] — 2026-08-20

Dagger runs locally: `bsdkrun ci` detects a module and runs it in a microVM
with its own Docker daemon. Getting there uncovered one defect wearing three
faces — anything needing a real filesystem cannot live on the guest's
virtio-fs rootfs — which is fixed for plugin chroots, dockerd's sockets and
docker's own image store alike.

### Added

- **Dagger support.** `bsdkrun ci` detects a dagger module (`dagger.json`,
  and the 1.0 line's `dagger.toml` / `dagger-module.toml`, or a `.dagger/`
  directory) and runs it: a microVM with a Docker daemon, the dagger CLI, the
  engine pulled with retries, and a function called — `ci`, `test`, `build` or
  `all` by default, or `--dagger-call NAME`. A tangled workflow can ask for
  the same environment with `engine: dagger`, where each step is a function
  name rather than a `dagger call` line. New `dagger` flavor (dind + CLI,
  `DAGGER_VERSION` overridable) for a VM that starts ready.
- **`bsdkrun ci` reports the wall time of a run.** The last line says how many
  workflows ran, how many failed, and how long the whole thing took —
  measured from before the first VM boots, so it is comparable with what a
  hosted CI would have charged you in minutes.

### Fixed

- **Dagger's Docker daemon gets filesystems that behave.** Three symptoms,
  one cause: the guest's rootfs is virtio-fs, and a passthrough filesystem
  neither takes a bound unix socket (dockerd died with `listen unix
  /var/run/docker/libnetwork/….sock: bind: permission denied`) nor carries an
  overlay (docker's snapshotter died with `.dockerenv: read-only file
  system`). The runtime directory is now a tmpfs and `/var/lib/docker` a
  virtio-blk disk — shared between runs under a lock, so it caches the engine
  image and halves the second run.
- **A version bump no longer breaks every run until the release exists.** The
  guest agent is fetched from the tag matching `CARGO_PKG_VERSION`, so a
  source build sitting at a just-bumped version failed to boot anything with
  a 404 for its agent. It now falls back to the newest published release,
  saying so, with `BSDKRUN_AGENT_VERSION` to pin one deliberately.

## [0.11.3] — 2026-08-19

`bsdkrun ci` grows a server and a debugger: it can stand in for a spindle
deployment, and `--sh` hands you the microVM a workflow ran in instead of
its log. Plus the OCI extraction and container-chroot fixes those two turned
up along the way.

### Added

- **`bsdkrun ci run --sh` drops you into the CI microVM.** When the workflow
  ends — pass or fail — the machine is kept and an interactive shell opens
  inside it, in the workspace, with the run's environment: the same image and
  state the failing step saw, instead of a guess at reproducing it. Exiting
  the shell destroys the VM (`--keep` keeps it). `--shell` and `--ssh` are
  aliases; without a terminal on stdin the run leaves the machine up and
  prints how to attach rather than blocking. The shell carries the
  environment the last step ended with — a run that installs a toolchain and
  exports its PATH hands you a machine where that tool is found — captured
  from the step's own shell rather than reconstructed. `--sh=JOB` picks one
  job out of a multi-job run (prefix or substring); the rest run untouched,
  and the run continues when the shell exits.
- **`bsdkrun ci serve` can be your spindle.** Built with
  `BSDKRUN_CI_SPINDLE=1`, it serves spindle's full API — `sh.tangled.owner`,
  `ci.queryPipelines` / `getPipeline` / `subscribePipelineLogs` /
  `triggerPipeline` / `cancelPipeline`, `repo.{add,remove,list}Secret*`, the
  `/events` stream and the `/logs/...` stream — reading spindle's own
  `SPINDLE_SERVER_*` configuration and its SQLite schema. The XRPC handlers,
  service auth, ACL, storage and log format are spindle's own code imported
  from `tangled.org/core`; what bsdkrun replaces is the `models.Engine` seam,
  so workflows run in libkrun microVMs — no qemu, no cgroups, no Docker
  daemon. Work arrives the way it does on spindle: a push on any known knot
  (`sh.tangled.git.refUpdate`, `skip-ci` honoured), a repo assignment on the
  jetstream firehose (`sh.tangled.repo` naming this hostname), or
  `triggerPipeline`. Pull-request pipelines from `sh.tangled.repo.pull`
  records and the embedded tap relay are not implemented yet. See
  ci/README.md § Self-hosting a spindle. `/` serves spindle's own greeting —
  ascii art and text, byte for byte — with `SPINDLE_SERVER_MOTD_FILE` to
  replace it.

### Fixed

- **Chrooted plugin and per-step-image containers no longer trip over
  overlayfs.** Over a virtio-fs lower, overlayfs can mount populated and still
  refuse writes that need a copy-up (`can't create …: Not supported`), which
  broke Tekton's per-step images on x86_64 while leaving argv-only plugins
  working. The mount is now accepted only if the merged root has content *and*
  takes a file in *both* directories a step writes to (`/tmp` for its script,
  `/etc` for resolv.conf); otherwise the rootfs is copied into tmpfs, and the
  substitution is announced. `BSDKRUN_CI_NO_OVERLAY=1` forces the copy path,
  which is how it is tested on hosts where the overlay works.
- **Plugin containers get working DNS.** A chroot-executed Drone/Woodpecker
  plugin has its own `/etc`, and a missing `resolv.conf` there makes Go's
  resolver fall back to localhost — the failure reads `lookup <host> on
  [::1]:53: connection refused`, which looks like an outage and is not one.
  The guest's resolver configuration is now copied through symlinks, and a
  nameserver is derived from the default route when that yields nothing.
  (The x86_64 instance of this turned out to be the overlay defect above —
  the write of resolv.conf itself was failing — but the hardening stands.)
- **OCI opaque whiteouts no longer delete their own layer's files.** An
  `.wh..wh..opq` marker hides what the layers *below* put in a directory, but
  whiteouts were applied after the layer was unpacked, so a layer that empties
  a directory and refills it — which is routine — lost its own contents. The
  visible symptom was a guest reporting `can't execute '/bin/x': No such file
  or directory` for a binary that had just been extracted, on images whose
  amd64 variant carries the marker while arm64 does not (`plugins/download`).
  Whiteouts are now read from the layer's listing and applied before it is
  unpacked, and marker files never reach the guest.

## [0.11.2] — 2026-08-19

The CI runner stops translating around the ecosystem and starts running
it: real GitHub Actions, Buildkite plugins, Drone and Woodpecker plugins,
CircleCI orbs, Tekton catalog tasks — and Jenkins running itself when a
Jenkinsfile is a Groovy program rather than a structure.

### Added

- **GitHub Actions `uses:` steps execute for real.** A genuine actions
  runner for JavaScript and composite actions: action.yml fetched and
  parsed at plan time, the action cloned into the guest at its ref, a node
  runtime provisioned once per job, and the real Actions protocol
  throughout — `INPUT_*` with expression-aware defaults, GITHUB_ENV /
  GITHUB_PATH / GITHUB_OUTPUT command files persisting across steps, and
  run-time resolution of step outputs. Container actions and pre/post
  hooks are refused visibly. Verified by running the actual
  oven-sh/setup-bun@v2 end to end.
- **Tekton catalog tasks resolve, and per-step images run.** A `taskRef`
  the checkout does not carry is fetched from the tektoncd catalog (by
  version from the catalog repo, newest via Artifact Hub) the way the hub
  resolver would, with array params expanding into argv elements. Steps
  declaring an image other than the VM's now chroot into their own pulled
  rootfs over the shared workspace instead of being announced as
  unsupported.
- **CircleCI orbs expand for real** — orb source is fetched from the
  registry at plan time and expanded with full parameter substitution:
  orb jobs become jobs (executor resolved to the VM image), orb commands
  inline their steps, `when`/`unless` conditions (scalar, equal, and, or,
  not) are evaluated from resolved values. Cache/workspace/artifact steps
  are visible no-ops; unfetchable orbs degrade to visible skips.
- **Drone plugins execute for real, daemon-less** — the plugin image's
  rootfs is pulled host-side (new `bsdkrun image pull --json` verb),
  mounted read-only into the guest, overlaid writable, and the entrypoint
  chroot-executed with Drone's PLUGIN_* settings flattening, the workspace
  bound at /drone/src. Scratch-plus-one-binary plugin images work; daemon
  plugins fail inside with their own error. Woodpecker settings steps ride
  the same path, with `CI=woodpecker` and `CI_*` identity alongside the
  drone-compatible `PLUGIN_*`/`DRONE_*` set.
- **Buildkite plugins execute for real** — cloned at their ref, configured
  through Buildkite's own BUILDKITE_PLUGIN_* env flattening, hooks wrapped
  around the command in the agent's order (environment sourced,
  pre-command, command, post-command with exit status preserved).
- **Jenkins runs itself when translation is not enough.** Scripted
  pipelines, script blocks and plugin steps execute under Jenkinsfile
  Runner — a real headless Jenkins assembled in the guest (pinned war,
  plugins resolved by the official plugin manager, the repo's plugins.txt
  honored). Structural pipelines keep the fast translation path.
- **Project detection: CI with no config at all.** When a repository has no
  recognizable CI configuration (or `--detect` forces it), `bsdkrun ci`
  detects the project — go, rust, nodejs, bun, deno, python, ruby, php,
  elixir, gleam, zig, clojure, dotnet, crystal, haskell — and generates and
  runs a workflow on the fly, announcing the detected language, marker and
  every step before anything boots. Tests run before the build, and steps
  that would fail vacuously are only generated when their subject exists.
  Providers live one-per-package under `ci/project`, mirroring pack's
  structure.

- **Deploy detection from secret names.** A generated workflow gains a
  deploy step when the injected secrets name a target — RAILWAY_TOKEN,
  FLY_API_TOKEN, CLOUDFLARE_API_TOKEN, VERCEL_TOKEN, NETLIFY_AUTH_TOKEN,
  DENO_DEPLOY_TOKEN, KOYEB_TOKEN, HEROKU_API_KEY — first match wins,
  runners-up are announced, and `--dry-run` makes the step announce the
  exact command instead of running it. Generated workflows only: a
  committed CI config already says what it deploys. One target per file
  under `ci/project/deploy`.

### Fixed

- **Steps no longer run login shells.** The guest agent already hands every
  exec the image's ENV (toolchain PATHs included), and `-l` made
  /etc/profile *reset* PATH — golang:alpine's `go` vanished from steps
  while plain execs saw it. The prepare step also republishes the exec
  environment into /etc/profile.d for anyone shelling into a kept VM.

## [0.11.1] — 2026-08-19

CI grows outward: the major platforms' configs run locally, secrets reach
every surface, and one example per platform holds it all to account on CI.

### Added

- **Foreign CI platforms run locally.** `bsdkrun ci` now translates and runs
  GitHub Actions (plus Forgejo/Gitea), GitLab CI, Woodpecker, Drone,
  CircleCI, Buildkite, Semaphore, Jenkins (declarative pipelines,
  via a structural parser — scripted Groovy is refused, not mistranslated),
  Azure Pipelines, AWS CodeBuild (the runnable half of CodePipeline),
  Tekton and Travis configs in microVMs — auto-detected from
  their well-known files, or forced with `--platform`. Jobs translate
  (images, env, ordering, platform identity variables); what cannot
  translate becomes a visible skip, and non-Linux jobs are skipped outright.
- **Secrets for CI runs.** `--secret KEY[=VALUE]`, `--secrets-file`, and an
  auto-loaded (gitignored) `.tangled/secrets.env` inject environment variables
  into every step; values — and their base64 encodings — are masked as `***`
  in all output, following spindle's own masking semantics.
- **Secrets & env in the desktop/web CI screens.** A per-repository editor
  (dotenv text, stored locally) injects into every step of that repo's runs
  — native and foreign platforms alike. Values travel as environment
  (`BSDKRUN_CI_SECRETS`), never argv; the daemon's `runCi` subscription
  gained a `secrets` argument for the web app.
- **Platform visibility everywhere.** The CI screens show a platform badge
  next to the workflow list, `bsdkrun ci run` prints `workflow name
  [gitlab]` (the TUI shows the same tag), and `ci ls --json` emits one
  unified shape for native and foreign listings, `platform` included.
- Twelve runnable examples, one per platform (`examples/ci-github` …
  `ci-tekton`), each asserted end to end by the e2e sweep on x86_64/KVM.

## [0.11.0] — 2026-08-18

The CI release: tangled spindle workflows running in microVMs — from one
command, from every SDK, from every screen — with tracing to match.

### Added

- **`bsdkrun ci` — a local CI runner for [tangled](https://tangled.org)
  spindle workflows.** It runs a repository's `.tangled/workflows/*.yml` in
  real microVMs: the schema and `when:` matching are tangled's own Go package
  (imported, not transcribed), the environment, layout and log format are
  spindle's, and a manual run executes HEAD — never the dirty working tree.
  `dependencies:` become a nixery image; `bsdkrun ci serve` accepts spindle's
  `sh.tangled.pipeline` records over HTTP as the server half.
- **Workflows as code in every SDK.** All nine SDKs gained a CI builder:
  `yaml()` renders spindle-compatible YAML, `save(repo)` commits it to
  `.tangled/workflows/`, `run()` executes it in a microVM immediately.
- **CI/CD screens everywhere.** The desktop and web apps gained a CI/CD view
  (workflow list, live step timeline, run history, log search/export), and
  the terminal dashboard gained tabs with a CI/CD tab of its own.
- **OpenTelemetry tracing.** One trace per run, one span per step, always
  recorded into the engine's SQLite (`ci traces`, `ci spans`, the daemon's
  `ciTraces`/`ciTraceSpans`, the UIs' live Trace waterfall) and exported live
  over OTLP/HTTP when `--otlp` / `OTEL_EXPORTER_OTLP_ENDPOINT` is set.
- **`bsdkrun ci run` renders a live TUI on a terminal** (Bubble Tea): one row
  per step with realtime durations in seconds-with-milliseconds, a spinner on
  the running step and a dimmed tail of its output, failures keeping their
  last lines on screen. `--plain` (or piping) keeps line output; the TUI
  consumes the same spindle LogLine stream `--json` prints.
- **`bsdkrun ci prune [--images]`** reclaims everything CI runs leave behind:
  leftover `bsdkrun-ci-*` VMs, the shared ci-checkouts clones and — with
  `--images` — the cached nixery image rootfs, after a summary and a y/N
  confirmation (`-y`/`-f` skips it).
- **`bsdkrun ci [path]`**, and monorepo awareness: a directory positional is
  the workspace, and a directory carrying its own `.tangled/workflows` inside
  a larger repository runs *its* workflows, with user steps starting from
  that subdirectory of the clone.
- **`bsdkrun ci` runs plain OCI images.** A workflow `image:` that reads as a
  reference (`ubuntu:24.04`, `ghcr.io/org/img`) boots that image directly — no
  nixery, no nix machinery; the runner only ensures git is present for the
  clone. Two runnable examples cover both strategies (`examples/ci-bun-ubuntu`,
  `examples/ci-bun-nixery`), and an e2e workflow runs them on CI.
- **CI runs can be stopped from every surface.** The TUI already had `x`; the
  desktop and web CI screens gain a Stop button (new `launch_cancel` command /
  `ciCancel` GraphQL mutation).
- **TUI repo picker.** `o` on the CI/CD tab opens a modal to browse for a git
  checkout or paste a URL to clone — into the same `ci-checkouts` layout the
  daemon uses, so all frontends share one checkout per repository.
- CI screens: ANSI colors render in logs (instead of leaking escape codes),
  search matches highlight in the text, the recent-runs list scrolls and pages,
  recents are searchable, and trace spans glow in fixed neon on both themes.
- Long image references everywhere render one-line, ellipsized, with the full
  reference in a tooltip.

### Fixed

- **A CI boot now waits for the guest agent** before the first step; a cached
  image booted fast enough to hit "the guest agent accepted the connection but
  sent no output".
- **The nixos/nix fallback image works again**: it ships `/etc/nix/nix.conf` as
  a symlink into the read-only store, which virtio-fs refuses to append to even
  for guest root. The nix-config step replaces it with a writable copy first.
- **Registry outages no longer kill runs whose image is already cached.** The
  resolver remembers which digest each reference last resolved to and boots the
  last successfully pulled copy when the registry answers 5xx; manifest fetches
  also retry 5xx before giving up.
- **Steps stream their output in real time** in JSON mode — previously a
  step's log arrived only when it exited, so a long `nix build` looked hung
  in the desktop/web CI screens and then dumped everything at once.
- The CI clone step marks the source mount `safe.directory` (modern git refuses
  a repository owned by another uid, which a virtio-fs mount always is).
- `bsdkrun ci --help` prints the usage text instead of `run`'s flag dump.

### SDKs

| SDK        | Version |
| ---------- | ------- |
| typescript | 0.7.0   |
| python     | 0.6.0   |
| ruby       | 0.6.0   |
| elixir     | 0.6.0   |
| clojure    | 0.5.0   |
| rust       | 0.4.0   |
| go         | 0.4.0   |
| gleam      | 1.6.0   |
| scala      | 0.3.0   |

All nine gained the CI workflow builder; the Go SDK also gained streaming VM
creation (`CreateStreaming`). The Scala, Clojure and Elixir README install
snippets now name current versions.

## [0.10.0] — 2026-08-18

The AI-sandbox release: coding agents in disposable microVMs, a Docker engine
you can point the real `docker` CLI at, and copy-on-write machine snapshots.

### Added

- **AI agent sandboxes.** `bsdkrun claude` (or `codex`, `gemini`, `opencode`,
  `crush`, `copilot`, `kilo`, `qwen`, `kiro`) boots a microVM from that agent's
  flavor, shares the directory you ran it in, and drops you into its TUI. The
  agent can do anything it likes in there and cannot reach the rest of the
  machine. A per-agent home volume keeps its login, so you authenticate once
  per agent rather than once per session.
- **A right-docked agent panel** in the desktop app and the web UI, with
  projects, a session switcher, `--new` sessions, fullscreen, and a start/stop
  control. Sessions survive hiding the panel.
- **Shared skills.** One host directory (`~/.agents/skills`) is mounted into
  every sandbox, so a skill installed once — on the host or by an agent inside
  a sandbox — is visible to all of them.
- **Shared Docker and Nix stores** (`bsdkrun ai disk`). Both are disks rather
  than per-sandbox directories, so an image pulled or a derivation realised in
  one session is still there in the next. `ai disk grow docker --size 200G`
  raises a ceiling; `--watch` monitors free space while an agent works.
- **Uploads for remote engines** (`bsdkrun ai upload`). Driving a VPS leaves
  your skills, keys, git identity and project on the laptop; this sends them
  across. `.gitignore` and `.dockerignore` decide what a project upload
  contains.
- **Docker compatibility.** `bsdkrun docker` runs a `docker:dind` microVM and
  serves its API on a host unix socket, so the host's own `docker` CLI drives
  it — with automatic port publishing and `$HOME` shared, and an optional
  `/var/run/docker.sock`. A Containers view ships in both UIs.
- **Snapshots, branches and restores.** `bsdkrun snapshot`, `snapshots`,
  `branch`, `restore` and `rollback` capture and fork a machine's disk state
  as copy-on-write clones (APFS `clonefile`, Linux `--reflink`), for Linux,
  FreeBSD, NetBSD and unikraft guests. Exposed in both UIs and every SDK.
- **`bsdkrun ai resume <machine>`** brings one stopped sandbox back and waits
  for its guest agent, so a terminal opened straight after actually works.
- **New flavors:** `kiro-cli`, `dragonfly`, `uv`, `mise`, `frankenphp`,
  `mariadb`, `openclaw`, `nanoclaw`, `gemini`, `kilo`, `qwen`.
- **Prebuilt flavor images** on `ghcr.io/tsirysndr`, pulled on first launch
  instead of provisioning a VM, with the Dockerfiles generated from the flavor
  catalog and a CI check that they have not drifted.
- **`bsdkrun image rm`** removes dangling images.
- A Scala 3 SDK, published to Maven Central.

### Changed

- Agent sandbox images are built `FROM node:24`, and install the agent CLI
  **last** so `gh`, Docker and Nix stay cached when an agent releases.
- Every agent sandbox now ships `gh`, Docker, Nix and git preinstalled, and
  inherits the host's git identity and (read-only) SSH keys.
- The Docker VM has a fixed name, so `bsdkrun docker` reuses one engine rather
  than accumulating them.
- The `gleam` flavor uses the project's official image instead of Debian + Nix.
- Progress modals stream the OCI pull, the flavor build and a `git clone`, and
  dismiss themselves on success.

### Fixed

- Nix could not install inside a container build: it needs
  `--extra-conf "sandbox = false"`, which the installer's own Docker
  instructions specify. The step also swallowed its own failure, so images
  shipped with no `nix` in them and said nothing.
- `bsdkrun start` dropped a machine's `-e` environment and `--mount` shares on
  resume, so a restarted Docker VM came back on TLS 2376 and shares came back
  empty.
- `bsdkrun commit` resolved a Linux rootfs by hand and failed on macOS's
  case-sensitive store.
- Terminal log views were unreadable: HeroUI's foreground scale inverts in dark
  mode, so the "light" token was near-black.

### SDKs

| SDK        | Version |
| ---------- | ------- |
| typescript | 0.6.0   |
| python     | 0.5.0   |
| ruby       | 0.5.0   |
| elixir     | 0.5.0   |
| clojure    | 0.4.0   |
| rust       | 0.3.0   |
| go         | 0.3.0   |
| gleam      | 1.5.0   |
| scala      | 0.2.0   |

All nine gained the snapshot, Docker and AI-agent surfaces.

## [0.9.0] — 2026-08-15

### Added

- `bsdkrun cp` copies files and directories between host and guest.
- `bsdkrun cache` saves and restores a guest directory under a key — on host
  disk or in S3, in gzip, zstd, estargz or none.
- `bsdkrun doctor` reports whether this host can run machines at all.
- `--attach-disk` attaches virtio-blk disks to Linux guests.
- Environment variables can be passed at machine creation, from every SDK.

### Fixed

- A partially extracted OCI rootfs is never cached.

### SDKs

typescript 0.5.0 · python 0.4.0 · ruby 0.4.0 · elixir 0.4.0 · clojure 0.3.0 ·
rust 0.2.0 · go 0.2.0 · gleam 1.4.0. Each gained `fs` and `cache` namespaces
and create-time `env`.

## [0.8.0] — 2026-08-12

### Added

- **MirageOS/Solo5 unikernels** (`bsdkrun solo5`), run through an embedded
  `solo5-hvt` tender — a hypervisor front end of its own, not libkrun.
- **Local HTTPS machine domains** (`bsdkrun domains`), with `domains ca` for
  tools that bypass the system trust store.
- A ratatui dashboard (`bsdkrun tui`).

### Fixed

- unikraft x86_64 guests were thirty years fast, from a double-counted epoch.
- `SO_REUSEPORT` and TLS under frankenphp.

Patch releases **0.8.1** (2026-08-12) and **0.8.2** (2026-08-15) followed.

## [0.7.0] — 2026-08-10

### Added

- **`bsdkrun pack`** — railpack for Unikraft: detect a project, plan it, build
  it through BuildKit, and boot the result as a unikernel.
- SDKs for **Ruby, Elixir, Gleam and Clojure**, each with a remote client for
  `bsdkrund`'s GraphQL API.
- A centralized Clojure/Babashka console for the monorepo.

### Fixed

- `docker:dind` boots: cgroup2 is mounted and a leaf cgroup delegated.
- One unsupported virtio device no longer hides all the others.

## [0.6.0] — 2026-08-07

### Added

- **`bsdkrund`**, a token-authenticated gRPC daemon, with a **GraphQL API**
  beside it.
- **A web UI**, served by `bsdkrun ui`.
- The desktop app can drive a remote daemon from the same settings field.
- `bsdkrun` checks `/dev/kvm` on Linux before booting.

### Fixed

- BSD guests get a usable `TERM` on interactive exec, and a real `HOME`.
- `agent update` installs the right OS's agent.

## [0.5.0] — 2026-08-04

### Added

- **Global networks** — a shared L2 subnet with internal DNS, so machines
  resolve each other by name. Editable from the CLI and the desktop app, with a
  members drawer and quick filter.

### Fixed

- `bsdkrun start` resumes a machine's own disk instead of reverting to the base
  image — which had been silently replacing snapshot data.
- Peers resolve by name on NetBSD, via a synced `/etc/hosts`.

Patch releases **0.5.1** and **0.5.2** followed on 2026-08-06 (Linux fd limit).

## [0.4.0] — 2026-08-04

### Added

- **The desktop app**: a Docker Desktop-style GUI for bsdkrun, with flavors,
  streaming launches, repo clone, host terminals, a status bar, a system tray,
  keyboard navigation and infinite scroll.
- In-place restart, friendly machine names, `agent update`, and editing a
  machine's CPU and RAM.

### Changed

- Linux rootfs extraction uses `clonefile(2)` for the whole tree — roughly 10x
  faster to boot a nix image.

## [0.3.0] — 2026-08-03

### Added

- **Key-based SSH setup** for all guests (`ssh setup` / `add-key` / `status`),
  driven by the in-guest agent.
- **Tailscale management** built into the agent, wrapped by
  `bsdkrun tailscale`.
- systemd as PID 1 for Linux guests, configured from the agent.

### Fixed

- FreeBSD and NetBSD compile `PermitRootLogin=no` as the *default*, so the
  agent appends an override rather than assuming.
- FreeBSD amd64 virtio-mmio discovery, and TSC init via CPUID leaf rather than
  the kernel cmdline.

Patch releases **0.3.1** and **0.3.2** followed the same day; 0.3.2 fixed
booting nix-based and empty-`/dev` OCI images.

## [0.2.0] — 2026-08-02

### Added

- **NetBSD amd64** support, via a bundled FFS rootfs and MICROVM kernel, and
  NetBSD direct-kernel boot with no firmware.
- FreeBSD defaults to bsdkrun's bundled arm64 image.
- `bsdkrun logs` surfaces the boot log.
- The nix flake builds on macOS, importing Homebrew's libkrun into the store.

### Fixed

- Linux volumes are backed by a writable virtio-fs root rather than overlayfs.

## [0.1.0] — 2026-08-01

The first release: boot FreeBSD, NetBSD and Linux (OCI) guests on libkrun.

### Added

- `bsdkrun freebsd` / `netbsd` / `linux` / `kernel` / `firmware` boot modes.
- `exec` and `shell` into a running guest, over a TCP agent.
- Machine management for BSD guests, with copy-on-write disk clones.
- `bsdkrun fetch` downloads and caches guest images; `ps` reports
  Docker-style status.
- A serial console, image caching under `$HOME`, and an e2e boot test.
