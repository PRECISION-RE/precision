use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use windows_permissions::constants::{AccessRights, AceType, SeObjectType, SecurityInformation};
use windows_permissions::wrappers::{
    ConvertSecurityDescriptorToStringSecurityDescriptor, GetAce, GetAclInformationSize,
    GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, GetSecurityInfo, SetSecurityInfo,
};
use windows_permissions::{LocalBox, SecurityDescriptor};

use super::endpoint::current_account;
use crate::constants::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE, WINDOWS_ADMINISTRATORS_SID,
};
use crate::endpoint::{AccountId, RecordStagingDirectory};
use crate::error::TransportError;

/// Local application data used as the parent of the private endpoint tree.
pub(crate) fn private_base() -> Option<PathBuf> {
    dirs::data_local_dir()
}

/// Creates and restricts each private directory before descending into it, and keeps them pinned.
///
/// Below `private_root`, every level is private and the folder above the root is checked.
/// Without a private root, `path` alone is private: the chosen folder above it is created when absent and not judged.
pub(crate) fn prepare_directory(
    path: &Path,
    private_root: Option<&Path>,
) -> Result<Vec<File>, TransportError> {
    let account = current_account()?;
    let mut guards = Vec::new();
    if let Some(root) = private_root {
        guards.push(checked_creation_parent(root, &account)?);
    } else if let Some(chosen) = path.parent() {
        fs::create_dir_all(chosen).map_err(|source| TransportError::Directory {
            path: chosen.to_path_buf(),
            source,
        })?;
    }
    for level in levels(path, private_root.unwrap_or(path)) {
        let created = match fs::create_dir(level) {
            Ok(()) => true,
            Err(source) if source.kind() == io::ErrorKind::AlreadyExists => false,
            Err(source) => {
                return Err(TransportError::Directory {
                    path: level.to_path_buf(),
                    source,
                });
            }
        };
        let file = if created {
            claim_directory(level, &account)?
        } else {
            open_directory(level, AccessRights::FileGenericRead)?
        };
        verify_record(&file, level)?;
        guards.push(file);
    }
    Ok(guards)
}

/// Pins and verifies the private directories before a client reads the record in the last one.
pub(crate) fn guard_directory(
    path: &Path,
    private_root: Option<&Path>,
) -> Result<Vec<File>, TransportError> {
    let account = current_account()?;
    let mut guards = Vec::new();
    if let Some(root) = private_root {
        guards.push(checked_creation_parent(root, &account)?);
    }
    for level in levels(path, private_root.unwrap_or(path)) {
        let file = open_directory(level, AccessRights::FileGenericRead)?;
        verify_owner(&file, level, &account, false)?;
        verify_record(&file, level)?;
        guards.push(file);
    }
    Ok(guards)
}

/// Pins and checks the folder above the private root `root`.
fn checked_creation_parent(root: &Path, account: &AccountId) -> Result<File, TransportError> {
    let parent = root.parent().ok_or(TransportError::NoPrivateLocation)?;
    let guard = open_directory(parent, AccessRights::FileGenericRead)?;
    verify_creation_parent(&guard, parent, account)?;
    Ok(guard)
}

/// Creates an independent private staging directory below the validated profile parent.
pub(crate) fn record_staging_directory() -> Result<RecordStagingDirectory, TransportError> {
    let base = private_base().ok_or(TransportError::NoPrivateLocation)?;
    let account = current_account()?;
    let parent_guard = open_directory(&base, AccessRights::FileGenericRead)?;
    verify_creation_parent(&parent_guard, &base, &account)?;
    let staging = tempfile::Builder::new()
        .prefix("precision-record-")
        .tempdir_in(&base)
        .map_err(|source| TransportError::Directory { path: base, source })?;
    let mut staging = RecordStagingDirectory::new(staging);
    staging.retain(parent_guard);
    let guard = claim_directory(staging.path(), &account)?;
    verify_record(&guard, staging.path())?;
    staging.retain(guard);
    Ok(staging)
}

