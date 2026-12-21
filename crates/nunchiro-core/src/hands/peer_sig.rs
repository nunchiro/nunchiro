//! Unix socket peer code-signature verification for `Nunchiro Hands.app`.
//!
//! Verifies the connecting peer's live dynamic code signature via macOS `LOCAL_PEERTOKEN` +
//! `SecCodeCopyGuestWithAttributes` + `SecCodeCheckValidity`, anchored to BOTH `policy.bundle_id`
//! and the running core's own signing authority (`SecCodeCopySelf` Team ID or leaf cert). Never
//! trusts executable path alone or accepts unsigned/arbitrary ad-hoc bundles.
use super::Channel;
use nunchiro_wire::HandsRefusalCode;
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Bundle identifier for `Nunchiro Hands.app` on each signing channel.
pub fn channel_bundle_id(channel: Channel) -> &'static str {
    match channel {
        Channel::Dev | Channel::Release => "dev.nunchiro.app.hands",
        Channel::Rc => "dev.nunchiro.app.rc.hands",
    }
}

/// Returns `true` when `bundle_id` is a `Nunchiro Hands.app` helper bundle identifier.
pub(crate) fn is_hands_bundle_id(bundle_id: &str) -> bool {
    matches!(
        bundle_id,
        "dev.nunchiro.app.hands" | "dev.nunchiro.app.rc.hands"
    )
}

/// Returns `true` when `exe_path` points inside a `Nunchiro Hands.app/Contents/MacOS/` bundle.
pub(crate) fn is_hands_exe_path(exe_path: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(exe_path).to_ascii_lowercase();
    lower.contains("/nunchiro hands.app/contents/macos/")
        || lower.starts_with("nunchiro hands.app/contents/macos/")
}

/// Policy describing the exact helper code signature accepted for `HelperNext` / `HelperDone`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperIdentityPolicy {
    pub bundle_id: String,
    pub team_id: Option<String>,
    pub leaf_cert_sha1: Option<String>,
    pub bundled_helper: Option<PathBuf>,
}

impl HelperIdentityPolicy {
    pub fn for_channel(channel: Channel, team_id: Option<String>) -> Self {
        Self {
            bundle_id: channel_bundle_id(channel).into(),
            team_id,
            leaf_cert_sha1: None,
            bundled_helper: None,
        }
    }

    pub fn from_bundled_helper(channel: Channel, helper_bundle: PathBuf) -> Self {
        Self {
            bundle_id: channel_bundle_id(channel).into(),
            team_id: None,
            leaf_cert_sha1: None,
            bundled_helper: Some(helper_bundle),
        }
    }
}

/// Signing authority extracted from the running core's own code signature (`SecCodeCopySelf`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigningAuthority {
    TeamId(String),
    LeafCertSha1(String),
}

fn validate_req_atom(label: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c == '"' || c == '\\' || c.is_control())
    {
        return Err(HandsRefusalCode::PeerUntrusted.format(&format!("invalid {label} value")));
    }
    Ok(())
}

fn validate_sha1_hex(hex: &str) -> Result<(), String> {
    if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(
            HandsRefusalCode::PeerUntrusted.format("invalid 40-char SHA-1 certificate digest")
        );
    }
    Ok(())
}

