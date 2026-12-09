//! Ultra-fast macOS APFS bulk directory reader using `getattrlistbulk(2)`.
//!
//! Unlike `std::fs::read_dir` + `entry.metadata()` (which issues 1 `lstat` syscall per file),
//! `getattrlistbulk` fetches names, object types, inodes, link counts, APFS physical allocated
//! sizes, and modification timestamps for dozens/hundreds of entries in a SINGLE kernel call.

use std::cell::RefCell;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const ATTR_BIT_MAP_COUNT: u16 = 5;

const ATTR_CMN_NAME: u32 = 0x0000_0001;
const ATTR_CMN_DEVID: u32 = 0x0000_0002;
const ATTR_CMN_OBJTYPE: u32 = 0x0000_0008;
const ATTR_CMN_MODTIME: u32 = 0x0000_0400;
const ATTR_CMN_FILEID: u32 = 0x0200_0000;
const ATTR_CMN_RETURNED_ATTRS: u32 = 0x8000_0000;

const ATTR_FILE_LINKCOUNT: u32 = 0x0000_0001;
const ATTR_FILE_ALLOCSIZE: u32 = 0x0000_0004;
const ATTR_FILE_DATALENGTH: u32 = 0x0000_0200;

const FSOPT_NOFOLLOW: u64 = 0x0000_0001;
const FSOPT_PACK_INVAL_ATTRS: u64 = 0x0000_0008;

const VREG: u32 = 1;
const VDIR: u32 = 2;
const VLNK: u32 = 5;

#[repr(C)]
struct AttrList {
    bitmapcount: u16,
    reserved: u16,
    commonattr: u32,
    volattr: u32,
    dirattr: u32,
    fileattr: u32,
    forkattr: u32,
}

