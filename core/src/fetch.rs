//! `fetch` / `versions` subcommands: download a BSD arm64 VM image and prepare
//! it for booting under bsdkrun.
//!
//! Everything is done by shelling out to tools already present on macOS —
//! `curl` (download), `xz`/`gzip` (decompress), and `hdiutil`/`diskutil` (mount
//! the FAT ESP so we can drop a console hint on it). No extra Rust dependencies.
//!
//! Downloaded+decompressed images are cached under `$HOME` (see [`cache_dir`]),
//! so a version fetched before is never re-downloaded; `--dir` receives a hard
//! link (or symlink) to the cached file — no second multi-GiB copy.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use tracing::{info, warn};

const FREEBSD_VM_IMAGES: &str = "https://download.freebsd.org/releases/VM-IMAGES";
const NETBSD_PUB: &str = "https://cdn.netbsd.org/pub/NetBSD";
const NETBSD_DAILY_HEAD: &str = "https://nycdn.netbsd.org/pub/NetBSD-daily/HEAD/latest";

/// bsdkrun hosts its own agent-injected NetBSD images (so `bsdkrun exec` works
/// out of the box) on rolling release tags, built by the `release-netbsd-*-image`
/// workflows. amd64 also carries the `MICROVM` kernel (NetBSD ships no amd64 disk
/// image); arm64 is the evbarm `gzimg` with the agent injected (kernel still
/// comes from the NetBSD CDN).
const NETBSD_AMD64_BASE: &str =
    "https://github.com/tsirysndr/bsdkrun/releases/download/netbsd-amd64";
const NETBSD_ARM64_BASE: &str =
    "https://github.com/tsirysndr/bsdkrun/releases/download/netbsd-arm64";

/// bsdkrun also hosts an agent-injected FreeBSD arm64 image (the upstream UFS VM
/// image with the guest agent baked in), built by `release-freebsd-arm64-image`.
/// It's the default for `bsdkrun freebsd` (no `--version`); an explicit version
/// downloads the official FreeBSD VM image instead.
const FREEBSD_ARM64_BASE: &str =
    "https://github.com/tsirysndr/bsdkrun/releases/download/freebsd-arm64";

/// bsdkrun-hosted FreeBSD **amd64** PVH assets — a minimal UFS rootfs (agent
/// injected) + the GENERIC kernel (a PVH ELF), built by
/// `release-freebsd-amd64-image`. Used on Linux/amd64, where FreeBSD direct-boots
/// via PVH (no EFI firmware) under the PVH libkrun fork.
#[cfg(target_os = "linux")]
const FREEBSD_AMD64_BASE: &str =
    "https://github.com/tsirysndr/bsdkrun/releases/download/freebsd-amd64";

/// Guest operating systems bsdkrun can provision.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum, serde::Serialize, serde::Deserialize)]
pub enum Os {
    Freebsd,
    Netbsd,
}

/// FreeBSD's `/boot/loader.conf` lives on UFS (macOS can't write it), but the
/// EFI loader reads this from the FAT ESP before mounting UFS. NetBSD needs no
/// such hint — its kernel auto-selects the PL011 UART as console.
///
/// `autoboot_delay=-1` skips the loader's ~10s countdown and boots straight
/// through (a microVM wants to boot now, not wait for a keypress that can't
/// come); `beastie_disable` drops the ASCII boot menu for the same reason.
const FREEBSD_LOADER_ENV: &str = "\
console=efi,eficom
boot_serial=YES
boot_multicons=YES
comconsole_speed=115200
efi_com_speed=115200
autoboot_delay=-1
beastie_disable=YES
";

/// The bundled arm64 image already ships a working console, so it only needs the
/// countdown skipped — writing the full console env could fight its own
/// `loader.conf`. Just the autoboot hints. (arm64 FreeBSD boots via EFI only on
/// macOS; the Linux/amd64 path is PVH direct-boot with no loader countdown.)
#[cfg(target_os = "macos")]
const FREEBSD_ARM64_LOADER_ENV: &str = "\
autoboot_delay=-1
beastie_disable=YES
";

