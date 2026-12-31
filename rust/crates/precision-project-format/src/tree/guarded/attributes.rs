//! The file that takes the place of another: made empty under its own name, given the access rights of the file it
//! replaces, then its content, then what else the system carries.
//!
//! The rights are the only thing beside the content that can refuse a change.

use std::fmt;
use std::io;

#[cfg(unix)]
pub(super) use unix::stage_over;
#[cfg(all(test, unix))]
pub(super) use unix::stage_over_with;
#[cfg(windows)]
pub(super) use windows::stage_over;
#[cfg(all(test, windows))]
pub(super) use windows::stage_over_with;

/// What a replaced file held beside its content that the file in its place does not keep, with why.
#[derive(Debug, Default)]
pub(super) struct NotCarried {
    /// Named streams.
    pub(super) streams: Option<io::Error>,
    /// Attributes and creation time, or extended attributes that are no access rights.
    pub(super) attributes: Option<io::Error>,
}

impl NotCarried {
    /// Whether everything went over.
    pub(super) const fn is_nothing(&self) -> bool {
        self.streams.is_none() && self.attributes.is_none()
    }
}

impl fmt::Display for NotCarried {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lost = [
            ("its named streams", &self.streams),
            ("all of its attributes", &self.attributes),
        ];
        let mut separator = "";
        for (what, why) in lost {
            if let Some(why) = why {
                write!(formatter, "{separator}{what} ({why})")?;
                separator = " nor ";
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::NotCarried;

    #[test]
    fn what_is_not_kept_is_told_with_its_cause() {
        let mut left = NotCarried {
            streams: Some(io::Error::other("no second name")),
            attributes: None,
        };
        assert_eq!(left.to_string(), "its named streams (no second name)");

        left.attributes = Some(io::Error::other("refused"));

        assert_eq!(
            left.to_string(),
            "its named streams (no second name) nor all of its attributes (refused)"
        );
        assert!(!left.is_nothing());
        assert!(NotCarried::default().is_nothing());
    }
}

/// No system beside Windows and Unix holds more than the content here.
#[cfg(not(any(unix, windows)))]
pub(super) fn stage_over(
    _file: &std::fs::File,
    target: &std::path::Path,
    bytes: &[u8],
) -> io::Result<(tempfile::TempPath, NotCarried)> {
    Ok((
        crate::tree::durable_file::stage(target, bytes)?,
        NotCarried::default(),
    ))
}

/// Owner, mode, access control lists and extended attributes.
#[cfg(unix)]
mod unix {
    use std::fs::File;
    use std::io::{self, Write};
    use std::os::unix::fs::{MetadataExt, fchown};
    use std::path::Path;

    use tempfile::TempPath;

    use super::NotCarried;
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    use crate::constants::ATTRIBUTE_READ_ATTEMPTS;
    use crate::tree::durable_file::{create_staged, directory_of, temporary};
    use crate::tree::error::FileChangeRefusal;

    /// The step that gives the new file the owner and the group of the old one, which a test takes the place of.
    pub(in crate::tree::guarded) type Own = dyn Fn(&File, u32, u32) -> io::Result<()>;

    /// The step that sets one extended attribute of a file, which a test counts.
    type Set<'set> = dyn Fn(&File, &[u8], &[u8]) -> io::Result<()> + 'set;

    /// The file that takes the place of `target`, opened as `file`, holding `bytes` flushed to the disk.
    ///
    /// # Errors
    ///
    /// [`FileChangeRefusal::RightsNotCarried`] when the new file cannot be given the owner and the access rights of
    /// `target`, and the errors of the file system.
    pub(in crate::tree::guarded) fn stage_over(
        file: &File,
        target: &Path,
        bytes: &[u8],
    ) -> io::Result<(TempPath, NotCarried)> {
        stage_over_with(file, target, bytes, &|_| Ok(()), &own_like)
    }

    /// [`stage_over`] with `before_content`, which sees the new file while it is empty and holds its rights,
    /// and `own` as the step that gives it its owner. A failure of `before_content` fails the file like its write.
    ///
    /// The owner, then the lists of rights, then the mode: the group bits of the mode of a file with a list are
    /// the mask of that list, and would open the file to its group until the list is there.
    pub(in crate::tree::guarded) fn stage_over_with(
        file: &File,
        target: &Path,
        bytes: &[u8],
        before_content: &dyn Fn(&Path) -> io::Result<()>,
        own: &Own,
    ) -> io::Result<(TempPath, NotCarried)> {
        let held = file.metadata()?;
        // The new file is open to its creator alone until it takes the rights of the old one.
        let mut staged = temporary().make_in(directory_of(target), create_staged)?;
        let new = staged.as_file();
        own(new, held.uid(), held.gid())
            .and_then(|()| remove_lists_not_of(file, new))
            .and_then(|()| carry_extended(file, new, is_a_right, &set_attribute))
            .and_then(|()| new.set_permissions(held.permissions()))
            .map_err(|source| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    FileChangeRefusal::RightsNotCarried {
                        path: target.to_path_buf(),
                        source,
                    },
                )
            })?;
        before_content(staged.path())?;
        staged.write_all(bytes)?;
        let new = staged.as_file();
        // Writing clears the set-user-ID and set-group-ID bits.
        let attributes = new
            .set_permissions(held.permissions())
            .and_then(|()| carry_extended(file, new, |name| !is_a_right(name), &set_attribute))
            .err();
        new.sync_all()?;
        let left = NotCarried {
            attributes,
            streams: None,
        };
        Ok((staged.into_temp_path(), left))
    }