/// Gives the directory just made at `path` to `account` alone, and returns a handle on it.
///
/// The list is set first, since the owner of an object may always change its list.
/// The right to set an owner comes with that list: a directory below a data disk does not inherit it.
/// The owner is therefore set only when it is not the account yet.
fn claim_directory(path: &Path, account: &AccountId) -> Result<File, TransportError> {
    let mut file = open_directory(path, AccessRights::FileGenericRead | AccessRights::WriteDac)?;
    refuse_reparse_point(&file, path)?;
    set_access_list(&mut file, path, account)?;
    match verify_owner(&file, path, account, false) {
        Ok(()) => Ok(file),
        Err(TransportError::SecurityOwnerMismatch { .. }) => {
            let mut owned = open_directory(
                path,
                AccessRights::FileGenericRead | AccessRights::WriteDac | AccessRights::WriteOwner,
            )?;
            restrict(&mut owned, path, account)?;
            Ok(owned)
        }
        Err(error) => Err(error),
    }
}

/// Gives the object a list that admits `account` alone and inherits nothing.
fn set_access_list(
    file: &mut File,
    path: &Path,
    account: &AccountId,
) -> Result<(), TransportError> {
    let descriptor = user_descriptor(file, path, account)?;
    SetSecurityInfo(
        file,
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
        None,
        None,
        descriptor.dacl(),
        None,
    )
    .map_err(|source| TransportError::SecurityWrite {
        path: path.to_path_buf(),
        source,
    })
}

fn levels<'a>(path: &'a Path, root: &Path) -> Vec<&'a Path> {
    let mut levels: Vec<_> = path
        .ancestors()
        .take_while(|level| level.starts_with(root))
        .collect();
    levels.reverse();
    levels
}

fn open_directory(path: &Path, rights: AccessRights) -> Result<File, TransportError> {
    OpenOptions::new()
        .access_mode(rights.bits())
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|source| TransportError::SecurityOpen {
            path: path.to_path_buf(),
            source,
        })
}

/// Restricts a newly created record before any secret is written into it.
pub(crate) fn restrict_record(file: &mut File, path: &Path) -> Result<(), TransportError> {
    restrict(file, path, &current_account()?)
}

fn restrict(file: &mut File, path: &Path, account: &AccountId) -> Result<(), TransportError> {
    let descriptor = user_descriptor(file, path, account)?;
    SetSecurityInfo(
        file,
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Owner | SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
        descriptor.owner(),
        None,
        descriptor.dacl(),
        None,
    )
    .map_err(|source| TransportError::SecurityWrite {
        path: path.to_path_buf(),
        source,
    })
}

fn user_descriptor(
    file: &File,
    path: &Path,
    account: &AccountId,
) -> Result<LocalBox<SecurityDescriptor>, TransportError> {
    let metadata = file
        .metadata()
        .map_err(|source| TransportError::SecurityRead {
            path: path.to_path_buf(),
            source,
        })?;
    let inheritance = if metadata.is_dir() { "OICI" } else { "" };
    format!("O:{account}D:P(A;{inheritance};FA;;;{account})")
        .parse()
        .map_err(TransportError::DescriptorRejected)
}

fn security(file: &File, path: &Path) -> Result<LocalBox<SecurityDescriptor>, TransportError> {
    GetSecurityInfo(
        file,
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Owner | SecurityInformation::Dacl,
    )
    .map_err(|source| TransportError::SecurityRead {
        path: path.to_path_buf(),
        source,
    })
}