impl Os {
    fn slug(self) -> &'static str {
        match self {
            Os::Freebsd => "freebsd",
            Os::Netbsd => "netbsd",
        }
    }

    /// File extension of the *decompressed* image.
    fn raw_ext(self) -> &'static str {
        match self {
            Os::Freebsd => "raw",
            Os::Netbsd => "img",
        }
    }

    /// Compression of the published image.
    fn comp(self) -> Comp {
        match self {
            Os::Freebsd => Comp::Xz,
            Os::Netbsd => Comp::Gz,
        }
    }

    /// Version used when the user doesn't pass `--version`.
    fn default_version(self) -> Result<String> {
        match self {
            // Newest published release.
            Os::Freebsd => Ok(self
                .all_versions()?
                .pop()
                .ok_or_else(|| anyhow::anyhow!("no FreeBSD releases found"))?),
            // Releases (<=10.x) lack modern virtio-mmio, so they can't mount a
            // root disk under libkrun; -current is the one that works fully.
            Os::Netbsd => Ok("current".to_string()),
        }
    }

    fn image_url(self, version: &str, arch: crate::host::Arch) -> String {
        use crate::host::Arch;
        match self {
            // FreeBSD VM images: amd64 uses a single `amd64` fragment; aarch64
            // uses the dir `aarch64` with an `arm64-aarch64` filename fragment.
            Os::Freebsd => {
                let (dir, frag) = match arch {
                    Arch::X86_64 => ("amd64", "amd64".to_string()),
                    Arch::Aarch64 => ("aarch64", "arm64-aarch64".to_string()),
                };
                format!(
                    "{FREEBSD_VM_IMAGES}/{version}-RELEASE/{dir}/Latest/\
                     FreeBSD-{version}-RELEASE-{frag}-ufs.raw.xz"
                )
            }
            // NetBSD gzimg disk images: evbarm-aarch64 for arm64; amd64 for x86_64.
            Os::Netbsd => {
                let (port, img) = match arch {
                    Arch::X86_64 => ("amd64", "amd64.img.gz"),
                    Arch::Aarch64 => ("evbarm-aarch64", "arm64.img.gz"),
                };
                if version == "current" {
                    format!("{NETBSD_DAILY_HEAD}/{port}/binary/gzimg/{img}")
                } else {
                    format!("{NETBSD_PUB}/NetBSD-{version}/{port}/binary/gzimg/{img}")
                }
            }
        }
    }

    /// Published release versions (ascending). `current`, where applicable, is
    /// not listed here — it's handled separately.
    pub(crate) fn all_versions(self) -> Result<Vec<String>> {
        let (url, prefix, suffix) = match self {
            Os::Freebsd => (format!("{FREEBSD_VM_IMAGES}/"), "", "-RELEASE/"),
            Os::Netbsd => (format!("{NETBSD_PUB}/"), "NetBSD-", "/"),
        };
        let listing = curl_text(&url)?;
        let mut versions: Vec<(u32, u32, String)> = listing
            .split("href=\"")
            .filter_map(|s| s.split('"').next())
            .filter_map(|s| s.strip_prefix(prefix)?.strip_suffix(suffix))
            .filter_map(|v| {
                let mut parts = v.split('.');
                let maj = parts.next()?.parse().ok()?;
                let min = parts.next()?.parse().ok()?;
                Some((maj, min, v.to_string()))
            })
            .collect();
        versions.sort();
        versions.dedup();
        Ok(versions.into_iter().map(|(_, _, v)| v).collect())
    }

    /// Known releases used when the live CDN listing can't be fetched, so
    /// `versions` still returns a usable set (kept roughly current).
    pub(crate) fn fallback_versions(self) -> Vec<String> {
        let list: &[&str] = match self {
            Os::Freebsd => &[
                "13.3", "13.4", "13.5", "14.0", "14.1", "14.2", "14.3", "15.0", "15.1",
            ],
            Os::Netbsd => &[
                "8.0", "8.1", "8.2", "8.3", "9.0", "9.1", "9.2", "9.3", "9.4", "10.0", "10.1",
            ],
        };
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Write a console hint onto the image where the OS's bootloader needs one.
    fn prepare_console(self, raw: &Path) -> Result<()> {
        match self {
            Os::Freebsd => {
                info!("writing serial-console loader.env onto the image's ESP…");
                write_freebsd_loader_env(raw, FREEBSD_LOADER_ENV)
            }
            // NetBSD picks up the PL011 UART on its own.
            Os::Netbsd => Ok(()),
        }
    }

    /// Note anything the user should know about the chosen version.
    fn warn_if_unsupported(self, version: &str) {
        match self {
            Os::Netbsd if version != "current" => warn!(
                "NetBSD {version} is a release whose virtio-mmio driver is legacy-only: it boots \
                 (kernel + console work) but cannot see libkrun's virtio devices, so it can't \
                 mount its root disk. Use `--version current` for a fully working system."
            ),
            _ => {}
        }
    }
}

enum Comp {
    Xz,
    Gz,
}

impl Comp {
    /// Filename suffix of the compressed download (empty when uncompressed).
    fn ext(&self) -> &'static str {
        match self {
            Comp::Xz => "xz",
            Comp::Gz => "gz",
        }
    }

    /// Decompress `file` in place (removing the compressed original).
    fn decompress(&self, file: &Path) -> Result<()> {
        let bin = match self {
            Comp::Xz => "xz",
            Comp::Gz => "gzip",
        };
        run(
            Command::new(bin).arg("-d").arg("-f").arg(file),
            &format!("{bin} (decompress)"),
        )
    }
}

