// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2026 Tsiry Sandratraina
use std::ffi::{CStr, CString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const ORIGIN: &CStr = c"trusted.overlay.origin";
const METACOPY: &CStr = c"trusted.overlay.metacopy";

fn has_attribute(path: &CStr, name: &CStr) -> io::Result<bool> {
    let result = unsafe { libc::lgetxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0) };
    if result >= 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENODATA) => Ok(false),
        _ => Err(error),
    }
}

fn detach_origin(path: &Path) -> io::Result<()> {
    let raw = CString::new(path.as_os_str().as_bytes())?;
    if !has_attribute(&raw, ORIGIN)? {
        return Ok(());
    }
    // Metadata-only files still need the lower file for their data. Retain
    // those attributes and fail the boot instead of materializing empty files.
    if has_attribute(&raw, METACOPY)? {
        return Err(io::Error::other(
            "metadata-only copy still depends on its base",
        ));
    }
    // Work on the inode itself, including when it is a symlink. No file data,
    // ownership, whiteout or path-based redirect is changed.
    if unsafe { libc::lremovexattr(raw.as_ptr(), ORIGIN.as_ptr()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Drop previous boots' virtio-fs inode references before OverlayFS can
/// resolve them against a new virtio-fs session. Each boot can create new
/// origins, so this runs on every mount, including on cloned branch disks.
pub(super) fn prepare(root: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::Error::other("the upper layer must be a directory"));
    }
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                // The legacy mount used redirects for directory renames.
                // Leave directory metadata for OverlayFS's path lookup.
                directories.push(path);
            } else {
                detach_origin(&path)
                    .map_err(|error| io::Error::other(format!("{}: {error}", path.display())))?;
            }
        }
    }
    Ok(())
}
