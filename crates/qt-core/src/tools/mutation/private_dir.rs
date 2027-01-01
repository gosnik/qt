//! Create a review directory with protected permissions from its first instant.
//! Only newly created children inherit this ACL. Never rewrite the permissions
//! of a displaced original that may still have other hard links.
use std::{io, os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree, WIN32_ERROR},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::CreateDirectoryW,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{HSTRING, Owned, PCWSTR, PWSTR},
};

// An elevated process can default to the Administrators group as owner.
// Name the actual account explicitly for both ownership and inherited access.
fn user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    let mut user = [0usize; 64];
    let mut size = 0;
    let mut sid = PWSTR::null();
    // SAFETY: the aligned buffer outlives TOKEN_USER and its embedded SID.
    // Windows validates its size before filling it. The token is owned here.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        GetTokenInformation(
            *token,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            std::mem::size_of_val(&user) as u32,
            &mut size,
        )?;
        let info = &*user.as_ptr().cast::<TOKEN_USER>();
        ConvertSidToStringSidW(info.User.Sid, &mut sid)?;
        let text = sid.to_string();
        let _ = LocalFree(Some(HLOCAL(sid.0.cast())));
        text.map_err(io::Error::other)
    }
}

/// Create a new Windows directory accessible only to the current user.
/// The protected access list applies at creation and propagates to children.
pub fn create(path: &Path) -> io::Result<()> {
    let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    name.push(0);
    let sid = user_sid()?;
    let policy = HSTRING::from(format!("O:{sid}D:P(A;OICI;FA;;;{sid})"));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: The descriptor is allocated by Windows and lives until after
    // CreateDirectoryW returns. Both UTF-16 strings are NUL-terminated.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &policy,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let result = CreateDirectoryW(PCWSTR(name.as_ptr()), Some(&attributes));
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        result.map_err(|error| match WIN32_ERROR::from_error(&error) {
            Some(code) => io::Error::from_raw_os_error(code.0 as i32),
            None => io::Error::other(error),
        })
    }
}

/// The staged file becomes the project file by hard link. Supply the locked
/// original's access list before writing any contents. Do not apply the
/// checkpoint directory's restricted access policy to a shared document.
pub(super) fn replacement(path: &Path, source: &std::fs::File) -> io::Result<std::fs::File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows::Win32::{
        Foundation::GENERIC_WRITE,
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            DACL_SECURITY_INFORMATION,
        },
        Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE},
    };
    let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    name.push(0);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: source stays open for GetSecurityInfo. The allocated descriptor
    // and terminated name stay valid until CreateFileW returns. Ownership of
    // the new file handle passes to File exactly once, on success only.
    unsafe {
        GetSecurityInfo(
            HANDLE(source.as_raw_handle()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let _descriptor = Owned::new(HLOCAL(descriptor.0));
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let file = CreateFileW(
            PCWSTR(name.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            Some(&attributes),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        );
        Ok(std::fs::File::from_raw_handle(file?.0))
    }
}
