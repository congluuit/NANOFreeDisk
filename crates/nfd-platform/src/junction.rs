//! Directory junctions: an NTFS mount-point reparse point whose target is a folder
//! (what `mklink /J` makes). Moving an app's folder to another drive leaves one at
//! the old path so the app keeps finding its data there (`docs/ZALO.md`).
//!
//! Junctions need no administrator rights and no Developer Mode, unlike directory
//! symbolic links, and they work for any local target volume. They cannot point at
//! a network share, which is fine: a moved folder must stay on a local drive.
//!
//! * [`create`] makes an empty folder and turns it into a junction
//!   (`FSCTL_SET_REPARSE_POINT`).
//! * [`target`] reads where a junction or a symbolic link points (also when the
//!   target is gone).
//! * [`remove`] deletes the link itself, never what it points at.

use std::io;
use std::path::{Path, PathBuf};

use crate::fsinfo::{self, LinkKind};

/// `IO_REPARSE_TAG_MOUNT_POINT`.
const MOUNT_POINT_TAG: u32 = 0xA000_0003;
/// `MAXIMUM_REPARSE_DATA_BUFFER_SIZE`.
const MAX_BUFFER: usize = 16 * 1024;

/// Make `link` (must not exist) a junction to the folder `target` (absolute; it
/// does not have to exist yet). Windows only.
///
/// # Errors
/// `link` exists, `target` is relative or a network path, the volume does not
/// support reparse points, or the OS refuses. A half-made `link` is removed.
pub fn create(link: &Path, target: &Path) -> io::Result<()> {
    imp::create(link, target)
}

/// Where the junction or symbolic link `link` points, as a plain absolute path
/// (`E:\Data\ZaloData`, no `\\?\` or `\??\` prefix). Works for broken links too.
///
/// # Errors
/// `link` is not a link, or cannot be read.
pub fn target(link: &Path) -> io::Result<PathBuf> {
    let raw = std::fs::read_link(link)?;
    Ok(plain(&raw))
}

/// Delete the junction or directory symbolic link `link`, leaving its target as it
/// is.
///
/// # Errors
/// `link` is not a link (nothing is deleted), or the OS refuses.
pub fn remove(link: &Path) -> io::Result<()> {
    let info = fsinfo::file_info(link)?;
    if !matches!(info.link, LinkKind::Junction | LinkKind::Symlink) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a junction or symbolic link",
        ));
    }
    // a directory link goes with RemoveDirectory, a file link with DeleteFile; both
    // remove the link and never touch the target
    std::fs::remove_dir(link).or_else(|_| std::fs::remove_file(link))
}

/// `path` without the `\\?\` / `\??\` prefixes Windows puts on link targets
/// (`\\?\UNC\server\share` becomes `\\server\share`).
#[must_use]
pub fn plain(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix(r"\??\")) {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// `REPARSE_DATA_BUFFER` of a junction to `target` (a plain `C:\…` path): tag,
/// data length, reserved; then the mount-point header (substitute name offset and
/// length, print name offset and length) and both names, each NUL-terminated. The
/// substitute name is the NT path `\??\C:\…`, the print name what `dir` shows.
///
/// # Errors
/// `target` is not a drive-letter path, or too long for a reparse point.
pub fn mount_point_buffer(target: &str) -> io::Result<Vec<u8>> {
    let target = target.trim_end_matches(['\\', '/']);
    let bytes = target.as_bytes();
    let drive_path = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if !drive_path {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a junction target must be a local drive path",
        ));
    }
    // a bare drive keeps its backslash (`\??\E:\`), like mklink writes it
    let print = if target.len() == 2 {
        format!(r"{target}\")
    } else {
        target.replace('/', "\\")
    };
    let substitute: Vec<u16> = format!(r"\??\{print}").encode_utf16().collect();
    let print: Vec<u16> = print.encode_utf16().collect();
    let sub_len = substitute.len() * 2;
    let print_len = print.len() * 2;
    // mount-point header (8) + both names + their NULs
    let data_len = 8 + sub_len + 2 + print_len + 2;
    if 8 + data_len > MAX_BUFFER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "junction target too long",
        ));
    }
    let as_u16 = |n: usize| u16::try_from(n).unwrap_or(u16::MAX).to_le_bytes();
    let mut buf = Vec::with_capacity(8 + data_len);
    buf.extend_from_slice(&MOUNT_POINT_TAG.to_le_bytes());
    buf.extend_from_slice(&as_u16(data_len));
    buf.extend_from_slice(&[0, 0]);
    buf.extend_from_slice(&as_u16(0));
    buf.extend_from_slice(&as_u16(sub_len));
    buf.extend_from_slice(&as_u16(sub_len + 2));
    buf.extend_from_slice(&as_u16(print_len));
    for unit in substitute
        .iter()
        .chain([&0u16])
        .chain(&print)
        .chain([&0u16])
    {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(buf)
}

#[cfg(windows)]
mod imp {
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