    /// Gives `file` the owner `user` and the group `group`, when it has others.
    fn own_like(file: &File, user: u32, group: u32) -> io::Result<()> {
        let made = file.metadata()?;
        if (made.uid(), made.gid()) == (user, group) {
            return Ok(());
        }
        fchown(file, Some(user), Some(group))
    }

    /// Whether the extended attribute `name` decides who may reach the file: a list of rights or a security label.
    fn is_a_right(name: &[u8]) -> bool {
        name.starts_with(b"system.") || name.starts_with(b"security.")
    }

    /// The names of the extended attributes of `file`, each ended by a zero byte.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn names_of(file: &File) -> io::Result<Vec<u8>> {
        use rustix::fs::{flistxattr, flistxattr_query};
        use rustix::io::Errno;

        match read_sized(|| flistxattr_query(file), |names| flistxattr(file, names)) {
            Err(Errno::NOTSUP) => Ok(Vec::new()),
            names => Ok(names?),
        }
    }

    /// What the system holds, read into a buffer of the size that `size` asks just before, and again when it grew
    /// meanwhile, a bounded number of times.
    ///
    /// An empty buffer asks `read` for nothing: the size has its own call.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn read_sized(
        mut size: impl FnMut() -> rustix::io::Result<usize>,
        mut read: impl FnMut(&mut [u8]) -> rustix::io::Result<usize>,
    ) -> rustix::io::Result<Vec<u8>> {
        use rustix::io::Errno;

        let mut left = ATTRIBUTE_READ_ATTEMPTS;
        loop {
            let mut held = vec![0_u8; size()?];
            left -= 1;
            match read(&mut held) {
                Ok(length) if length <= held.len() => {
                    held.truncate(length);
                    return Ok(held);
                }
                Ok(_) | Err(Errno::RANGE) if left > 0 => {}
                Ok(_) => return Err(Errno::RANGE),
                Err(error) => return Err(error),
            }
        }
    }

    /// Each name of a list that [`names_of`] returns.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn each(names: &[u8]) -> impl Iterator<Item = &[u8]> {
        names
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
    }

    /// Removes from `to` the lists of rights that `from` does not have: a directory gives its default list to a
    /// file made in it.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn remove_lists_not_of(from: &File, to: &File) -> io::Result<()> {
        use rustix::fs::fremovexattr;

        let held = names_of(from)?;
        let made = names_of(to)?;
        for name in each(&made).filter(|name| name.starts_with(b"system.")) {
            if !each(&held).any(|other| other == name) {
                fremovexattr(to, name)?;
            }
        }
        Ok(())
    }

    /// Whether the system computes the attribute `name` from the content or the file itself: the value of the old
    /// file is wrong on the new one, and an ordinary account cannot set it.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn is_computed(name: &[u8]) -> bool {
        name == b"security.ima" || name == b"security.evm"
    }

    /// The names of `names`, as [`names_of`] returns them, that are carried and that `chosen` selects.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn carried(names: &[u8], chosen: fn(&[u8]) -> bool) -> impl Iterator<Item = &[u8]> {
        each(names).filter(move |name| !is_computed(name) && chosen(name))
    }

    /// Sets the extended attribute `name` of `file`.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn set_attribute(file: &File, name: &[u8], value: &[u8]) -> io::Result<()> {
        use rustix::fs::{XattrFlags, fsetxattr};

        Ok(fsetxattr(file, name, value, XattrFlags::empty())?)
    }

    /// Gives `to` the extended attributes of `from` that `chosen` selects by name, each with `set`.
    ///
    /// An attribute that `to` already holds with the same value is not set again: a confined session may not set
    /// a security label, even the one its new files receive by themselves.
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    fn carry_extended(
        from: &File,
        to: &File,
        chosen: fn(&[u8]) -> bool,
        set: &Set<'_>,
    ) -> io::Result<()> {
        use rustix::fs::{fgetxattr, fgetxattr_query};

        let value_of = |file: &File, name: &[u8]| {
            read_sized(
                || fgetxattr_query(file, name),
                |value| fgetxattr(file, name, value),
            )
        };
        let names = names_of(from)?;
        for name in carried(&names, chosen) {
            let value = value_of(from, name)?;
            if value_of(to, name).is_ok_and(|held| held == value) {
                continue;
            }
            set(to, name, &value)?;
        }
        Ok(())
    }

    /// No extended attribute interface is available on this platform.
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    fn remove_lists_not_of(_from: &File, _to: &File) -> io::Result<()> {
        Ok(())
    }

    /// No extended attribute interface is available on this platform.
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    fn carry_extended(
        _from: &File,
        _to: &File,
        _chosen: fn(&[u8]) -> bool,
        _set: &Set<'_>,
    ) -> io::Result<()> {
        Ok(())
    }

    /// No extended attribute interface is available on this platform.
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    fn set_attribute(_file: &File, _name: &[u8], _value: &[u8]) -> io::Result<()> {
        Ok(())
    }

    #[cfg(test)]
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    mod tests {
        use std::cell::Cell;
        use std::fs::{self, File};
        use std::io;

        use rustix::fs::{XattrFlags, fsetxattr};
        use rustix::io::Errno;

        use super::{carried, carry_extended, is_a_right, read_sized};

        #[test]
        fn an_attribute_the_new_file_already_holds_is_not_set_again() {
            const NAME: &str = "user.precision-note";

            let directory = tempfile::tempdir().unwrap();
            let [old, new] = ["old", "new"].map(|name| {
                let path = directory.path().join(name);
                fs::write(&path, b"content").unwrap();
                let file = File::open(&path).unwrap();
                fsetxattr(&file, NAME, b"same", XattrFlags::empty()).unwrap();
                file
            });
            let set = Cell::new(0);
            let counted = |_: &File, _: &[u8], _: &[u8]| -> io::Result<()> {
                set.set(set.get() + 1);
                Ok(())
            };

            carry_extended(&old, &new, |_| true, &counted).unwrap();
            assert_eq!(set.get(), 0);

            fsetxattr(&new, NAME, b"other", XattrFlags::empty()).unwrap();
            carry_extended(&old, &new, |_| true, &counted).unwrap();
            assert_eq!(set.get(), 1);
        }

        #[test]
        fn what_the_system_computes_from_a_file_is_not_carried() {
            let names = b"security.ima\0security.evm\0security.selinux\0user.note\0";

            let rights: Vec<&[u8]> = carried(names, is_a_right).collect();
            let rest: Vec<&[u8]> = carried(names, |name| !is_a_right(name)).collect();

            assert_eq!(rights, [b"security.selinux".as_slice()]);
            assert_eq!(rest, [b"user.note".as_slice()]);
        }

        #[test]
        fn a_value_that_grows_is_asked_again_a_bounded_number_of_times() {
            // The value grows once between its size and its reading.
            let size = Cell::new(1);
            let held = read_sized(
                || Ok(size.get()),
                |into| {
                    if into.len() < 2 {
                        size.set(2);
                        return Err(Errno::RANGE);
                    }
                    into.copy_from_slice(b"ab");
                    Ok(2)
                },
            );
            assert_eq!(held.unwrap(), b"ab");

            let mut asked = 0;
            let held = read_sized(
                || {
                    asked += 1;
                    Ok(0)
                },
                // An empty buffer answers the size the value has by now.
                |_| Ok(1),
            );
            assert_eq!(held, Err(Errno::RANGE));
            assert_eq!(asked, 3);
        }
    }
}

