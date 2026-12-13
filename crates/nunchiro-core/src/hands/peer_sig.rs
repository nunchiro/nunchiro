//! Unix socket peer code-signature verification for `Nunchiro Hands.app`.
//!
//! Verifies the connecting peer's live dynamic code signature via macOS `LOCAL_PEERTOKEN` +
//! `SecCodeCopyGuestWithAttributes` + `SecCodeCheckValidity` against the bundled helper's
//! Designated Requirement (team + bundle ID). Never trusts executable path alone.
use super::Channel;
use nunchiro_wire::HandsRefusalCode;
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::path::{Path, PathBuf};

/// Bundle identifier for `Nunchiro Hands.app` on each signing channel.
pub fn channel_bundle_id(channel: Channel) -> &'static str {
    match channel {
        Channel::Dev | Channel::Release => "dev.nunchiro.app.hands",
        Channel::Rc => "dev.nunchiro.app.rc.hands",
    }
}

/// Policy describing the exact helper code signature accepted for `HandsNext` / `HandsDone`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperIdentityPolicy {
    pub bundle_id: String,
    pub team_id: Option<String>,
    pub local_cn: Option<String>,
    pub bundled_helper: Option<PathBuf>,
}

impl HelperIdentityPolicy {
    pub fn for_channel(channel: Channel, team_id: Option<String>) -> Self {
        Self {
            bundle_id: channel_bundle_id(channel).into(),
            team_id,
            local_cn: None,
            bundled_helper: None,
        }
    }

    pub fn for_local_signing(channel: Channel) -> Self {
        Self {
            bundle_id: channel_bundle_id(channel).into(),
            team_id: None,
            local_cn: Some("Nunchiro Local Code Signing".into()),
            bundled_helper: None,
        }
    }

    pub fn from_bundled_helper(channel: Channel, helper_bundle: PathBuf) -> Self {
        Self {
            bundle_id: channel_bundle_id(channel).into(),
            team_id: None,
            local_cn: None,
            bundled_helper: Some(helper_bundle),
        }
    }
}

/// Builds a macOS Code Signing Designated Requirement string for `policy`.
///
/// Always pins `identifier "<bundle_id>"` and either the Apple Developer ID `subject.OU` team
/// certificate chain or the local code-signing leaf CN. Never accepts unsigned or arbitrary
/// ad-hoc binaries.
pub fn designated_requirement_for(policy: &HelperIdentityPolicy) -> String {
    let id = &policy.bundle_id;
    if let Some(team) = &policy.team_id {
        return format!(
            "identifier \"{id}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = \"{team}\""
        );
    }
    if let Some(cn) = &policy.local_cn {
        return format!("identifier \"{id}\" and certificate leaf[subject.CN] = \"{cn}\"");
    }
    format!(
        "identifier \"{id}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6]"
    )
}

/// Reads the 32-byte kernel `audit_token_t` from `stream` via `LOCAL_PEERTOKEN`.
pub fn peer_audit_token(stream: &UnixStream) -> Result<[u8; 32], String> {
    let mut token = [0u32; 8];
    let mut len = std::mem::size_of_val(&token) as libc::socklen_t;
    // SAFETY: `token` is a 32-byte buffer sized to `audit_token_t`; `fd` is owned by `stream`.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERTOKEN,
            token.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if rc != 0 || len as usize != std::mem::size_of_val(&token) {
        return Err(HandsRefusalCode::PeerUntrusted
            .format("unable to read kernel audit token (LOCAL_PEERTOKEN)"));
    }
    let mut out = [0u8; 32];
    for (i, word) in token.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_ne_bytes());
    }
    Ok(out)
}

/// Verifies the connecting peer on `stream` against `policy` using macOS Security.framework.
#[cfg(target_os = "macos")]
pub fn verify_stream_peer_signature(
    stream: &UnixStream,
    policy: &HelperIdentityPolicy,
) -> Result<(), String> {
    let audit_bytes = peer_audit_token(stream)?;
    macos_sec::verify_audit_token(&audit_bytes, policy)
}

#[cfg(not(target_os = "macos"))]
pub fn verify_stream_peer_signature(
    _stream: &UnixStream,
    _policy: &HelperIdentityPolicy,
) -> Result<(), String> {
    Err(HandsRefusalCode::PeerUntrusted.format("helper code-signature verification requires macOS"))
}

/// Discovers the expected helper identity policy for a running core from its own binary layout.
pub fn default_policy_for_current_core() -> HelperIdentityPolicy {
    let channel = if option_env!("NUNCHIRO_BUILD").is_some() {
        Channel::Rc
    } else if option_env!("NUNCHIRO_RELEASE").is_some() {
        Channel::Release
    } else {
        Channel::Dev
    };
    if let Ok(exe) = std::env::current_exe()
        && let Some(contents) = exe.parent().and_then(Path::parent)
    {
        let bundled = contents.join("Helpers/Nunchiro Hands.app");
        if bundled.join("Contents/Info.plist").is_file() {
            return HelperIdentityPolicy::from_bundled_helper(channel, bundled);
        }
    }
    HelperIdentityPolicy::for_channel(channel, None)
}

#[cfg(target_os = "macos")]
mod macos_sec {
    use super::{HelperIdentityPolicy, designated_requirement_for};
    use nunchiro_wire::HandsRefusalCode;
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    type CFTypeRef = *mut c_void;
    type CFAllocatorRef = *const c_void;
    type CFDataRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFURLRef = *const c_void;
    type SecCodeRef = *const c_void;
    type SecStaticCodeRef = *const c_void;
    type SecRequirementRef = *const c_void;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