    pub(super) fn create(link: &Path, target: &Path) -> io::Result<()> {
        if !target.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a junction target must be absolute",
            ));
        }
        let plain = super::plain(target);
        let buf = super::mount_point_buffer(&plain.to_string_lossy())?;
        std::fs::create_dir(link)?;
        let set = || -> io::Result<()> {
            let dir = OpenOptions::new()
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(link)?;
            let mut returned = 0u32;
            // SAFETY: `buf` is a complete REPARSE_DATA_BUFFER of `buf.len()` readable
            // bytes; no output buffer; synchronous call on a handle we own.
            let ok = unsafe {
                DeviceIoControl(
                    dir.as_raw_handle(),
                    FSCTL_SET_REPARSE_POINT,
                    buf.as_ptr().cast(),
                    buf.len() as u32,
                    ptr::null_mut(),
                    0,
                    &mut returned,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        set().inspect_err(|_| {
            let _ = std::fs::remove_dir(link);
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::path::Path;

    pub(super) fn create(_link: &Path, _target: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "directory junctions are an NTFS feature",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_link_prefixes() {
        assert_eq!(
            plain(Path::new(r"\??\E:\X\ZaloData")),
            Path::new(r"E:\X\ZaloData")
        );
        assert_eq!(plain(Path::new(r"\\?\E:\X")), Path::new(r"E:\X"));
        assert_eq!(
            plain(Path::new(r"\\?\UNC\srv\share")),
            Path::new(r"\\srv\share")
        );
        assert_eq!(plain(Path::new(r"E:\X")), Path::new(r"E:\X"));
    }

    #[test]
    fn mount_point_buffer_layout() {
        let buf = mount_point_buffer(r"E:\Data\").expect("buffer");
        let u16_at = |i: usize| u16::from_le_bytes([buf[i], buf[i + 1]]);
        assert_eq!(
            u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
            MOUNT_POINT_TAG
        );
        let sub: Vec<u16> = r"\??\E:\Data".encode_utf16().collect();
        let print: Vec<u16> = r"E:\Data".encode_utf16().collect();
        assert_eq!(
            usize::from(u16_at(4)),
            8 + sub.len() * 2 + 2 + print.len() * 2 + 2
        );
        assert_eq!(buf.len(), 8 + usize::from(u16_at(4)));
        assert_eq!(u16_at(8), 0);
        assert_eq!(usize::from(u16_at(10)), sub.len() * 2);
        assert_eq!(usize::from(u16_at(12)), sub.len() * 2 + 2);
        assert_eq!(usize::from(u16_at(14)), print.len() * 2);
        let name = |off: usize, len: usize| {
            let units: Vec<u16> = buf[16 + off..16 + off + len]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        };
        assert_eq!(name(0, sub.len() * 2), r"\??\E:\Data");
        assert_eq!(name(sub.len() * 2 + 2, print.len() * 2), r"E:\Data");
    }

    #[test]
    fn mount_point_buffer_refuses_what_a_junction_cannot_hold() {
        assert!(mount_point_buffer(r"\\server\share\x").is_err());
        assert!(mount_point_buffer("relative").is_err());
        assert!(mount_point_buffer(&format!(r"E:\{}", "a".repeat(9000))).is_err());
        assert!(mount_point_buffer("E:").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn junction_round_trip_leaves_the_target_alone() {
        let dir = tempfile::tempdir().expect("tmp");
        let target = dir.path().join("real");
        std::fs::create_dir(&target).expect("mkdir");
        std::fs::write(target.join("a.txt"), b"kept").expect("write");
        let link = dir.path().join("link");
        create(&link, &target).expect("junction");
        assert_eq!(
            fsinfo::file_info(&link).expect("info").link,
            LinkKind::Junction
        );
        assert_eq!(std::fs::read(link.join("a.txt")).expect("through"), b"kept");
        assert_eq!(
            std::fs::canonicalize(&link).expect("canon"),
            std::fs::canonicalize(&target).expect("canon")
        );
        assert_eq!(
            target_eq(&super::target(&link).expect("target")),
            target_eq(&target)
        );
        assert!(create(&link, &target).is_err(), "never overwrites");
        remove(&link).expect("remove");
        assert!(!link.exists());
        assert_eq!(std::fs::read(target.join("a.txt")).expect("kept"), b"kept");
        assert!(remove(&target).is_err(), "a real folder is not a link");
        assert!(target.exists());
    }

    #[cfg(windows)]
    #[test]
    fn broken_junction_still_reads_its_target() {
        let dir = tempfile::tempdir().expect("tmp");
        let target = dir.path().join("gone");
        let link = dir.path().join("link");
        create(&link, &target).expect("junction to a missing folder");
        assert!(!link.exists(), "following it fails");
        assert_eq!(
            target_eq(&super::target(&link).expect("target")),
            target_eq(&target)
        );
        remove(&link).expect("remove");
    }

    #[cfg(windows)]
    fn target_eq(p: &Path) -> String {
        plain(p).to_string_lossy().to_lowercase()
    }
}
