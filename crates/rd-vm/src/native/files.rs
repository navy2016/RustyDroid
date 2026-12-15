//! Bionic AArch64 file imports over the same in-memory disk as java.io.
use crate::jfile::{self, NativeFd, NativeMapping, OsStatData, VfsHandle, OS_EBADF, OS_EINVAL};
use rd_ndk::elf::Abi;
use rd_ndk::runtime::{Return, Runtime, Trap, FILE_MAP_END, FILE_MAP_START};
use rd_ndk::RdError;
use std::collections::BTreeMap;

// The network runtime owns descriptors 100..228.
const FIRST_FD: i32 = 256;
const PATH_MAX: usize = 4096;
const MAX_IO: u64 = 16 * 1024 * 1024;
const PAGE: u64 = 4096;
const MAP_SHARED: u32 = 1;
const MAP_PRIVATE: u32 = 2;
const ENOMEM: i32 = 12;
const EOPNOTSUPP: i32 = 95;
const EFAULT: i32 = 14;
const ENAMETOOLONG: i32 = 36;
const O_DIRECTORY: i32 = 0x4000;
const O_NOFOLLOW: i32 = 0x8000;
const O_LARGEFILE: i32 = 0x20000;
const O_CLOEXEC: i32 = 0x80000;

#[derive(Debug)]
struct File {
    handle: NativeFd,
    flags: i32,
}

#[derive(Debug)]
struct View {
    backing: NativeMapping,
    size: u64,
    writable: bool,
    // Private copies live only in the worker. Shared views need a merge baseline.
    shadow: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
pub(super) struct Files {
    fds: BTreeMap<i32, File>,
    views: BTreeMap<u64, View>,
    pub(super) first_mmap: Option<serde_json::Value>,
}

enum Error {
    Errno(i32),
    Worker(RdError),
}

impl From<i32> for Error {
    fn from(errno: i32) -> Self {
        Self::Errno(errno)
    }
}

impl From<RdError> for Error {
    fn from(error: RdError) -> Self {
        Self::Worker(error)
    }
}

fn path(rt: &mut Runtime, ptr: u64) -> Result<String, Error> {
    if ptr == 0 {
        return Err(EFAULT.into());
    }
    let bytes = rt.c_string_bounded(ptr, PATH_MAX)?;
    if bytes.len() == PATH_MAX {
        return Err(ENAMETOOLONG.into());
    }
    String::from_utf8(bytes).map_err(|_| Error::Errno(84))
}

// Android arm64 struct stat has 32-bit mode, link count and block size.
// Padding and the final two reserved words must not contain host data.
fn stat_bytes(s: &OsStatData) -> [u8; 128] {
    let mut out = [0; 128];
    out[0..8].copy_from_slice(&s.dev.to_le_bytes());
    out[8..16].copy_from_slice(&s.ino.to_le_bytes());
    out[16..20].copy_from_slice(&s.mode.to_le_bytes());
    out[20..24].copy_from_slice(&(s.nlink as u32).to_le_bytes());
    out[24..28].copy_from_slice(&s.uid.to_le_bytes());
    out[28..32].copy_from_slice(&s.gid.to_le_bytes());
    out[32..40].copy_from_slice(&s.rdev.to_le_bytes());
    out[48..56].copy_from_slice(&s.size.to_le_bytes());
    out[56..60].copy_from_slice(&(s.blksize as i32).to_le_bytes());
    out[64..72].copy_from_slice(&s.blocks.to_le_bytes());
    for (i, ms) in [(72, s.atime_ms), (88, s.mtime_ms), (104, s.ctime_ms)] {
        let seconds = ms.div_euclid(1000);
        let nanos = ms.rem_euclid(1000) * 1_000_000;
        out[i..i + 8].copy_from_slice(&seconds.to_le_bytes());
        out[i + 8..i + 16].copy_from_slice(&nanos.to_le_bytes());
    }
    out
}

impl Files {
    pub(super) fn dispatch(
        &mut self,
        disk: &VfsHandle,
        rt: &mut Runtime,
        name: &str,
        trap: &Trap,
    ) -> rd_ndk::Result<Option<Return>> {
        if rt.abi != Abi::Arm64 {
            return Ok(None);
        }
        let &[a, b, c, d, e, f, ..] = trap.args.as_slice() else {
            return Err(super::ndk("short AArch64 argument register set"));
        };
        let truncate = matches!(name, "open" | "open64") && b & 0o1000 != 0;
        let inode = match name {
            "read" | "pread" | "pread64" | "fsync" | "fdatasync" => self.inode(a),
            "write" | "pwrite" | "pwrite64" | "ftruncate" => self.inode(a),
            "mmap" | "mmap64" => self.inode(e),
            _ => None,
        };
        if inode.is_some() || truncate {
            self.sync(disk, rt, inode, true)?;
        }
        let result = match name {
            "mmap" | "mmap64" => self.mmap(disk, rt, [a, b, c, d, e, f]).map(Some),
            "munmap" => self.sync_view(rt, a, b, true).map(Some),
            "msync" if matches!(c as u32, 1 | 4) => self.sync_view(rt, a, b, false).map(Some),
            "msync" => Err(OS_EINVAL.into()),
            "mremap" => Err(EOPNOTSUPP.into()),
            _ => self.call(disk, rt, name, [a, b, c, d]),
        };
        let modified = matches!(name, "write" | "pwrite" | "pwrite64" | "ftruncate");
        if (truncate || (modified && inode.is_some())) && matches!(result, Ok(Some(_))) {
            self.sync(disk, rt, inode, false)?;
        }
        match result {
            Ok(Some(bits)) => Ok(Some(Return {
                bits,
                fp_bits: None,
            })),
            Ok(None) => Ok(None),
            Err(Error::Errno(errno)) => rt.native_error_return(errno as u32).map(Some),
            Err(Error::Worker(error)) => Err(error),
        }
    }