unsafe extern "C" {
    fn getattrlistbulk(
        dirfd: libc::c_int,
        attr_list: *mut AttrList,
        attr_buf: *mut libc::c_void,
        buf_size: libc::size_t,
        options: u64,
    ) -> libc::c_int;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkObjKind {
    File,
    Dir,
    Symlink,
    Other,
}

#[derive(Debug, Clone)]
pub struct BulkEntry {
    pub name: String,
    pub kind: BulkObjKind,
    pub dev: u64,
    pub ino: u64,
    pub nlink: u32,
    /// Physical APFS size on disk (falls back to logical data length if inline/0).
    pub size_bytes: u64,
    pub mtime_secs: i64,
}

const BULK_BUF_SIZE: usize = 64 * 1024;

thread_local! {
    static THREAD_BUF: RefCell<Vec<u8>> = RefCell::new(vec![0u8; BULK_BUF_SIZE]);
}

#[inline]
fn read_u32(buf: &[u8], off: &mut usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let slice = buf.get(*off..end)?;
    *off = end;
    Some(u32::from_ne_bytes(slice.try_into().ok()?))
}

#[inline]
fn read_i32(buf: &[u8], off: &mut usize) -> Option<i32> {
    let end = off.checked_add(4)?;
    let slice = buf.get(*off..end)?;
    *off = end;
    Some(i32::from_ne_bytes(slice.try_into().ok()?))
}

#[inline]
fn read_u64(buf: &[u8], off: &mut usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    let slice = buf.get(*off..end)?;
    *off = end;
    Some(u64::from_ne_bytes(slice.try_into().ok()?))
}

#[inline]
fn read_i64(buf: &[u8], off: &mut usize) -> Option<i64> {
    let end = off.checked_add(8)?;
    let slice = buf.get(*off..end)?;
    *off = end;
    Some(i64::from_ne_bytes(slice.try_into().ok()?))
}

/// Read all entries of `dir` along with their APFS sizes, inodes, link counts, and mtimes
/// using macOS `getattrlistbulk(2)`, invoking `visit` for each entry without per-file `stat()`.
pub fn read_dir_bulk<F>(dir: &Path, mut visit: F) -> Result<(), std::io::Error>
where
    F: FnMut(BulkEntry),
{
    let cpath = CString::new(dir.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in path"))?;

    // Open directory read-only without following symlinks and without updating atime if possible.
    // SAFETY: `cpath` is a valid NUL-terminated C string.
    let fd = unsafe {
        libc::open(
            cpath.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }

    struct FdGuard(libc::c_int);
    impl Drop for FdGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid open file descriptor owned by this guard.
            unsafe {
                libc::close(self.0);
            }
        }
    }
    let _fd_guard = FdGuard(fd);

    let mut attr_list = AttrList {
        bitmapcount: ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: ATTR_CMN_RETURNED_ATTRS
            | ATTR_CMN_NAME
            | ATTR_CMN_DEVID
            | ATTR_CMN_OBJTYPE
            | ATTR_CMN_MODTIME
            | ATTR_CMN_FILEID,
        volattr: 0,
        dirattr: 0,
        fileattr: ATTR_FILE_LINKCOUNT | ATTR_FILE_ALLOCSIZE | ATTR_FILE_DATALENGTH,
        forkattr: 0,
    };

    THREAD_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        loop {
            // SAFETY: `fd` is open, `attr_list` is valid, and `buf` has length `BULK_BUF_SIZE`.
            let count = unsafe {
                getattrlistbulk(
                    fd,
                    &mut attr_list,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    FSOPT_NOFOLLOW | FSOPT_PACK_INVAL_ATTRS,
                )
            };

            if count < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if count == 0 {
                return Ok(());
            }

            let mut entry_start = 0usize;
            for _ in 0..count {
                let mut cur = entry_start;
                let Some(entry_len) = read_u32(&buf, &mut cur).map(|v| v as usize) else {
                    break;
                };
                if entry_len == 0 || entry_start + entry_len > buf.len() {
                    break;
                }
                let entry_end = entry_start + entry_len;
                entry_start = entry_end;

                // attribute_set_t (5 x u32)
                let Some(ret_common) = read_u32(&buf, &mut cur) else { continue };
                let Some(_ret_vol) = read_u32(&buf, &mut cur) else { continue };
                let Some(_ret_dir) = read_u32(&buf, &mut cur) else { continue };
                let Some(ret_file) = read_u32(&buf, &mut cur) else { continue };
                let Some(_ret_fork) = read_u32(&buf, &mut cur) else { continue };

                // 1) ATTR_CMN_NAME (attrreference_t: i32 offset, u32 length)
                let mut name = String::new();
                if ret_common & ATTR_CMN_NAME != 0 {
                    let ref_pos = cur;
                    let Some(data_off) = read_i32(&buf, &mut cur) else { continue };
                    let Some(data_len) = read_u32(&buf, &mut cur) else { continue };
                    if data_off >= 0 && data_len > 0 {
                        let s_start = ref_pos.saturating_add(data_off as usize);
                        let s_end = s_start.saturating_add(data_len as usize).min(entry_end);
                        if s_start < s_end {
                            let raw = &buf[s_start..s_end];
                            let trimmed = match raw.iter().position(|&b| b == 0) {
                                Some(nul) => &raw[..nul],
                                None => raw,
                            };
                            name = String::from_utf8_lossy(trimmed).into_owned();
                        }
                    }
                }

                // 2) ATTR_CMN_DEVID (dev_t = i32)
                let mut dev = 0u64;
                if ret_common & ATTR_CMN_DEVID != 0
                    && let Some(d) = read_i32(&buf, &mut cur)
                {
                    dev = d as u64;
                }

                // 3) ATTR_CMN_OBJTYPE (u32)
                let mut kind = BulkObjKind::Other;
                if ret_common & ATTR_CMN_OBJTYPE != 0
                    && let Some(t) = read_u32(&buf, &mut cur)
                {
                    kind = match t {
                        VREG => BulkObjKind::File,
                        VDIR => BulkObjKind::Dir,
                        VLNK => BulkObjKind::Symlink,
                        _ => BulkObjKind::Other,
                    };
                }

                // 4) ATTR_CMN_MODTIME (struct timespec: i64 tv_sec, i64 tv_nsec)
                let mut mtime_secs = 0i64;
                if ret_common & ATTR_CMN_MODTIME != 0 {
                    if let Some(sec) = read_i64(&buf, &mut cur) {
                        mtime_secs = sec;
                    }
                    let _ = read_i64(&buf, &mut cur); // tv_nsec
                }

                // 5) ATTR_CMN_FILEID (u64)
                let mut ino = 0u64;
                if ret_common & ATTR_CMN_FILEID != 0
                    && let Some(id) = read_u64(&buf, &mut cur)
                {
                    ino = id;
                }

                // 6) File-specific attributes (present for VREG)
                let mut nlink = 1u32;
                let mut alloc_size = 0u64;
                let mut data_len = 0u64;

                if ret_file & ATTR_FILE_LINKCOUNT != 0
                    && let Some(nl) = read_u32(&buf, &mut cur)
                {
                    nlink = nl;
                }
                if ret_file & ATTR_FILE_ALLOCSIZE != 0
                    && let Some(asz) = read_i64(&buf, &mut cur)
                    && asz > 0
                {
                    alloc_size = asz as u64;
                }
                if ret_file & ATTR_FILE_DATALENGTH != 0
                    && let Some(dlen) = read_i64(&buf, &mut cur)
                    && dlen > 0
                {
                    data_len = dlen as u64;
                }

                if name.is_empty() || name == "." || name == ".." {
                    continue;
                }

                let size_bytes = if alloc_size > 0 { alloc_size } else { data_len };
                visit(BulkEntry {
                    name,
                    kind,
                    dev,
                    ino,
                    nlink,
                    size_bytes,
                    mtime_secs,
                });
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bulk_reads_files_and_dirs_accurately() {
        let dir = std::env::temp_dir().join("macpulse_bulk_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("hello.bin"), vec![42u8; 12_345]).unwrap();

        let mut names = Vec::new();
        let mut found_size = 0u64;
        read_dir_bulk(&dir, |e| {
            if e.name == "hello.bin" {
                assert_eq!(e.kind, BulkObjKind::File);
                found_size = e.size_bytes;
            }
            names.push((e.name, e.kind));
        })
        .unwrap();

        assert!(names.iter().any(|(n, k)| n == "sub" && *k == BulkObjKind::Dir));
        assert!(found_size >= 12_288);
        let _ = fs::remove_dir_all(&dir);
    }
}