/// Download + prepare an image. Returns the path to the ready raw image.
pub fn fetch(os: Os, version: Option<String>, dir: &Path, force: bool) -> Result<PathBuf> {
    let version = match version {
        Some(v) => v,
        None => {
            info!("resolving default version…");
            os.default_version()?
        }
    };
    info!(os = os.slug(), version = %version, "selected");
    os.warn_if_unsupported(&version);

    let cache = cache_dir()?;
    std::fs::create_dir_all(&cache)
        .with_context(|| format!("creating cache dir {}", cache.display()))?;

    // A microVM guest runs the host arch, so images are fetched (and cached) per
    // arch — amd64 on an x86_64 host, aarch64 on an arm64 host.
    let arch = crate::host::Arch::current()?;
    let base = format!("{}-{version}-{}", os.slug(), arch.slug());
    let raw = cache.join(format!("{base}.{}", os.raw_ext()));
    let comp = cache.join(format!("{base}.{}.{}", os.raw_ext(), os.comp().ext()));

    if raw.exists() && !force {
        info!(path = %raw.display(), "using cached image (already downloaded)");
    } else {
        let url = os.image_url(&version, arch);
        info!(%url, "downloading (this is a few hundred MiB)…");
        let _ = std::fs::remove_file(&comp); // drop any stale/partial download
        run(
            Command::new("curl")
                .args(["-L", "--fail", "--progress-bar", "-o"])
                .arg(&comp)
                .arg(&url),
            "curl (download image)",
        )
        .with_context(|| format!("downloading {url} — is that version published?"))?;

        info!("decompressing (expands to a couple GiB)…");
        os.comp().decompress(&comp)?;
    }

    os.prepare_console(&raw)?;

    let ready = materialize(&raw, dir)?;

    // Record the fetched BSD image so `bsdkrun images` lists it alongside OCI
    // images. Keyed by path (unique), so a re-fetch just updates the row.
    let size = std::fs::metadata(&ready)
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    crate::db::record_image(
        &format!("{}-{version}-{}", os.slug(), arch.slug()),
        &format!("file:{}", ready.display()),
        size,
        &ready.to_string_lossy(),
    );

    info!(image = %ready.display(), "ready — boot it with: bsdkrun firmware --firmware images/KRUN_EFI.fd --disk {}", ready.display());
    Ok(ready)
}

/// Download + decompress the NetBSD `GENERIC` kernel for the host arch (cached),
/// for direct-kernel boot — no EFI firmware needed. arm64 gets the raw `Image`
/// (`netbsd-GENERIC64.img`); amd64 gets the ELF (`netbsd-GENERIC`).
pub fn fetch_netbsd_kernel(version: Option<String>, force: bool) -> Result<PathBuf> {
    use crate::host::Arch;
    let arch = Arch::current()?;
    let version = version.unwrap_or_else(|| "current".to_string());
    let (port, kfile) = match arch {
        Arch::Aarch64 => ("evbarm-aarch64", "netbsd-GENERIC64.img"),
        Arch::X86_64 => ("amd64", "netbsd-GENERIC"),
    };
    let url = if version == "current" {
        format!("{NETBSD_DAILY_HEAD}/{port}/binary/kernel/{kfile}.gz")
    } else {
        format!("{NETBSD_PUB}/NetBSD-{version}/{port}/binary/kernel/{kfile}.gz")
    };

    let cache = cache_dir()?;
    std::fs::create_dir_all(&cache)
        .with_context(|| format!("creating cache dir {}", cache.display()))?;
    let out = cache.join(format!("netbsd-{version}-{}.kernel", arch.slug()));
    if out.exists() && !force {
        info!(path = %out.display(), "using cached NetBSD kernel");
        return Ok(out);
    }
    let gz = cache.join(format!("netbsd-{version}-{}.kernel.gz", arch.slug()));
    let _ = std::fs::remove_file(&gz);
    info!(%url, "downloading NetBSD kernel…");
    run(
        Command::new("curl")
            .args(["-L", "--fail", "--progress-bar", "-o"])
            .arg(&gz)
            .arg(&url),
        "curl (download NetBSD kernel)",
    )
    .with_context(|| format!("downloading NetBSD kernel {version} ({})", arch.slug()))?;
    run(
        Command::new("gzip").arg("-d").arg("-f").arg(&gz),
        "gzip (decompress NetBSD kernel)",
    )?;
    // gzip -d drops the .gz, leaving netbsd-<v>-<arch>.kernel.
    Ok(out)
}