    fn inode(&self, fd: u64) -> Option<i64> {
        self.fds.get(&(fd as i32)).map(|file| file.handle.inode())
    }

    pub(super) fn sync(
        &mut self,
        disk: &VfsHandle,
        rt: &mut Runtime,
        inode: Option<i64>,
        writeback: bool,
    ) -> rd_ndk::Result<()> {
        let mut stale = Vec::new();
        for (&base, view) in &mut self.views {
            if inode.is_some_and(|ino| ino != view.backing.ino) {
                continue;
            }
            if !view.backing.valid(disk) {
                stale.push(base);
            } else {
                view.sync(rt, base, writeback)?;
            }
        }
        for base in stale {
            rt.unmap_file_data(base, self.views[&base].size)?;
            self.views.remove(&base);
        }
        Ok(())
    }

    fn sync_view(
        &mut self,
        rt: &mut Runtime,
        base: u64,
        len: u64,
        unmap: bool,
    ) -> Result<u64, Error> {
        let view = self.views.get_mut(&base).ok_or(OS_EINVAL)?;
        if len.checked_next_multiple_of(PAGE) != Some(view.size) {
            return Err(OS_EINVAL.into());
        }
        view.sync(rt, base, true)?;
        if unmap {
            rt.unmap_file_data(base, view.size)?;
            self.views.remove(&base);
        }
        Ok(0)
    }

