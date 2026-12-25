use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutableIdentity {
    bytes: u64,
    sha256: [u8; 32],
}

impl ExecutableIdentity {
    fn of_reader(mut reader: impl Read) -> io::Result<Self> {
        let mut hasher = Sha256::new();
        let mut bytes = 0_u64;
        let mut chunk = vec![0_u8; 64 * 1024];
        loop {
            let read = match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            hasher.update(&chunk[..read]);
            bytes += read as u64;
        }
        Ok(Self {
            bytes,
            sha256: hasher.finalize().into(),
        })
    }

    pub fn of_file(path: &Path) -> io::Result<Self> {
        Self::of_reader(File::open(path)?)
    }

    pub fn matches_file(&self, file: File) -> io::Result<bool> {
        if file.metadata()?.len() != self.bytes {
            return Ok(false);
        }
        Ok(&Self::of_reader(file.take(self.bytes))? == self)
    }

    pub fn key(&self) -> (u64, [u8; 32]) {
        (self.bytes, self.sha256)
    }
}

const DESKTOP_MARKER: &[u8; 16] = b"sesame-peer-v1!!";

pub fn desktop_stamp(desktop: &Path) -> io::Result<Vec<u8>> {
    let identity = ExecutableIdentity::of_file(desktop)?;
    let mut stamp = DESKTOP_MARKER.to_vec();
    stamp.extend(identity.bytes.to_le_bytes());
    stamp.extend(identity.sha256);
    Ok(stamp)
}

pub fn embedded_desktop(mut host: File) -> io::Result<Option<ExecutableIdentity>> {
    let mut stamp = [0u8; 56];
    host.seek(SeekFrom::End(-(stamp.len() as i64)))?;
    host.read_exact(&mut stamp)?;
    if !stamp.starts_with(DESKTOP_MARKER) {
        return Ok(None);
    }
    let bytes = u64::from_le_bytes(stamp[16..24].try_into().map_err(|_| invalid_record())?);
    let sha256 = stamp[24..].try_into().map_err(|_| invalid_record())?;
    Ok(Some(ExecutableIdentity { bytes, sha256 }))
}

pub fn staged_identity(host: &Path, desktop: &Path) -> io::Result<ExecutableIdentity> {
    let stamp = desktop_stamp(desktop)?;
    ExecutableIdentity::of_reader(File::open(host)?.chain(stamp.as_slice()))
}

pub fn running_from_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some_and(|value| !value.is_empty())
}

pub fn invalid_record() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "browser helper record rejected")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn an_identity_matches_only_the_same_length_and_contents() {
        let this = std::env::current_exe().expect("this test binary");
        let identity = ExecutableIdentity::of_file(&this).expect("an identity");
        let running = || File::open("/proc/self/exe").expect("this process's executable");
        assert!(identity.matches_file(running()).expect("a check"));

        let shorter = ExecutableIdentity {
            bytes: identity.bytes - 1,
            sha256: identity.sha256,
        };
        assert!(!shorter.matches_file(running()).expect("a check"));

        let altered = ExecutableIdentity {
            bytes: identity.bytes,
            sha256: [0_u8; 32],
        };
        assert!(!altered.matches_file(running()).expect("a check"));
    }
}