/// The `zfs` and `solaris` kernel modules matching a NetBSD guest's kernel,
/// as a gzip tar rooted at `stand/` (so `tar -xzpf - -C /` in the guest puts
/// them where `kern.module.path` looks). Cached per kernel version.
///
/// Needed because the bundled NetBSD image and the CDN kernel are pinned
/// separately: the image ships modules for the kernel it was built with, the
/// guest boots whatever `fetch_netbsd_kernel` cached, and a module only loads
/// into the kernel it was built against. `version` is the `--version` the
/// kernel was fetched with (`None` = current); `kver`/`mach` are the guest's
/// `uname -r`/`uname -m`. A `current` kernel older than today's daily build
/// cannot be served: the CDN keeps only the latest, so this refreshes the
/// cached kernel and asks for a restart.
pub fn fetch_netbsd_zfs_modules(version: Option<&str>, kver: &str, mach: &str) -> Result<PathBuf> {
    use crate::host::Arch;
    let arch = Arch::current()?;
    let cache = cache_dir()?;
    std::fs::create_dir_all(&cache)
        .with_context(|| format!("creating cache dir {}", cache.display()))?;
    let out = cache.join(format!("netbsd-zfs-modules-{kver}-{}.tgz", arch.slug()));
    if out.exists() {
        return Ok(out);
    }
    let port = match arch {
        Arch::Aarch64 => "evbarm-aarch64",
        Arch::X86_64 => "amd64",
    };
    let version = version.unwrap_or("current");
    let base = if version == "current" {
        format!("{NETBSD_DAILY_HEAD}/{port}/binary/sets")
    } else {
        format!("{NETBSD_PUB}/NetBSD-{version}/{port}/binary/sets")
    };
    let work = cache.join(format!("netbsd-zfs-modules-{kver}.tmp"));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    // Daily builds and 10.x releases ship `.tar.xz`; older releases `.tgz`.
    let mut archive = None;
    for (name, flag) in [("modules.tar.xz", "-J"), ("modules.tgz", "-z")] {
        let url = format!("{base}/{name}");
        let dst = work.join(name);
        info!(%url, "downloading NetBSD modules…");
        let ok = run(
            Command::new("curl")
                .args(["-L", "--fail", "-sS", "-o"])
                .arg(&dst)
                .arg(&url),
            "curl (download NetBSD modules)",
        )
        .is_ok();
        if ok {
            archive = Some((dst, flag));
            break;
        }
    }
    let Some((archive, flag)) = archive else {
        let _ = std::fs::remove_dir_all(&work);
        bail!("could not download the NetBSD modules set from {base}");
    };
    // The set's own version directory says which kernel it was built for.
    let listing = Command::new("tar")
        .args(["-t", flag, "-f"])
        .arg(&archive)
        .output()
        .map_err(|e| spawn_error(&Command::new("tar"), "listing the NetBSD modules set", e))?;
    let listing = String::from_utf8_lossy(&listing.stdout);
    let set_ver = listing
        .lines()
        .find_map(|l| {
            let rest = l.trim_start_matches("./").strip_prefix("stand/")?;
            let (_, rest) = rest.split_once('/')?;
            let (ver, rest) = rest.split_once('/')?;
            rest.starts_with("modules/zfs/zfs.kmod")
                .then(|| ver.to_string())
        })
        .ok_or_else(|| anyhow::anyhow!("the NetBSD modules set carries no zfs module"))?;
    if set_ver != kver {
        let _ = std::fs::remove_dir_all(&work);
        if version == "current" {
            // Refresh the kernel so the next boot matches today's modules.
            fetch_netbsd_kernel(None, true)?;
            bail!(
                "the guest runs NetBSD {kver} but the CDN's current build is {set_ver}; \
                 the cached kernel was refreshed to {set_ver} — restart the machine and retry"
            );
        }
        bail!("NetBSD {version}'s modules set is for kernel {set_ver}, but the guest runs {kver}");
    }
    let prefix = format!("./stand/{mach}/{kver}/modules");
    run(
        Command::new("tar")
            .args(["-x", flag, "-f"])
            .arg(&archive)
            .arg("-C")
            .arg(&work)
            .arg(format!("{prefix}/zfs"))
            .arg(format!("{prefix}/solaris")),
        "tar (extract the zfs modules)",
    )?;
    // Owned by root in the archive regardless of who runs this: NetBSD's
    // kernel loads only root-owned module files (the guest chowns too, belt
    // and braces).
    let mut pack = Command::new("tar");
    pack.env("COPYFILE_DISABLE", "1")
        .args(["-c", "-z", "-f"])
        .arg(&out)
        .arg("-C")
        .arg(&work);
    #[cfg(target_os = "macos")]
    pack.args(["--no-xattrs", "--uid", "0", "--gid", "0", "--numeric-owner"]);
    #[cfg(not(target_os = "macos"))]
    pack.args(["--owner=0", "--group=0", "--numeric-owner"]);
    pack.arg("stand");
    if let Err(e) = run(&mut pack, "tar (pack the zfs modules)") {
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&work);
    info!(path = %out.display(), "NetBSD zfs modules for {kver} cached");
    Ok(out)
}