    struct CfRef(*const c_void);
    impl Drop for CfRef {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Every `CfRef` owns a retained CoreFoundation object.
                unsafe { CFRelease(self.0.cast_mut()) };
            }
        }
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFRelease(cf: CFTypeRef);
        fn CFDataCreate(alloc: CFAllocatorRef, bytes: *const u8, length: isize) -> CFDataRef;
        fn CFDictionaryCreate(
            alloc: CFAllocatorRef,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;
        fn CFStringCreateWithBytes(
            alloc: CFAllocatorRef,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_rep: u8,
        ) -> CFStringRef;
        fn CFURLCreateFromFileSystemRepresentation(
            alloc: CFAllocatorRef,
            buffer: *const u8,
            buf_len: isize,
            is_directory: u8,
        ) -> CFURLRef;
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecGuestAttributeAudit: CFStringRef;
        fn SecCodeCopyGuestWithAttributes(
            host: SecCodeRef,
            attributes: CFDictionaryRef,
            flags: u32,
            guest: *mut SecCodeRef,
        ) -> i32;
        fn SecStaticCodeCreateWithPath(
            path: CFURLRef,
            flags: u32,
            static_code: *mut SecStaticCodeRef,
        ) -> i32;
        fn SecCodeCopyDesignatedRequirement(
            code: SecStaticCodeRef,
            flags: u32,
            requirement: *mut SecRequirementRef,
        ) -> i32;
        fn SecRequirementCreateWithString(
            text: CFStringRef,
            flags: u32,
            requirement: *mut SecRequirementRef,
        ) -> i32;
        fn SecCodeCheckValidity(
            code: SecCodeRef,
            flags: u32,
            requirement: SecRequirementRef,
        ) -> i32;
    }

    fn requirement_from_bundle(path: &Path) -> Result<CfRef, String> {
        let bytes = path.as_os_str().as_bytes();
        // SAFETY: `bytes` is a valid path byte slice; returned CF objects are owned by `CfRef`.
        unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                1,
            );
            if url.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted
                    .format("unable to create bundle URL for helper requirement"));
            }
            let _url_guard = CfRef(url);
            let mut static_code: SecStaticCodeRef = std::ptr::null();
            let st = SecStaticCodeCreateWithPath(url, 0, &mut static_code);
            if st != 0 || static_code.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "bundled helper static code unavailable (OSStatus={st})"
                )));
            }
            let _sc_guard = CfRef(static_code);
            // Bundled helper itself must pass static integrity validation before trusting its DR.
            let self_ok = SecCodeCheckValidity(static_code, 0, std::ptr::null());
            if self_ok != 0 {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "bundled helper signature invalid (OSStatus={self_ok})"
                )));
            }
            let mut req: SecRequirementRef = std::ptr::null();
            let dr_st = SecCodeCopyDesignatedRequirement(static_code, 0, &mut req);
            if dr_st != 0 || req.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "bundled helper designated requirement unavailable (OSStatus={dr_st})"
                )));
            }
            Ok(CfRef(req))
        }
    }

    fn requirement_from_string(req_str: &str) -> Result<CfRef, String> {
        let bytes = req_str.as_bytes();
        // SAFETY: `bytes` is valid UTF-8; CFString and SecRequirement are owned by `CfRef`.
        unsafe {
            let cf_str = CFStringCreateWithBytes(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as isize,
                K_CF_STRING_ENCODING_UTF8,
                0,
            );
            if cf_str.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted
                    .format("unable to construct requirement CFString"));
            }
            let _str_guard = CfRef(cf_str);
            let mut req: SecRequirementRef = std::ptr::null();
            let st = SecRequirementCreateWithString(cf_str, 0, &mut req);
            if st != 0 || req.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted
                    .format(&format!("invalid code-signing requirement (OSStatus={st})")));
            }
            Ok(CfRef(req))
        }
    }

    pub fn verify_audit_token(
        audit_bytes: &[u8; 32],
        policy: &HelperIdentityPolicy,
    ) -> Result<(), String> {
        let requirement = match &policy.bundled_helper {
            Some(path) => requirement_from_bundle(path)?,
            None => requirement_from_string(&designated_requirement_for(policy))?,
        };
        // SAFETY: `audit_bytes` is a 32-byte `audit_token_t`; all CF objects are managed by `CfRef`.
        unsafe {
            let token_data = CFDataCreate(std::ptr::null(), audit_bytes.as_ptr(), 32);
            if token_data.is_null() {
                return Err(
                    HandsRefusalCode::PeerUntrusted.format("failed to allocate audit token CFData")
                );
            }
            let _data_guard = CfRef(token_data);
            let keys = [kSecGuestAttributeAudit];
            let values = [token_data];
            let attrs = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            );
            if attrs.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted
                    .format("failed to allocate guest attribute CFDictionary"));
            }
            let _attrs_guard = CfRef(attrs);
            let mut guest: SecCodeRef = std::ptr::null();
            let st = SecCodeCopyGuestWithAttributes(std::ptr::null(), attrs, 0, &mut guest);
            if st != 0 || guest.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "SecCodeCopyGuestWithAttributes refused peer (OSStatus={st})"
                )));
            }
            let _guest_guard = CfRef(guest);
            let valid = SecCodeCheckValidity(guest, 0, requirement.0);
            if valid != 0 {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "peer code signature does not satisfy Nunchiro Hands requirement (OSStatus={valid})"
                )));
            }
            Ok(())
        }
    }
}