    fn mmap(
        &mut self,
        disk: &VfsHandle,
        rt: &mut Runtime,
        [hint, len, prot, flags, fd, offset]: [u64; 6],
    ) -> Result<u64, Error> {
        let (prot, flags, fd) = (prot as u32, flags as u32, fd as i32);
        let file = self.fds.get(&fd);
        let result = (|| {
            if len == 0 || !offset.is_multiple_of(PAGE) || offset > i64::MAX as u64 {
                return Err(OS_EINVAL.into());
            }
            if prot & 4 != 0 {
                return Err(jfile::OS_EACCES.into());
            }
            if flags & 3 == 0 {
                return Err(OS_EINVAL.into());
            }
            if !matches!(flags, MAP_SHARED | MAP_PRIVATE) || !matches!(prot, 1 | 3) {
                return Err(EOPNOTSUPP.into());
            }
            if len > FILE_MAP_END - FILE_MAP_START || self.views.len() >= 128 {
                return Err(ENOMEM.into());
            }
            let size = len.next_multiple_of(PAGE);
            let writable = prot == 3;
            let shared = flags == MAP_SHARED;
            let handle = &file.ok_or(OS_EBADF)?.handle;
            let mut base = FILE_MAP_START;
            for (&address, view) in &self.views {
                // Two independent worker pages cannot model immediate shared aliases.
                let start = view.backing.offset as u64;
                if shared
                    && view.shadow.is_some()
                    && view.backing.ino == handle.inode()
                    && offset < start + view.size
                    && start < offset + size
                {
                    return Err(EOPNOTSUPP.into());
                }
                if base <= address && base + size > address {
                    base = address + view.size;
                }
            }
            if base + size > FILE_MAP_END {
                return Err(ENOMEM.into());
            }
            let writeback = shared && writable;
            let (backing, image) = handle.mapping(disk, offset, size as usize, writeback)?;
            if let Err(error) = rt.map_file_data(base, &image, writable) {
                return Err(if error.code == "NATIVE_OOM" {
                    Error::Errno(ENOMEM)
                } else {
                    Error::Worker(error)
                });
            }
            self.views.insert(
                base,
                View {
                    backing,
                    size,
                    writable,
                    shadow: shared.then_some(image),
                },
            );
            Ok(base)
        })();
        if self.first_mmap.is_none() {
            let suffix = file
                .and_then(|f| f.handle.number(disk).ok())
                .and_then(|n| jfile::os_fd_path(disk, n).ok())
                .map(|path| path.ends_with("-shm"));
            let errno = match &result {
                Err(Error::Errno(n)) => Some(*n),
                _ => None,
            };
            self.first_mmap = Some(serde_json::json!({
                "hint": hint, "length": len, "prot": prot, "flags": flags,
                "fd": fd, "offset": offset, "shm_suffix": suffix,
                "address": result.as_ref().ok(), "errno": errno,
            }));
        }
        result
    }

    fn open(&mut self, disk: &VfsHandle, path: &str, flags: i32, mode: i32) -> Result<u64, i32> {
        let fd = (FIRST_FD..FIRST_FD + 1024)
            .find(|n| !self.fds.contains_key(n))
            .ok_or(jfile::OS_EMFILE)?;
        // AArch64 O_DIRECTORY differs from the virtual android.system.Os bit.
        // The disk has no symbolic links. O_NOFOLLOW is always satisfied.
        let mut vfs_flags = flags & !(O_DIRECTORY | O_NOFOLLOW | O_LARGEFILE | O_CLOEXEC);
        if vfs_flags & 0x10000 != 0 {
            return Err(OS_EINVAL);
        }
        if flags & O_DIRECTORY != 0 {
            vfs_flags |= jfile::OS_O_DIRECTORY;
        }
        let handle = NativeFd::open(disk, path, vfs_flags, mode)?;
        self.fds.insert(fd, File { handle, flags });
        Ok(fd as u64)
    }