/// Download + decompress a release asset into `cache/<out_name>` (cached).
/// `ext`/`bin` are the compression suffix + decompressor (`gz`/`gzip`, `xz`/`xz`).
fn fetch_compressed_asset(
    url: &str,
    out_name: &str,
    ext: &str,
    bin: &str,
    force: bool,
) -> Result<PathBuf> {
    let cache = cache_dir()?;
    std::fs::create_dir_all(&cache)
        .with_context(|| format!("creating cache dir {}", cache.display()))?;
    let out = cache.join(out_name);
    if out.exists() && !force {
        info!(path = %out.display(), "using cached asset");
        return Ok(out);
    }
    let comp = cache.join(format!("{out_name}.{ext}"));
    let _ = std::fs::remove_file(&comp);
    info!(%url, "downloading…");
    run(
        Command::new("curl")
            .args(["-L", "--fail", "--progress-bar", "-o"])
            .arg(&comp)
            .arg(url),
        "curl (download asset)",
    )
    .with_context(|| format!("downloading {url}"))?;
    // `<bin> -d -f` drops the .<ext> suffix, leaving `<out_name>`.
    run(
        Command::new(bin).arg("-d").arg("-f").arg(&comp),
        &format!("{bin} (decompress asset)"),
    )?;
    Ok(out)
}

/// Download + gunzip a `.gz` release asset (NetBSD images/kernels).
fn fetch_gz_asset(url: &str, out_name: &str, force: bool) -> Result<PathBuf> {
    fetch_compressed_asset(url, out_name, "gz", "gzip", force)
}

/// Download + unxz a `.xz` release asset (FreeBSD images).
fn fetch_xz_asset(url: &str, out_name: &str, force: bool) -> Result<PathBuf> {
    fetch_compressed_asset(url, out_name, "xz", "xz", force)
}

/// The OpenBSD PVH kernel carries the matching FFS RAM disk at boot.
pub fn fetch_openbsd_amd64_kernel(force: bool) -> Result<PathBuf> {
    fetch_gz_asset(
        "https://github.com/tsirysndr/bsdkrun/releases/download/openbsd-amd64/openbsd-amd64-pvh.elf.gz",
        "openbsd-8.0-amd64-smp-pvh.elf",
        force,
    )
}

/// bsdkrun-hosted NetBSD **amd64** root filesystem (an FFS image; there is no
/// upstream amd64 disk image). Booted as a virtio-blk root (`root=ld0a`) under
/// the MICROVM kernel. The `--version` flag doesn't apply — this is a pinned,
/// bundled asset built by the `release-netbsd-amd64-image` workflow.
pub fn fetch_netbsd_amd64_image(force: bool) -> Result<PathBuf> {
    fetch_gz_asset(
        &format!("{NETBSD_AMD64_BASE}/netbsd-amd64-root.img.gz"),
        "netbsd-amd64-root.img",
        force,
    )
}

/// bsdkrun-hosted NetBSD **amd64** MICROVM kernel (a PVH ELF — the same
/// `PHYS32_ENTRY`-note boot path libkrun uses for the Linux vmlinux).
pub fn fetch_netbsd_amd64_kernel(force: bool) -> Result<PathBuf> {
    fetch_gz_asset(
        &format!("{NETBSD_AMD64_BASE}/netbsd-MICROVM-amd64.gz"),
        "netbsd-MICROVM.amd64.kernel",
        force,
    )
}

/// bsdkrun-hosted NetBSD **arm64** root image — the upstream evbarm `gzimg` with
/// the guest agent injected (so `bsdkrun exec` works out of the box). It keeps
/// the gzimg's GPT layout, so it still boots the evbarm `GENERIC64` kernel with
/// `root=dk1`. `--version` doesn't apply to the image (it's a pinned asset).
pub fn fetch_netbsd_arm64_image(force: bool) -> Result<PathBuf> {
    fetch_gz_asset(
        &format!("{NETBSD_ARM64_BASE}/netbsd-arm64-root.img.gz"),
        "netbsd-arm64-root.img",
        force,
    )
}

/// bsdkrun-hosted FreeBSD **arm64** image — the upstream UFS VM image with the
/// guest agent injected. The default for `bsdkrun freebsd` on arm64; keeps the
/// same GPT + EFI layout, so it boots through `loader.efi` like the official one.
pub fn fetch_freebsd_arm64_image(force: bool) -> Result<PathBuf> {
    let raw = fetch_xz_asset(
        &format!("{FREEBSD_ARM64_BASE}/freebsd-arm64-root.raw.xz"),
        "freebsd-arm64-root.raw",
        force,
    )?;
    // Skip the loader countdown so `bsdkrun freebsd` boots straight through.
    #[cfg(target_os = "macos")]
    ensure_freebsd_arm64_autoboot(&raw);
    Ok(raw)
}

