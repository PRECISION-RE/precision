//! The program the code of this process comes from, which the link of the system names unless a loader started it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::constants::{MAPPING_FIELDS_BEFORE_PATH, SELF_EXECUTABLE, SELF_MAPPINGS};
use super::error::ExecutableIdentityError;

/// Path of the program, once the executable of the process is proven to be it.
///
/// # Errors
///
/// A link or a memory map that cannot be read, and [`ExecutableIdentityError::Loaded`] when a dynamic loader started
/// the program: every build started so would give the digest of the loader.
pub(super) fn own_program() -> Result<PathBuf, ExecutableIdentityError> {
    let executable = std::fs::read_link(SELF_EXECUTABLE).map_err(ExecutableIdentityError::Link)?;
    let mappings = std::fs::read(SELF_MAPPINGS).map_err(ExecutableIdentityError::Mappings)?;
    let program = mapped_file(&mappings, own_code_address())
        .map(PathBuf::from)
        .ok_or(ExecutableIdentityError::Unmapped)?;
    if program == executable {
        Ok(program)
    } else {
        Err(ExecutableIdentityError::Loaded {
            program,
            loader: executable,
        })
    }
}

/// An address inside the code of this program.
fn own_code_address() -> usize {
    own_code_address as *const () as usize
}

/// Path of the file mapped at `address`, by the lines of a memory map.
fn mapped_file(mappings: &[u8], address: usize) -> Option<&OsStr> {
    mappings.split(|&byte| byte == b'\n').find_map(|line| {
        let mut fields = line.splitn(MAPPING_FIELDS_BEFORE_PATH + 1, |&byte| byte == b' ');
        let (start, end) = std::str::from_utf8(fields.next()?).ok()?.split_once('-')?;
        let start = usize::from_str_radix(start, 16).ok()?;
        let end = usize::from_str_radix(end, 16).ok()?;
        if !(start..end).contains(&address) {
            return None;
        }
        let path = fields
            .nth(MAPPING_FIELDS_BEFORE_PATH - 1)?
            .trim_ascii_start();
        (!path.is_empty()).then(|| OsStr::from_bytes(path))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPPINGS: &[u8] = b"\
        00001000-00002000 r--p 00000000 08:02 11                         /opt/a program (deleted)\n\
        00002000-00003000 r-xp 00001000 08:02 11                         /opt/a program (deleted)\n\
        00003000-00004000 rw-p 00000000 00:00 0 \n\
        00005000-00006000 r-xp 00000000 08:02 12                         /lib64/ld-linux-x86-64.so.2\n";

    #[test]
    fn the_file_mapped_at_an_address_keeps_the_spaces_of_its_path() {
        assert_eq!(
            mapped_file(MAPPINGS, 0x2000),
            Some(OsStr::new("/opt/a program (deleted)"))
        );
        assert_eq!(
            mapped_file(MAPPINGS, 0x5fff),
            Some(OsStr::new("/lib64/ld-linux-x86-64.so.2"))
        );
    }

    #[test]
    fn an_address_of_no_file_names_none() {
        assert_eq!(mapped_file(MAPPINGS, 0x3000), None);
        assert_eq!(mapped_file(MAPPINGS, 0x4000), None);
    }

    #[test]
    fn a_program_started_directly_is_its_own_executable() {
        assert_eq!(
            own_program().unwrap(),
            std::fs::read_link(SELF_EXECUTABLE).unwrap()
        );
    }
}