/// Builds a macOS Code Signing Designated Requirement string for `policy`.
///
/// Always pins `identifier "<bundle_id>"` AND an explicit signing authority (`subject.OU` Team ID
/// or exact leaf certificate SHA-1 — falling back to `SecCodeCopySelf` authority when available).
/// Fails closed if no authority can be pinned.
pub fn designated_requirement_for(policy: &HelperIdentityPolicy) -> Result<String, String> {
    let id = &policy.bundle_id;
    validate_req_atom("bundle_id", id)?;
    if let Some(team) = &policy.team_id {
        validate_req_atom("team_id", team)?;
        return Ok(format!(
            "identifier \"{id}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = \"{team}\""
        ));
    }
    if let Some(sha1) = &policy.leaf_cert_sha1 {
        validate_sha1_hex(sha1)?;
        let lower = sha1.to_ascii_lowercase();
        return Ok(format!(
            "identifier \"{id}\" and certificate leaf = H\"{lower}\""
        ));
    }
    #[cfg(target_os = "macos")]
    if let Some(auth) = macos_sec::self_signing_authority() {
        return match auth {
            SigningAuthority::TeamId(team) => {
                validate_req_atom("self_team_id", &team)?;
                Ok(format!(
                    "identifier \"{id}\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = \"{team}\""
                ))
            }
            SigningAuthority::LeafCertSha1(sha1) => {
                validate_sha1_hex(&sha1)?;
                Ok(format!(
                    "identifier \"{id}\" and certificate leaf = H\"{sha1}\""
                ))
            }
        };
    }
    Err(HandsRefusalCode::PeerUntrusted.format(
        "cannot derive signing team or certificate authority for helper verification (fail-closed)",
    ))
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
    #[cfg(test)]
    if test_hooks::forced_verified_sig() {
        return Ok(());
    }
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

/// Fail-closed peer-identity detector identifying a connecting `Nunchiro Hands.app` helper (or
/// any subprocess spawned by it) from kernel peer identity before any op-level routing runs.
///
/// Checks:
/// 1. macOS `LOCAL_PEERTOKEN` -> `SecCode` guest bundle identifier (`dev.nunchiro.app.hands` or
///    `dev.nunchiro.app.rc.hands`), OR
/// 2. peer executable path (and same-UID ancestors) inside `Nunchiro Hands.app/Contents/MacOS/`.
///
/// Fails closed (`true`) if the peer exited, its PID was reused, or the process tree changed
/// during inspection so a connect-write-exit race can never bypass `CallerClass::Hands`.
pub(crate) fn is_hands_helper_peer(stream: &UnixStream, peer: &crate::peer::Peer) -> bool {
    #[cfg(test)]
    if test_hooks::forced_hands_peer() {
        return true;
    }
    #[cfg(target_os = "macos")]
    if let Ok(audit_bytes) = peer_audit_token(stream)
        && let Some(bundle_id) = macos_sec::peer_guest_identifier(&audit_bytes)
        && is_hands_bundle_id(&bundle_id)
    {
        return true;
    }
    crate::peer::exe_path_or_ancestor_matches(peer, is_hands_exe_path).unwrap_or_else(|e| {
        eprintln!(
            "hands peer check failed (pid={}); failing closed as Hands: {e}",
            peer.pid
        );
        true
    })
}

#[cfg(test)]
#[path = "peer_sig_tests.rs"]
pub(crate) mod test_hooks;

struct ChannelCell(OnceLock<Channel>);

impl ChannelCell {
    const fn new() -> Self {
        Self(OnceLock::new())
    }

    fn init(&self, channel: Channel) -> Result<(), Channel> {
        self.0.set(channel)
    }

    fn get(&self) -> Channel {
        self.0.get().copied().unwrap_or(Channel::Dev)
    }
}

static PROCESS_CHANNEL: ChannelCell = ChannelCell::new();

/// Seals the running process's channel once from the binary entrypoint's compile-time stamps.
/// Keeping build-stamp env reads in the binary crate avoids recompiling `nunchiro-core` for
/// stamped builds, while `OnceLock` prevents any runtime code from altering the channel later.
pub fn init_process_channel(channel: Channel) -> Result<(), Channel> {
    PROCESS_CHANNEL.init(channel)
}

/// Returns the current core's channel initialized by the binary entrypoint, defaulting to
/// `Channel::Dev` in uninitialized library or test contexts.
pub fn current_channel() -> Channel {
    PROCESS_CHANNEL.get()
}

/// Discovers the nested `Contents/Helpers/Nunchiro Hands.app` bundle next to the running core,
/// when executing from inside an app bundle.
pub fn bundled_helper_for_current_core() -> Option<(Channel, PathBuf)> {
    let channel = current_channel();
    let exe = std::env::current_exe().ok()?;
    let contents = exe.parent().and_then(Path::parent)?;
    let bundled = contents.join("Helpers/Nunchiro Hands.app");
    if bundled.join("Contents/Info.plist").is_file() {
        Some((channel, bundled))
    } else {
        None
    }
}

/// Discovers the expected helper identity policy for a running core from its own binary layout.
pub fn default_policy_for_current_core() -> HelperIdentityPolicy {
    if let Some((channel, bundled)) = bundled_helper_for_current_core() {
        return HelperIdentityPolicy::from_bundled_helper(channel, bundled);
    }
    HelperIdentityPolicy::for_channel(current_channel(), None)
}

#[cfg(target_os = "macos")]
mod macos_sec {
    use super::{HelperIdentityPolicy, SigningAuthority, designated_requirement_for};
    use nunchiro_wire::HandsRefusalCode;
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    // Distinct opaque marker structs so Rust's type system prevents mixing
    // SecCodeRef (dynamic) vs SecStaticCodeRef (static on-disk) vs SecRequirementRef.
    #[repr(C)]
    struct OpaqueSecCode {
        _private: [u8; 0],
    }
    #[repr(C)]
    struct OpaqueSecStaticCode {
        _private: [u8; 0],
    }
    #[repr(C)]
    struct OpaqueSecRequirement {
        _private: [u8; 0],
    }
    #[repr(C)]
    struct OpaqueSecCertificate {
        _private: [u8; 0],
    }

    type CFTypeRef = *mut c_void;
    type CFAllocatorRef = *const c_void;
    type CFArrayRef = *mut c_void;
    type CFDataRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFURLRef = *const c_void;
    type SecCodeRef = *const OpaqueSecCode;
    type SecStaticCodeRef = *const OpaqueSecStaticCode;
    type SecRequirementRef = *const OpaqueSecRequirement;
    type SecCertificateRef = *const OpaqueSecCertificate;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_SEC_CS_SIGNING_INFORMATION: u32 = 1 << 1;
    const K_SEC_CS_CHECK_ALL_ARCHITECTURES: u32 = 1 << 0;
    const K_SEC_CS_CHECK_NESTED_CODE: u32 = 1 << 3;
    const K_SEC_CS_STRICT_VALIDATE: u32 = 1 << 4;

    struct CfOwned<T>(*const T);
    impl<T> CfOwned<T> {
        fn raw(&self) -> *const T {
            self.0
        }
    }
    impl<T> Drop for CfOwned<T> {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Every `CfOwned` holds a retained CoreFoundation object.
                unsafe { CFRelease(self.0 as CFTypeRef) };
            }
        }
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFRelease(cf: CFTypeRef);
        fn CFDataCreate(alloc: CFAllocatorRef, bytes: *const u8, length: isize) -> CFDataRef;
        fn CFDataGetLength(data: CFDataRef) -> isize;
        fn CFDataGetBytePtr(data: CFDataRef) -> *const u8;
        fn CFArrayGetCount(array: CFArrayRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: isize) -> *mut c_void;
        fn CFDictionaryGetValue(dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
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
        fn CFStringGetLength(string: CFStringRef) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFStringGetCString(
            string: CFStringRef,
            buffer: *mut u8,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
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
        static kSecCodeInfoIdentifier: CFStringRef;
        static kSecCodeInfoTeamIdentifier: CFStringRef;
        static kSecCodeInfoCertificates: CFStringRef;
        fn SecCodeCopySelf(flags: u32, self_code: *mut SecCodeRef) -> i32;
        fn SecCodeCopyStaticCode(
            code: SecCodeRef,
            flags: u32,
            static_code: *mut SecStaticCodeRef,
        ) -> i32;
        fn SecCodeCopySigningInformation(
            code: SecStaticCodeRef,
            flags: u32,
            information: *mut CFDictionaryRef,
        ) -> i32;
        fn SecCertificateCopyData(certificate: SecCertificateRef) -> CFDataRef;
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
        fn SecStaticCodeCheckValidity(
            static_code: SecStaticCodeRef,
            flags: u32,
            requirement: SecRequirementRef,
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

    unsafe extern "C" {
        fn CC_SHA1(data: *const c_void, len: u32, md: *mut u8) -> *mut u8;
    }

    unsafe fn cf_string_to_rust(cf_str: CFStringRef) -> Option<String> {
        if cf_str.is_null() {
            return None;
        }
        let len = unsafe { CFStringGetLength(cf_str) };
        let max = unsafe { CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) } + 1;
        if max <= 1 || max > 4096 {
            return None;
        }
        let mut buf = vec![0u8; max as usize];
        let ok =
            unsafe { CFStringGetCString(cf_str, buf.as_mut_ptr(), max, K_CF_STRING_ENCODING_UTF8) };
        if ok == 0 {
            return None;
        }
        let nul = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        String::from_utf8(buf[..nul].to_vec()).ok()
    }

    /// Inspects the running core's own code signature (`SecCodeCopySelf`) to anchor Team ID or
    /// leaf certificate SHA-1. Returns `None` for unsigned or ad-hoc binaries.
    pub fn self_signing_authority() -> Option<SigningAuthority> {
        // SAFETY: All returned CF objects are owned by `CfOwned` and released on drop.
        unsafe {
            let mut self_code: SecCodeRef = std::ptr::null();
            if SecCodeCopySelf(0, &mut self_code) != 0 || self_code.is_null() {
                return None;
            }
            let _self_guard = CfOwned(self_code);
            let mut self_static: SecStaticCodeRef = std::ptr::null();
            if SecCodeCopyStaticCode(self_code, 0, &mut self_static) != 0 || self_static.is_null() {
                return None;
            }
            let _static_guard = CfOwned(self_static);
            let mut info: CFDictionaryRef = std::ptr::null();
            if SecCodeCopySigningInformation(self_static, K_SEC_CS_SIGNING_INFORMATION, &mut info)
                != 0
                || info.is_null()
            {
                return None;
            }
            let _info_guard = CfOwned(info);
            let team_val = CFDictionaryGetValue(info, kSecCodeInfoTeamIdentifier);
            if let Some(team) = cf_string_to_rust(team_val)
                && !team.is_empty()
            {
                return Some(SigningAuthority::TeamId(team));
            }
            let certs = CFDictionaryGetValue(info, kSecCodeInfoCertificates).cast_mut();
            if certs.is_null() || CFArrayGetCount(certs) <= 0 {
                return None;
            }
            let leaf = CFArrayGetValueAtIndex(certs, 0) as SecCertificateRef;
            if leaf.is_null() {
                return None;
            }
            let data = SecCertificateCopyData(leaf);
            if data.is_null() {
                return None;
            }
            let _data_guard = CfOwned(data);
            let len = CFDataGetLength(data);
            let ptr = CFDataGetBytePtr(data);
            if len <= 0 || ptr.is_null() || len > (1 << 20) {
                return None;
            }
            let mut digest = [0u8; 20];
            CC_SHA1(ptr.cast(), len as u32, digest.as_mut_ptr());
            let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            Some(SigningAuthority::LeafCertSha1(hex))
        }
    }

    fn requirement_from_string(req_str: &str) -> Result<CfOwned<OpaqueSecRequirement>, String> {
        let bytes = req_str.as_bytes();
        // SAFETY: `bytes` is valid UTF-8; CFString and SecRequirement are owned by `CfOwned`.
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
            let _str_guard = CfOwned(cf_str);
            let mut req: SecRequirementRef = std::ptr::null();
            let st = SecRequirementCreateWithString(cf_str, 0, &mut req);
            if st != 0 || req.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted
                    .format(&format!("invalid code-signing requirement (OSStatus={st})")));
            }
            Ok(CfOwned(req))
        }
    }

    fn requirement_from_bundle(
        path: &Path,
        anchor: &CfOwned<OpaqueSecRequirement>,
    ) -> Result<CfOwned<OpaqueSecRequirement>, String> {
        let bytes = path.as_os_str().as_bytes();
        // SAFETY: `bytes` is a valid path byte slice; returned CF objects are owned by `CfOwned`.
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
            let _url_guard = CfOwned(url);
            let mut static_code: SecStaticCodeRef = std::ptr::null();
            let st = SecStaticCodeCreateWithPath(url, 0, &mut static_code);
            if st != 0 || static_code.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "bundled helper static code unavailable (OSStatus={st})"
                )));
            }
            let _sc_guard = CfOwned(static_code);
            // Validate static bundle integrity AND pin against bundle_id + signing authority.
            let flags = K_SEC_CS_CHECK_ALL_ARCHITECTURES
                | K_SEC_CS_CHECK_NESTED_CODE
                | K_SEC_CS_STRICT_VALIDATE;
            let self_ok = SecStaticCodeCheckValidity(static_code, flags, anchor.raw());
            if self_ok != 0 {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "bundled helper signature invalid or untrusted (OSStatus={self_ok})"
                )));
            }
            let mut req: SecRequirementRef = std::ptr::null();
            let dr_st = SecCodeCopyDesignatedRequirement(static_code, 0, &mut req);
            if dr_st != 0 || req.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "bundled helper designated requirement unavailable (OSStatus={dr_st})"
                )));
            }
            Ok(CfOwned(req))
        }
    }

    fn copy_guest_for_audit_token(
        audit_bytes: &[u8; 32],
    ) -> Result<CfOwned<OpaqueSecCode>, String> {
        // SAFETY: `audit_bytes` is a 32-byte `audit_token_t`; all CF objects are managed by `CfOwned`.
        unsafe {
            let token_data = CFDataCreate(std::ptr::null(), audit_bytes.as_ptr(), 32);
            if token_data.is_null() {
                return Err(
                    HandsRefusalCode::PeerUntrusted.format("failed to allocate audit token CFData")
                );
            }
            let _data_guard = CfOwned(token_data);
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
            let _attrs_guard = CfOwned(attrs);
            let mut guest: SecCodeRef = std::ptr::null();
            let st = SecCodeCopyGuestWithAttributes(std::ptr::null(), attrs, 0, &mut guest);
            if st != 0 || guest.is_null() {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "SecCodeCopyGuestWithAttributes refused peer (OSStatus={st})"
                )));
            }
            Ok(CfOwned(guest))
        }
    }

    /// Reads the connecting peer's code-signing bundle identifier (`kSecCodeInfoIdentifier`)
    /// from its kernel `audit_token_t`. Returns `None` if unavailable or unsigned.
    pub fn peer_guest_identifier(audit_bytes: &[u8; 32]) -> Option<String> {
        let guest = copy_guest_for_audit_token(audit_bytes).ok()?;
        // SAFETY: All returned CF objects are owned by `CfOwned` and released on drop.
        unsafe {
            let mut static_code: SecStaticCodeRef = std::ptr::null();
            if SecCodeCopyStaticCode(guest.raw(), 0, &mut static_code) != 0 || static_code.is_null()
            {
                return None;
            }
            let _sc_guard = CfOwned(static_code);
            let mut info: CFDictionaryRef = std::ptr::null();
            if SecCodeCopySigningInformation(static_code, K_SEC_CS_SIGNING_INFORMATION, &mut info)
                != 0
                || info.is_null()
            {
                return None;
            }
            let _info_guard = CfOwned(info);
            let id_val = CFDictionaryGetValue(info, kSecCodeInfoIdentifier);
            cf_string_to_rust(id_val)
        }
    }

    pub fn verify_audit_token(
        audit_bytes: &[u8; 32],
        policy: &HelperIdentityPolicy,
    ) -> Result<(), String> {
        let anchor_str = designated_requirement_for(policy)?;
        let anchor_req = requirement_from_string(&anchor_str)?;
        let bundle_req = match &policy.bundled_helper {
            Some(path) => Some(requirement_from_bundle(path, &anchor_req)?),
            None => None,
        };
        let guest = copy_guest_for_audit_token(audit_bytes)?;
        // SAFETY: `guest`, `anchor_req`, and `bundle_req` are live retained CF objects.
        unsafe {
            let anchor_ok = SecCodeCheckValidity(guest.raw(), 0, anchor_req.raw());
            if anchor_ok != 0 {
                return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                    "peer code signature does not satisfy Nunchiro Hands authority requirement (OSStatus={anchor_ok})"
                )));
            }
            if let Some(ref b_req) = bundle_req {
                let valid = SecCodeCheckValidity(guest.raw(), 0, b_req.raw());
                if valid != 0 {
                    return Err(HandsRefusalCode::PeerUntrusted.format(&format!(
                        "peer code signature does not satisfy bundled Nunchiro Hands requirement (OSStatus={valid})"
                    )));
                }
            }
            Ok(())
        }
    }
}