/// Write the "skip the loader countdown" loader.env onto the bundled arm64
/// image's ESP — but only ONCE per (re)downloaded image, not on every boot.
///
/// The mount uses `hdiutil`/`diskutil`, which is slow (a few seconds) and can
/// stall; doing it on every `bsdkrun freebsd` made the CLI look hung right after
/// "using cached asset". A sentinel file next to the image records that we've
/// already patched it; we redo the write only when the image is newer than the
/// sentinel (i.e. it was re-downloaded). Best-effort throughout: a failure just
/// means the countdown stays.
#[cfg(target_os = "macos")]
fn ensure_freebsd_arm64_autoboot(raw: &Path) {
    let sentinel = raw.with_file_name(format!(
        "{}.autoboot-patched",
        raw.file_name().unwrap_or_default().to_string_lossy()
    ));
    let already = match (std::fs::metadata(&sentinel), std::fs::metadata(raw)) {
        (Ok(s), Ok(r)) => match (s.modified(), r.modified()) {
            (Ok(sm), Ok(rm)) => sm >= rm, // sentinel at least as new as the image
            _ => false,
        },
        _ => false,
    };
    if already {
        return;
    }
    match write_freebsd_loader_env(raw, FREEBSD_ARM64_LOADER_ENV) {
        Ok(()) => {
            let _ = std::fs::write(&sentinel, b"");
        }
        Err(e) => warn!("couldn't write loader.env to skip the boot countdown: {e}"),
    }
}

/// bsdkrun-hosted FreeBSD **amd64** UFS rootfs (agent injected). Booted as a
/// virtio-blk root (`vtbd0`) under the GENERIC kernel via PVH.
#[cfg(target_os = "linux")]
pub fn fetch_freebsd_amd64_image(force: bool) -> Result<PathBuf> {
    fetch_gz_asset(
        &format!("{FREEBSD_AMD64_BASE}/freebsd-amd64-root.img.gz"),
        "freebsd-amd64-root.img",
        force,
    )
}

/// bsdkrun-hosted FreeBSD **amd64** GENERIC kernel (a PVH ELF — the same
/// `PHYS32_ENTRY` boot path used for NetBSD MICROVM and the Linux vmlinux).
#[cfg(target_os = "linux")]
pub fn fetch_freebsd_amd64_kernel(force: bool) -> Result<PathBuf> {
    fetch_gz_asset(
        &format!("{FREEBSD_AMD64_BASE}/freebsd-kernel-amd64.gz"),
        "freebsd-kernel.amd64",
        force,
    )
}

/// Grow a raw disk image to `size` (e.g. "8G"). Only ever enlarges the file.
///
/// NetBSD arm64 images may expand their root filesystem on boot. The bundled
/// amd64 bare image is pre-sized because its disklabel/FFS root does not
/// reliably grow when only the backing file is enlarged. FreeBSD's image won't
/// auto-grow: its UFS root is followed by swap, so the trailing space isn't
/// adjacent to root (you'd need to repartition + `growfs` by hand).
pub fn grow(disk: &Path, size: &str) -> Result<()> {
    let target = parse_size(size)?;
    let meta = std::fs::metadata(disk).with_context(|| format!("stat {}", disk.display()))?;
    let current = meta.len();
    if target <= current {
        bail!(
            "--size {size} ({target} bytes) is not larger than the current image \
             ({current} bytes); grow only enlarges disks"
        );
    }
    // Growing follows hard links, so a cache-backed image would grow too.
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() > 1 {
        warn!(
            "{} has {} hard links (e.g. into ~/.cache/bsdkrun) — growing enlarges all of them",
            disk.display(),
            meta.nlink()
        );
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(disk)
        .with_context(|| format!("opening {}", disk.display()))?
        .set_len(target)
        .with_context(|| format!("growing {}", disk.display()))?;

    info!(from = current, to = target, image = %disk.display(), "grew image");
    info!(
        "NetBSD arm64 images may expand their root filesystem on next boot; the \
         bundled amd64 image is pre-sized. FreeBSD's root is followed by swap, \
         so it won't auto-grow."
    );
    Ok(())
}

/// Parse a size like `8G`, `4096M`, `1.5g`, or a plain byte count.
pub(crate) fn parse_size(s: &str) -> Result<u64> {
    let s = s.trim();
    let (num, mult): (&str, u64) = match s.chars().last() {
        Some('G' | 'g') => (&s[..s.len() - 1], 1 << 30),
        Some('M' | 'm') => (&s[..s.len() - 1], 1 << 20),
        Some('K' | 'k') => (&s[..s.len() - 1], 1 << 10),
        _ => (s, 1),
    };
    let val: f64 = num
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid size: {s:?} (try e.g. 8G, 4096M)"))?;
    if val <= 0.0 {
        bail!("size must be positive: {s:?}");
    }
    Ok((val * mult as f64) as u64)
}

/// Print the available builds for `os`.
pub fn list_versions(os: Os) -> Result<()> {
    // Live listing when the CDN is reachable; a static list of known releases
    // otherwise, so the command (and the desktop's version picker) never fails
    // just because cdn.netbsd.org / the FreeBSD mirror is slow or down.
    // The list itself comes from `api`, so a daemon and this command can never
    // offer different releases.
    let versions = crate::api::list_versions(os);
    match os {
        Os::Freebsd => {
            println!("Available FreeBSD arm64 releases:");
            for v in &versions {
                let tag = if v.latest { "  (latest)" } else { "" };
                println!("  {}{tag}", v.version);
            }
        }
        Os::Netbsd => {
            println!("Available NetBSD arm64 builds:");
            for v in &versions {
                if v.latest {
                    println!(
                        "  {:<7}  (recommended — modern virtio-mmio; boots to root under libkrun)",
                        v.version
                    );
                } else {
                    println!(
                        "  {:<7}  (release; boots but no root disk under libkrun — legacy virtio-mmio)",
                        v.version
                    );
                }
            }
        }
    }
    Ok(())
}

fn curl_text(url: &str) -> Result<String> {
    let out = Command::new("curl")
        .args([
            "-sL",
            "--fail",
            "--connect-timeout",
            "6",
            "--max-time",
            "15",
            url,
        ])
        .output()
        .context("running curl")?;
    if !out.status.success() {
        bail!("curl failed to fetch {url}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Cache directory for downloaded images: `$BSDKRUN_CACHE`, else
/// `$XDG_CACHE_HOME/bsdkrun`, else `$HOME/.cache/bsdkrun`.
pub(crate) fn cache_dir() -> Result<PathBuf> {
    if let Ok(c) = std::env::var("BSDKRUN_CACHE") {
        if !c.is_empty() {
            return Ok(PathBuf::from(c));
        }
    }
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() {
            return Ok(PathBuf::from(x).join("bsdkrun"));
        }
    }
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".cache").join("bsdkrun"))
}

/// Directory holding extracted OCI rootfs trees. On macOS this is the
/// case-sensitive store when one is set up (see [`crate::store`]) — a nix guest
/// needs a case-sensitive filesystem or its store paths collide — otherwise the
/// historical `<cache>/oci`.
pub(crate) fn oci_cache_dir() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        crate::store::oci_dir()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(cache_dir()?.join("oci"))
    }
}