/// Access rights, content, attributes and creation time, then named streams.
#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::fs::{self, File, FileTimes, OpenOptions};
    use std::io::{self, Write};
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    use std::path::Path;

    use tempfile::TempPath;
    use windows_permissions::constants::{SeObjectType, SecurityInformation};
    use windows_permissions::wrappers::{
        ConvertSecurityDescriptorToStringSecurityDescriptor, GetSecurityInfo, SetSecurityInfo,
    };
    use windows_permissions::{LocalBox, SecurityDescriptor};
    use winsafe::{ReplaceFile, co};

    use super::NotCarried;
    use crate::constants::{
        ERROR_INVALID_FUNCTION, ERROR_LOCK_VIOLATION, ERROR_NOT_SUPPORTED, ERROR_SHARING_VIOLATION,
        ERROR_UNABLE_TO_MOVE_REPLACEMENT, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
        ERROR_UNABLE_TO_REMOVE_REPLACED, GENERIC_READ_ACCESS, GENERIC_WRITE_ACCESS,
        PROTECTED_DACL_PREFIX, REPLACEMENT_ATTEMPTS, WRITE_DAC_ACCESS,
    };
    use crate::tree::durable_file::{directory_of, stage, temporary};
    use crate::tree::error::FileChangeRefusal;
    use crate::tree::held_file::{is_held, open_for_deletion};

    /// The step that gives a file a second name, which a test takes the place of.
    pub(in crate::tree::guarded) type Link = dyn Fn(&Path, &Path) -> io::Result<()>;

    /// The file that takes the place of `target`, opened as `file`, holding `bytes` flushed to the disk.
    ///
    /// # Errors
    ///
    /// [`FileChangeRefusal::RightsNotCarried`] when the new file cannot be given the access rights of `target`,
    /// [`FileChangeRefusal::Denied`] when the directory takes no new file,
    /// and the errors of the file system, among them those of a program that holds `target`.
    pub(in crate::tree::guarded) fn stage_over(
        file: &File,
        target: &Path,
        bytes: &[u8],
    ) -> io::Result<(TempPath, NotCarried)> {
        stage_over_with(file, target, bytes, &|_| Ok(()), &|from, to| {
            fs::hard_link(from, to)
        })
    }

    /// [`stage_over`] with `before_content`, which sees the new file while it is empty and holds its rights,
    /// and `link` as the step that gives the old file a second name. A failure of `before_content` fails the file
    /// like its write.
    ///
    /// The new file is made shared with nobody and receives its content through the handle that made it:
    /// rights that refuse writing do not stop the change, and no other account reads what they close.
    /// The attributes and the creation time go through the same handle.
    pub(in crate::tree::guarded) fn stage_over_with(
        file: &File,
        target: &Path,
        bytes: &[u8],
        before_content: &dyn Fn(&Path) -> io::Result<()>,
        link: &Link,
    ) -> io::Result<(TempPath, NotCarried)> {
        // A link is replaced as a link: it holds nothing of its own to carry.
        if fs::symlink_metadata(target)?.is_symlink() {
            return Ok((stage(target, bytes)?, NotCarried::default()));
        }
        // The change needs this right, and a file made like one that cannot be deleted would stay.
        drop(open_for_deletion(target)?);
        let (mut new, mut staged) = temporary()
            .make_in(directory_of(target), create_closed)
            .map_err(|source| refused_creation(target, source))?
            .into_parts();
        let filled = fill(file, &mut new, target, bytes, || before_content(&staged));
        // A file that shares nothing cannot be removed: its handle is closed first, also when it failed.
        drop(new);
        let mut left = NotCarried {
            attributes: filled?,
            streams: None,
        };
        match carry_streams(target, &mut staged, link) {
            // The call carries the attributes and the creation time as well.
            Ok(()) => left = NotCarried::default(),
            Err(error) if is_from_a_holder(target, &staged, &error) => return Err(error),
            Err(error) => left.streams = Some(error),
        }
        Ok((staged, left))
    }

    /// Gives `new`, the empty file that is to take the place of `target`, the rights of `file`, then `bytes`, then
    /// its attributes, and flushes it. Returns why the attributes did not go over.
    fn fill(
        file: &File,
        new: &mut File,
        target: &Path,
        bytes: &[u8],
        before_content: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<Option<io::Error>> {
        give_rights(file, new).map_err(|source| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                FileChangeRefusal::RightsNotCarried {
                    path: target.to_path_buf(),
                    source,
                },
            )
        })?;
        before_content()?;
        new.write_all(bytes)?;
        let attributes = give_attributes(file, new).err();
        new.sync_all()?;
        Ok(attributes)
    }

    /// Creates a file that no other handle reads, writes or deletes while this one is open.
    fn create_closed(candidate: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .access_mode(GENERIC_READ_ACCESS | GENERIC_WRITE_ACCESS | WRITE_DAC_ACCESS)
            .share_mode(0)
            .create_new(true)
            .open(candidate)
    }

    /// Names the file that stays when its directory refuses the new one.
    fn refused_creation(target: &Path, source: io::Error) -> io::Error {
        if source.kind() != io::ErrorKind::PermissionDenied {
            return source;
        }
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            FileChangeRefusal::Denied {
                path: target.to_path_buf(),
                source,
            },
        )
    }

    /// Gives `staged` the access rights of `file`.
    fn give_rights(file: &File, staged: &mut File) -> io::Result<()> {
        let held = match rights_of(file) {
            Ok(held) => held,
            // A volume without access rights holds none to carry.
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED)
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let wanted = written(&held)?;
        let given = rights_of(staged)?;
        if wanted == written(&given)? {
            return Ok(());
        }
        let protection = if wanted.to_string_lossy().starts_with(PROTECTED_DACL_PREFIX) {
            SecurityInformation::ProtectedDacl
        } else {
            SecurityInformation::UnprotectedDacl
        };
        SetSecurityInfo(
            staged,
            SeObjectType::SE_FILE_OBJECT,
            SecurityInformation::Dacl | protection,
            None,
            None,
            held.dacl(),
            None,
        )
    }

    /// Gives `staged` the attributes and the creation time of `file`, through the handles themselves.
    fn give_attributes(file: &File, staged: &File) -> io::Result<()> {
        let held = file.metadata()?;
        staged.set_permissions(held.permissions())?;
        staged.set_times(FileTimes::new().set_created(held.created()?))
    }

    /// Carries the named streams of `target` over to `staged`, through a second name of `target` which `staged`
    /// then takes.
    ///
    /// `ReplaceFileW` stops between its two renames with the name vacant, and its second rename replaces whatever
    /// holds it. So it replaces the second name, made under a temporary name.
    /// A call that stops half-way leaves `staged` as it was, and is made again.
    fn carry_streams(target: &Path, staged: &mut TempPath, link: &Link) -> io::Result<()> {
        let mut outcome = replace_a_second_name(target, staged, link);
        for _ in 1..REPLACEMENT_ATTEMPTS {
            if !outcome.as_ref().is_err_and(|error| {
                matches!(
                    error.raw_os_error(),
                    Some(
                        ERROR_UNABLE_TO_REMOVE_REPLACED
                            | ERROR_UNABLE_TO_MOVE_REPLACEMENT
                            | ERROR_UNABLE_TO_MOVE_REPLACEMENT_2
                    )
                )
            }) {
                break;
            }
            outcome = replace_a_second_name(target, staged, link);
        }
        outcome
    }

    /// Whether a program that holds the file or its replacement explains `error`, which a later attempt can pass.
    fn is_from_a_holder(target: &Path, staged: &Path, error: &io::Error) -> bool {
        matches!(
            error.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        ) || is_held(target)
            || is_held(staged)
    }

    fn replace_a_second_name(target: &Path, staged: &mut TempPath, link: &Link) -> io::Result<()> {
        let directory = directory_of(target);
        let second = temporary()
            .make_in(directory, |candidate| link(target, candidate))?
            .into_temp_path();
        let aside = temporary()
            .make_in(directory, |candidate| {
                if candidate.try_exists()? {
                    Err(io::ErrorKind::AlreadyExists.into())
                } else {
                    Ok(())
                }
            })?
            .into_temp_path();
        let (Some(replaced), Some(replacement), Some(backup)) =
            (second.to_str(), staged.to_str(), aside.to_str())
        else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        ReplaceFile(
            replaced,
            replacement,
            Some(backup),
            co::REPLACEFILE::default(),
        )
        .map_err(system)?;
        *staged = second;
        Ok(())
    }

    /// The access rights of an open file.
    fn rights_of(file: &File) -> io::Result<LocalBox<SecurityDescriptor>> {
        GetSecurityInfo(
            file,
            SeObjectType::SE_FILE_OBJECT,
            SecurityInformation::Dacl,
        )
    }

    /// The access rights of `descriptor` as the system writes them, which compares two of them.
    fn written(descriptor: &SecurityDescriptor) -> io::Result<OsString> {
        ConvertSecurityDescriptorToStringSecurityDescriptor(descriptor, SecurityInformation::Dacl)
    }

    fn system(code: co::ERROR) -> io::Error {
        io::Error::from_raw_os_error(u32::from(code).cast_signed())
    }
}
