//! Bionic AArch64 file imports over the same in-memory disk as java.io.
use crate::jfile::{self, NativeFd, OsStatData, VfsHandle, OS_EBADF, OS_EINVAL};
use rd_ndk::elf::Abi;
use rd_ndk::runtime::{Return, Runtime, Trap};
use rd_ndk::RdError;
use std::collections::BTreeMap;

// The network runtime owns descriptors 100..228.
const FIRST_FD: i32 = 256;
const PATH_MAX: usize = 4096;
const MAX_IO: u64 = 16 * 1024 * 1024;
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

#[derive(Debug, Default)]
pub(super) struct Files(BTreeMap<i32, File>);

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
        let [a, b, c, d, ..] = trap.args.as_slice() else {
            return Err(super::ndk("short AArch64 argument register set"));
        };
        match self.call(disk, rt, name, [*a, *b, *c, *d]) {
            Ok(Some(bits)) => Ok(Some(Return {
                bits,
                fp_bits: None,
            })),
            Ok(None) => Ok(None),
            Err(Error::Errno(errno)) => rt.native_error_return(errno as u32).map(Some),
            Err(Error::Worker(error)) => Err(error),
        }
    }

    fn open(&mut self, disk: &VfsHandle, path: &str, flags: i32, mode: i32) -> Result<u64, i32> {
        let fd = (FIRST_FD..FIRST_FD + 1024)
            .find(|n| !self.0.contains_key(n))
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
        self.0.insert(fd, File { handle, flags });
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
                    let fd = self.0.get(&key).ok_or(OS_EBADF)?.handle.number(disk)?;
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
                let file = self.0.remove(&key).ok_or(OS_EBADF)?;
                file.handle.number(disk)?;
                0
            }
            "fcntl" => {
                let file = self.0.get_mut(&key).ok_or(OS_EBADF)?;
                file.handle.number(disk)?;
                file.control(rt, b as i32, c)?
            }
            "read" | "pread" | "pread64" | "write" | "pwrite" | "pwrite64" => {
                let fd = self.0.get(&key).ok_or(OS_EBADF)?.handle.number(disk)?;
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
                let fd = self.0.get(&key).ok_or(OS_EBADF)?.handle.number(disk)?;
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