/// Expose the cached image inside `dir` without copying its bytes — a hard link
/// when possible, else a symlink. Returns the usable path. If `dir` already is
/// the cache directory, the cached path is returned as-is.
fn materialize(cached: &Path, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("creating output dir {}", dir.display()))?;
    let name = cached
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("bad cached path {}", cached.display()))?;
    let out = dir.join(name);

    let same_dir = match (
        std::fs::canonicalize(dir),
        cached.parent().map(std::fs::canonicalize),
    ) {
        (Ok(a), Some(Ok(b))) => a == b,
        _ => out == *cached,
    };
    if same_dir {
        return Ok(cached.to_path_buf());
    }

    let _ = std::fs::remove_file(&out);
    if std::fs::hard_link(cached, &out).is_err() {
        std::os::unix::fs::symlink(cached, &out)
            .with_context(|| format!("linking {} -> {}", out.display(), cached.display()))?;
    }
    Ok(out)
}

/// Mount the image's FAT ESP and write FreeBSD's `loader.env` (the given
/// contents) onto it.
#[cfg(target_os = "macos")]
fn write_freebsd_loader_env(raw: &Path, env: &str) -> Result<()> {
    // Attach the raw image without mounting, and find the EFI (FAT) slice.
    let out = Command::new("hdiutil")
        .args([
            "attach",
            "-imagekey",
            "diskimage-class=CRawDiskImage",
            "-nomount",
        ])
        .arg(raw)
        .output()
        .context("hdiutil attach")?;
    if !out.status.success() {
        bail!(
            "hdiutil attach failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let listing = String::from_utf8_lossy(&out.stdout);
    let esp_dev = listing
        .lines()
        .find(|l| l.contains("EFI") && !l.contains("GUID"))
        .and_then(|l| l.split_whitespace().next())
        .ok_or_else(|| anyhow::anyhow!("no EFI partition found in {}", raw.display()))?
        .to_string();
    let whole_disk = esp_dev
        .rfind('s')
        .map(|i| &esp_dev[..i])
        .unwrap_or(&esp_dev)
        .to_string();

    // Everything after attach must be balanced by a detach, so wrap the work.
    let result = mount_and_write(&esp_dev, env);
    let _ = Command::new("hdiutil")
        .arg("detach")
        .arg(&whole_disk)
        .output();
    result
}

#[cfg(target_os = "macos")]
fn mount_and_write(esp_dev: &str, env: &str) -> Result<()> {
    let mount = std::env::temp_dir().join(format!("bsdkrun-esp-{}", std::process::id()));
    std::fs::create_dir_all(&mount).context("creating ESP mountpoint")?;

    run(
        Command::new("diskutil")
            .arg("mount")
            .arg("-mountPoint")
            .arg(&mount)
            .arg(esp_dev)
            // Keep diskutil's chatter off stdout (the `freebsd` shortcut prints
            // the machine id there).
            .stdout(std::process::Stdio::null()),
        "diskutil mount (ESP)",
    )?;

    let write_result = (|| -> Result<()> {
        let dir = mount.join("EFI/freebsd");
        std::fs::create_dir_all(&dir).context("creating EFI/freebsd on ESP")?;
        std::fs::write(dir.join("loader.env"), env).context("writing loader.env")?;
        let _ = Command::new("dot_clean").arg(&mount).output();
        for junk in [".fseventsd", "EFI/._freebsd", "EFI/freebsd/._loader.env"] {
            let _ = std::fs::remove_dir_all(mount.join(junk));
            let _ = std::fs::remove_file(mount.join(junk));
        }
        Ok(())
    })();

    if let Err(e) = run(
        Command::new("diskutil")
            .arg("unmount")
            .arg(&mount)
            .stdout(std::process::Stdio::null()),
        "diskutil unmount (ESP)",
    ) {
        warn!("failed to unmount ESP cleanly: {e}");
    }
    let _ = std::fs::remove_dir(&mount);

    write_result
}

/// Linux: write FreeBSD's `loader.env` onto the image's FAT ESP via a partitioned
/// loop device. Loop-mounting needs privileges, so this is best-effort: if it
/// can't (e.g. not root), it warns and leaves the image as-is (the guest still
/// boots — it just may not have the serial console pre-configured).
///
/// EXPERIMENTAL / untested — BSD guests under KVM need validation on a Linux host.
#[cfg(not(target_os = "macos"))]
fn write_freebsd_loader_env(raw: &Path, env: &str) -> Result<()> {
    use crate::host::root_command;

    // losetup -Pf --show: attach with partition scanning, print the loop device.
    let out = root_command("losetup")
        .args(["-Pf", "--show"])
        .arg(raw)
        .output();
    let loopdev = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => {
            warn!(
                "couldn't attach a loop device for {} (needs root / losetup); skipping FreeBSD \
                 serial-console setup — boot may need console tweaks",
                raw.display()
            );
            return Ok(());
        }
    };
    // The ESP is the first partition on FreeBSD's GPT image.
    let esp = format!("{loopdev}p1");
    let result = (|| -> Result<()> {
        let mount = std::env::temp_dir().join(format!("bsdkrun-esp-{}", std::process::id()));
        std::fs::create_dir_all(&mount).context("creating ESP mountpoint")?;
        run(
            root_command("mount")
                .args(["-t", "vfat"])
                .arg(&esp)
                .arg(&mount),
            "mount (ESP)",
        )?;
        let write = (|| -> Result<()> {
            let dir = mount.join("EFI/freebsd");
            std::fs::create_dir_all(&dir).context("creating EFI/freebsd on ESP")?;
            std::fs::write(dir.join("loader.env"), env).context("writing loader.env")
        })();
        let _ = run(root_command("umount").arg(&mount), "umount (ESP)");
        let _ = std::fs::remove_dir(&mount);
        write
    })();
    let _ = root_command("losetup").arg("-d").arg(&loopdev).output();
    if let Err(e) = &result {
        warn!("FreeBSD serial-console setup failed: {e:#} — continuing");
    }
    Ok(())
}

/// Run a command, streaming its stdout/stderr, and error if it fails.
pub(crate) fn run(cmd: &mut Command, what: &str) -> Result<()> {
    let status = cmd.status().map_err(|e| spawn_error(cmd, what, e))?;
    if !status.success() {
        bail!("{what} exited with {status}");
    }
    Ok(())
}

/// Explain a failed spawn, naming the tool when it simply isn't installed.
///
/// bsdkrun shells out to a handful of host tools rather than linking their
/// libraries — `curl` for every download, `tar` for every archive. When one is
/// absent the raw error is `No such file or directory (os error 2)` attached to
/// whatever we were *doing*, which reads like the URL or the path was wrong and
/// sends you looking in the wrong place entirely.
pub(crate) fn spawn_error(cmd: &Command, what: &str, e: std::io::Error) -> anyhow::Error {
    let program = cmd.get_program().to_string_lossy().into_owned();
    if e.kind() == std::io::ErrorKind::NotFound {
        anyhow::anyhow!(
            "{what} needs `{program}`, which is not on PATH.{}",
            install_hint(&program)
        )
    } else {
        anyhow::Error::new(e).context(format!("spawning {program} for {what}"))
    }
}

/// How to get one of the host tools bsdkrun shells out to.
fn install_hint(program: &str) -> String {
    let pkg = match program {
        "curl" => "curl",
        "tar" => "tar (bsdtar or GNU tar)",
        "gzip" => "gzip",
        other => return format!(" Install {other} and try again."),
    };
    format!(
        " Install {pkg}: `brew install {program}` on macOS, \
         or your distribution's package of the same name."
    )
}