    fn call(
        &mut self,
        disk: &VfsHandle,
        rt: &mut Runtime,
        name: &str,
        [a, b, c, d]: [u64; 4],
    ) -> Result<Option<u64>, Error> {
        let key = a as i32;
        let result = match name {
            "stat" | "lstat" | "fstat" => {
                if b == 0 {
                    return Err(EFAULT.into());
                }
                let stat = if name == "fstat" {
                    let fd = self.fds.get(&key).ok_or(OS_EBADF)?.handle.number(disk)?;
                    jfile::os_fstat(disk, fd)?
                } else {
                    jfile::os_stat(disk, &path(rt, a)?)?
                };
                rt.write(b, &stat_bytes(&stat))?;
                0
            }
            "open" | "open64" => self.open(disk, &path(rt, a)?, b as i32, c as i32)?,
            "access" => {
                let file = path(rt, a)?;
                if !jfile::os_access(disk, &file, b as i32)? {
                    jfile::os_stat(disk, &file)?;
                    return Err(jfile::OS_EACCES.into());
                }
                0
            }
            "readlink" => {
                jfile::os_stat(disk, &path(rt, a)?)?;
                return Err(OS_EINVAL.into());
            }
            "mkdir" => {
                jfile::os_mkdir(disk, &path(rt, a)?, b as i32)?;
                0
            }
            "unlink" => {
                jfile::os_unlink(disk, &path(rt, a)?)?;
                0
            }
            "read" | "write" | "fcntl" | "close" if key < FIRST_FD => return Ok(None),
            "close" => {
                let file = self.fds.remove(&key).ok_or(OS_EBADF)?;
                file.handle.number(disk)?;
                0
            }
            "fcntl" => {
                let file = self.fds.get_mut(&key).ok_or(OS_EBADF)?;
                file.handle.number(disk)?;
                file.control(rt, b as i32, c)?
            }
            "read" | "pread" | "pread64" | "write" | "pwrite" | "pwrite64" => {
                let fd = self.fds.get(&key).ok_or(OS_EBADF)?.handle.number(disk)?;
                if c > MAX_IO {
                    return Err(OS_EINVAL.into());
                }
                if c == 0 {
                    return Ok(Some(0));
                }
                if b == 0 {
                    return Err(EFAULT.into());
                }
                if matches!(name, "write" | "pwrite" | "pwrite64") {
                    let bytes = rt.read(b, c as usize)?;
                    let count = if name == "write" {
                        jfile::os_write(disk, fd, &bytes)?
                    } else {
                        jfile::os_pwrite(disk, fd, &bytes, d as i64)?
                    };
                    count as u64
                } else {
                    let bytes = if name == "read" {
                        jfile::os_read(disk, fd, c as usize)?
                    } else {
                        jfile::os_pread(disk, fd, c as usize, d as i64)?
                    };
                    if !bytes.is_empty() {
                        rt.write(b, &bytes)?;
                    }
                    bytes.len() as u64
                }
            }
            "lseek" | "fsync" | "fdatasync" | "ftruncate" | "fchmod" | "fchown" => {
                let fd = self.fds.get(&key).ok_or(OS_EBADF)?.handle.number(disk)?;
                match name {
                    "lseek" => {
                        let pos = jfile::os_lseek(disk, fd, b as i64, c as i32)?;
                        return Ok(Some(pos as u64));
                    }
                    "ftruncate" => jfile::os_ftruncate(disk, fd, b as i64)?,
                    "fchmod" => jfile::os_fchmod(disk, fd, b as i32)?,
                    "fchown" => jfile::os_fchown(disk, fd, b as i32, c as i32)?,
                    _ => jfile::os_fsync(disk, fd)?,
                }
                0
            }
            _ => return Ok(None),
        };
        Ok(Some(result))
    }
}

impl View {
    fn sync(&mut self, rt: &mut Runtime, base: u64, writeback: bool) -> rd_ndk::Result<()> {
        let Some(shadow) = &mut self.shadow else {
            return Ok(());
        };
        let guest = if self.writable && writeback {
            Some(rt.read_file_data(base)?)
        } else {
            None
        };
        if let Some((len, changed)) = self.backing.sync(shadow, guest.as_deref()) {
            rt.refresh_file_data(base, shadow, len, changed)?;
        }
        Ok(())
    }
}

impl File {
    fn control(&mut self, rt: &mut Runtime, cmd: i32, arg: u64) -> Result<u64, Error> {
        match cmd {
            1 => Ok(u64::from(self.flags & O_CLOEXEC != 0)),
            2 => {
                self.flags = (self.flags & !O_CLOEXEC) | ((arg as i32 & 1) * O_CLOEXEC);
                Ok(0)
            }
            3 => Ok((self.flags & !(O_CLOEXEC | 0o1700)) as u64),
            // POSIX record locks belong to the process. The session disk has
            // only one guest process, whose own locks never conflict.
            5..=7 => {
                if arg == 0 {
                    return Err(EFAULT.into());
                }
                let lock = rt.read(arg, 32)?;
                let [lo, hi, base_lo, base_hi, ..] = lock.as_slice() else {
                    return Err(EFAULT.into());
                };
                let kind = i16::from_le_bytes([*lo, *hi]);
                let whence = i16::from_le_bytes([*base_lo, *base_hi]);
                let mode = self.flags & 3;
                if !(0..=2).contains(&kind) || !(0..=2).contains(&whence) {
                    return Err(OS_EINVAL.into());
                }
                if cmd == 5 {
                    rt.write(arg, &2_i16.to_le_bytes())?;
                } else if (kind == 1 && mode == 0) || (kind == 0 && mode == 1) {
                    return Err(OS_EBADF.into());
                }
                Ok(0)
            }
            _ => Err(OS_EINVAL.into()),
        }
    }
}