fn verify_owner(
    file: &File,
    path: &Path,
    account: &AccountId,
    allow_administrators: bool,
) -> Result<(), TransportError> {
    let actual = security(file, path)?;
    let expected = user_descriptor(file, path, account)?;
    let owner =
        GetSecurityDescriptorOwner(&actual).map_err(|source| TransportError::SecurityRead {
            path: path.to_path_buf(),
            source,
        })?;
    let administrators: LocalBox<SecurityDescriptor> = format!("O:{WINDOWS_ADMINISTRATORS_SID}")
        .parse()
        .map_err(TransportError::DescriptorRejected)?;
    if owner == expected.owner() || (allow_administrators && owner == administrators.owner()) {
        Ok(())
    } else {
        Err(TransportError::SecurityOwnerMismatch {
            path: path.to_path_buf(),
        })
    }
}

/// Verifies the owner and the protected, single-user DACL on the opened object.
pub(crate) fn verify_record(file: &File, path: &Path) -> Result<(), TransportError> {
    refuse_reparse_point(file, path)?;
    let account = current_account()?;
    verify_owner(file, path, &account, false)?;
    let actual = security(file, path)?;
    let read_error = |source| TransportError::SecurityRead {
        path: path.to_path_buf(),
        source,
    };
    let text =
        ConvertSecurityDescriptorToStringSecurityDescriptor(&actual, SecurityInformation::Dacl)
            .map_err(read_error)?;
    let text = text.to_string_lossy();
    let rules = text
        .strip_prefix("D:PAI")
        .or_else(|| text.strip_prefix("D:P"))
        .ok_or_else(|| TransportError::SecurityAclUnprotected {
            path: path.to_path_buf(),
        })?;
    let expected = user_descriptor(file, path, &account)?;
    let expected =
        ConvertSecurityDescriptorToStringSecurityDescriptor(&expected, SecurityInformation::Dacl)
            .map_err(read_error)?;
    if expected != format!("D:P{rules}").as_str() {
        return Err(TransportError::SecurityAccessMismatch {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn verify_creation_parent(
    file: &File,
    path: &Path,
    account: &AccountId,
) -> Result<(), TransportError> {
    refuse_reparse_point(file, path)?;
    verify_owner(file, path, account, true)?;
    let actual = security(file, path)?;
    let read_error = |source| TransportError::SecurityRead {
        path: path.to_path_buf(),
        source,
    };
    let open = || TransportError::ParentOpenToOthers {
        path: path.to_path_buf(),
    };
    let unjudged = || TransportError::ParentAccessUnjudged {
        path: path.to_path_buf(),
    };
    let text =
        ConvertSecurityDescriptorToStringSecurityDescriptor(&actual, SecurityInformation::Dacl)
            .map_err(read_error)?;
    let text = text.to_string_lossy();
    // A list that is absent admits every identity.
    if !text.starts_with("D:") || text.contains("NO_ACCESS_CONTROL") {
        return Err(open());
    }
    let entries: Vec<_> = text.split('(').skip(1).collect();
    if !entries
        .iter()
        .all(|entry| entry.starts_with("A;") || entry.starts_with("D;"))
    {
        return Err(unjudged());
    }
    let Some(dacl) = GetSecurityDescriptorDacl(&actual).map_err(read_error)? else {
        return Err(open());
    };
    let count = GetAclInformationSize(dacl).map_err(read_error)?.AceCount;
    if usize::try_from(count).ok() != Some(entries.len()) {
        return Err(unjudged());
    }
    let trusted: Vec<LocalBox<windows_permissions::Sid>> = [
        account.as_str(),
        WINDOWS_ADMINISTRATORS_SID,
        crate::constants::WINDOWS_SYSTEM_SID,
    ]
    .into_iter()
    .map(str::parse)
    .collect::<Result<_, _>>()
    .map_err(TransportError::DescriptorRejected)?;
    let mutation = (AccessRights::FileGenericWrite
        & !(AccessRights::ReadControl | AccessRights::Synchronize))
        | AccessRights::Delete
        | AccessRights::WriteDac
        | AccessRights::WriteOwner
        | AccessRights::GenericAll
        | AccessRights::GenericWrite
        | AccessRights::Bit6;
    for index in 0..count {
        let ace = GetAce(dacl, index).map_err(read_error)?;
        if ace.ace_type() == AceType::ACCESS_ALLOWED_ACE_TYPE
            && !trusted.iter().any(|sid| ace.sid() == Some(&**sid))
            && ace.mask().intersects(mutation)
        {
            return Err(open());
        }
    }
    Ok(())
}

fn refuse_reparse_point(file: &File, path: &Path) -> Result<(), TransportError> {
    let metadata = file
        .metadata()
        .map_err(|source| TransportError::SecurityRead {
            path: path.to_path_buf(),
            source,
        })?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(TransportError::SecurityReparsePoint {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_discretionary_list_is_refused_without_panicking() {
        let directory = tempfile::tempdir().unwrap();
        let account = current_account().unwrap();
        let mut file = open_directory(
            directory.path(),
            AccessRights::FileGenericRead | AccessRights::WriteDac,
        )
        .unwrap();
        let descriptor = user_descriptor(&file, directory.path(), &account).unwrap();
        // Grant fixture-only control before requesting ownership rights.
        SetSecurityInfo(
            &mut file,
            SeObjectType::SE_FILE_OBJECT,
            SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
            None,
            None,
            descriptor.dacl(),
            None,
        )
        .unwrap();
        drop(file);
        let mut file = open_directory(
            directory.path(),
            AccessRights::FileGenericRead | AccessRights::WriteDac | AccessRights::WriteOwner,
        )
        .unwrap();
        restrict(&mut file, directory.path(), &account).unwrap();
        verify_record(&file, directory.path()).unwrap();
        SetSecurityInfo(
            &mut file,
            SeObjectType::SE_FILE_OBJECT,
            SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let refused = verify_record(&file, directory.path());
        assert!(
            matches!(refused, Err(TransportError::SecurityAccessMismatch { .. })),
            "{refused:?}"
        );
        restrict(&mut file, directory.path(), &account).unwrap();
    }

    #[test]
    fn a_parent_is_refused_by_what_its_list_grants_and_an_object_by_what_it_is_not() {
        let directory = tempfile::tempdir().unwrap();
        let account = current_account().unwrap();
        let mut file = claim_directory(directory.path(), &account).unwrap();
        verify_creation_parent(&file, directory.path(), &account).unwrap();

        // Everyone, with the right to change.
        let opened: LocalBox<SecurityDescriptor> =
            format!("D:P(A;OICI;FA;;;{account})(A;;FA;;;S-1-1-0)")
                .parse()
                .unwrap();
        SetSecurityInfo(
            &mut file,
            SeObjectType::SE_FILE_OBJECT,
            SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
            None,
            None,
            opened.dacl(),
            None,
        )
        .unwrap();
        let parent = verify_creation_parent(&file, directory.path(), &account);
        assert!(
            matches!(parent, Err(TransportError::ParentOpenToOthers { .. })),
            "{parent:?}"
        );
        let object = verify_record(&file, directory.path());
        assert!(
            matches!(object, Err(TransportError::SecurityAccessMismatch { .. })),
            "{object:?}"
        );
        set_access_list(&mut file, directory.path(), &account).unwrap();
    }

    #[test]
    fn an_object_of_another_account_is_told_apart_from_a_changed_one() {
        let directory = tempfile::tempdir().unwrap();
        let account = current_account().unwrap();
        let file = claim_directory(directory.path(), &account).unwrap();
        let other = AccountId::parse("S-1-5-21-1-2-3-4242").unwrap();

        let refused = verify_owner(&file, directory.path(), &other, false).unwrap_err();

        assert!(
            matches!(refused, TransportError::SecurityOwnerMismatch { .. }),
            "{refused:?}"
        );
        assert!(
            refused.to_string().starts_with("another account owns "),
            "{refused}"
        );
    }
}
