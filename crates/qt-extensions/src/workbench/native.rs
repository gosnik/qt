//! Version 1 C ABI loader for explicitly trusted workbench providers.
//!
//! This module deliberately keeps the dynamic library resident.  A provider's
//! function pointers and instance are never allowed to outlive the library.

use super::native_abi::{
    ABI_V1, BAD_ABI, ByteSpan, CANCELLED, GetProviderApi, HostCallV1, INTERNAL_ERROR,
    INVALID_REQUEST, OK, ProviderApiV1,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use libloading::Library;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    io::Write,
    mem::size_of,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::TempPath;

/// Inputs and replies are deliberately small enough that a trusted provider
/// cannot make the host allocate an unbounded response through the callback.
pub const MAX_JSON_BYTES: usize = 1024 * 1024;

/// A loaded provider. Calls are serialized by `&mut self`; dropping destroys
/// the instance but intentionally does not unload the native library.
pub struct NativeProvider {
    api: ProviderApiV1,
    instance: *mut c_void,
    // The materialized binary lives at least as long as this provider. On
    // Windows its deletion after a leaked library is expected to fail; the OS
    // releases the loaded image at process exit.
    _artifact: TempPath,
}

impl NativeProvider {
    /// Validates every host-controlled property before the operating system is
    /// asked to load executable code.
    pub fn load(
        bytes: &[u8],
        expected_sha256: [u8; 32],
        target: &str,
        config: &[u8],
        trusted: bool,
    ) -> Result<Self> {
        ensure!(trusted, "native provider has not been explicitly trusted");
        ensure!(
            target == host_target(),
            "native provider target `{target}` does not match host `{}`",
            host_target()
        );
        ensure!(
            Sha256::digest(bytes).as_slice() == expected_sha256,
            "native provider digest does not match its pinned digest"
        );
        validate_json(config, "provider config")?;
        ensure!(!bytes.is_empty(), "native provider binary is empty");

        let artifact = materialize(bytes)?;
        let artifact_path: &Path = artifact.as_ref();
        let library = unsafe { Library::new(artifact_path) }
            .with_context(|| format!("cannot load native provider {}", artifact_path.display()))?;
        // No loaded provider library is ever unloaded. This happens before the
        // symbol/table handshake too: a malformed trusted library may have run
        // loader initialization, and keeping it resident avoids unloading code
        // reached by that initialization.
        let library: &'static Library = Box::leak(Box::new(library));
        let api = unsafe {
            let entry = library
                .get::<GetProviderApi>(b"workspace_provider_get_api\0")
                .context("native provider does not export workspace_provider_get_api")?;
            let entry = *entry;
            let mut api = ProviderApiV1 {
                abi_version: 0,
                struct_size: 0,
                create: None,
                invoke: None,
                destroy: None,
            };
            let rc = entry(ABI_V1, &mut api, size_of::<ProviderApiV1>() as u32);
            ensure!(
                rc == OK,
                "native provider rejected ABI v{ABI_V1} (status {rc})"
            );
            validate_api(&api)?;
            api
        };

        let mut instance = std::ptr::null_mut();
        let rc = unsafe { api.create.expect("validated create")(span(config), &mut instance) };
        ensure!(
            rc == OK && !instance.is_null(),
            "native provider create failed (status {rc})"
        );
        Ok(Self {
            api,
            instance,
            _artifact: artifact,
        })
    }

    /// Invokes one synchronous request. The callback buffer is valid only for
    /// this call and providers must issue exactly one reply on success.
    pub fn invoke(&mut self, request: &[u8], cancelled: &AtomicBool) -> Result<Vec<u8>> {
        validate_json(request, "provider request")?;
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "native provider invocation cancelled"
        );
        let mut reply = ReplyState {
            cancelled,
            reply: None,
            protocol_error: false,
        };
        let host = HostCallV1 {
            abi_version: ABI_V1,
            struct_size: size_of::<HostCallV1>() as u32,
            context: (&mut reply as *mut ReplyState).cast(),
            write_reply,
            read_blob,
            is_cancelled,
            log,
        };
        let rc = unsafe {
            self.api.invoke.expect("validated invoke")(self.instance, span(request), &host)
        };
        if rc == CANCELLED || cancelled.load(Ordering::Acquire) {
            bail!("native provider invocation cancelled");
        }
        ensure!(
            !reply.protocol_error,
            "native provider sent an invalid or duplicate reply"
        );
        match rc {
            OK => (),
            BAD_ABI => bail!("native provider rejected ABI"),
            INTERNAL_ERROR => bail!("native provider internal error"),
            _ => bail!("native provider invoke failed (status {rc})"),
        }
        let reply = reply
            .reply
            .ok_or_else(|| anyhow!("native provider returned without a reply"))?;
        validate_json(&reply, "native provider reply")?;
        Ok(reply)
    }
}

impl Drop for NativeProvider {
    fn drop(&mut self) {
        if !self.instance.is_null() {
            unsafe { self.api.destroy.expect("validated destroy")(self.instance) };
            self.instance = std::ptr::null_mut();
        }
    }
}

fn validate_api(api: &ProviderApiV1) -> Result<()> {
    ensure!(
        api.abi_version == ABI_V1,
        "native provider reports unsupported ABI v{}",
        api.abi_version
    );
    ensure!(
        api.struct_size as usize >= size_of::<ProviderApiV1>(),
        "native provider function table is too small"
    );
    ensure!(
        api.create.is_some() && api.invoke.is_some() && api.destroy.is_some(),
        "native provider function table is missing a required entry"
    );
    Ok(())
}

fn validate_json(bytes: &[u8], label: &str) -> Result<()> {
    ensure!(
        bytes.len() <= MAX_JSON_BYTES,
        "{label} exceeds {MAX_JSON_BYTES} bytes"
    );
    std::str::from_utf8(bytes).with_context(|| format!("{label} is not UTF-8"))?;
    serde_json::from_slice::<serde_json::Value>(bytes)
        .with_context(|| format!("{label} is not JSON"))?;
    Ok(())
}

pub(super) fn host_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn materialize(bytes: &[u8]) -> Result<TempPath> {
    let suffix = if cfg!(target_os = "windows") {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    };
    let mut file = tempfile::Builder::new()
        .prefix("qt-native-provider-")
        .suffix(suffix)
        .tempfile()?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(file.into_temp_path())
}

fn span(bytes: &[u8]) -> ByteSpan {
    ByteSpan {
        ptr: bytes.as_ptr(),
        len: bytes.len(),
    }
}

struct ReplyState<'a> {
    cancelled: &'a AtomicBool,
    reply: Option<Vec<u8>>,
    protocol_error: bool,
}

unsafe extern "C" fn write_reply(context: *mut c_void, bytes: ByteSpan) -> i32 {
    if context.is_null() {
        return INVALID_REQUEST;
    }
    let state = unsafe { &mut *context.cast::<ReplyState<'_>>() };
    if bytes.len > MAX_JSON_BYTES || (bytes.len != 0 && bytes.ptr.is_null()) {
        state.protocol_error = true;
        return INVALID_REQUEST;
    }
    if state.reply.is_some() {
        state.protocol_error = true;
        return INVALID_REQUEST;
    }
    let value = if bytes.len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes.ptr, bytes.len) }
    };
    if std::str::from_utf8(value).is_err()
        || serde_json::from_slice::<serde_json::Value>(value).is_err()
    {
        state.protocol_error = true;
        return INVALID_REQUEST;
    }
    state.reply = Some(value.to_vec());
    OK
}

unsafe extern "C" fn read_blob(
    _context: *mut c_void,
    _handle: ByteSpan,
    _offset: u64,
    _dst: *mut u8,
    _capacity: usize,
    written: *mut usize,
) -> i32 {
    if !written.is_null() {
        unsafe {
            *written = 0;
        }
    }
    INVALID_REQUEST
}

unsafe extern "C" fn is_cancelled(context: *mut c_void) -> u8 {
    if context.is_null() {
        return 1;
    }
    let state = unsafe { &*context.cast::<ReplyState<'_>>() };
    u8::from(state.cancelled.load(Ordering::Acquire))
}

unsafe extern "C" fn log(_context: *mut c_void, _level: u32, message: ByteSpan) -> i32 {
    if message.len > MAX_JSON_BYTES || (message.len != 0 && message.ptr.is_null()) {
        return INVALID_REQUEST;
    }
    let bytes = if message.len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(message.ptr, message.len) }
    };
    if std::str::from_utf8(bytes).is_err() {
        return INVALID_REQUEST;
    }
    OK
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use std::{collections::BTreeMap, fs, process::Command, sync::Arc, thread, time::Duration};

    #[test]
    fn rejects_incompatible_or_incomplete_tables() {
        let mut api = ProviderApiV1 {
            abi_version: ABI_V1 + 1,
            struct_size: size_of::<ProviderApiV1>() as u32,
            create: None,
            invoke: None,
            destroy: None,
        };
        assert!(validate_api(&api).is_err());
        api.abi_version = ABI_V1;
        api.struct_size = 0;
        assert!(validate_api(&api).is_err());
    }

    #[test]
    fn c_layout_has_expected_header_prefix() {
        assert_eq!(std::mem::offset_of!(ProviderApiV1, abi_version), 0);
        assert_eq!(std::mem::offset_of!(ProviderApiV1, struct_size), 4);
        assert!(size_of::<ProviderApiV1>() >= 8 + 3 * size_of::<usize>());
    }

    // This intentionally uses a C compiler rather than repeating the Rust
    // declarations in a Rust-only test. It is opt-in because it requires the
    // host compiler and dynamic-loader support.
    #[test]
    #[ignore = "requires the installed C compiler"]
    #[cfg(target_os = "linux")]
    fn c_abi_conformance_fixture() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let fixture = root.join("sdk/native/conformance_provider.c");
        let layout = root.join("sdk/native/abi_layout.c");
        let include = root.join("sdk/native");
        let temp = tempfile::tempdir()?;
        let library = temp.path().join("provider.so");
        let layout_program = temp.path().join("abi-layout");

        compile_c(&include, &fixture, &library, true)?;
        compile_c(&include, &layout, &layout_program, false)?;
        assert_c_layout(&layout_program)?;

        let bytes = fs::read(&library)?;
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        let request = br#"{"request":"fixture"}"#;
        let cancelled = AtomicBool::new(false);

        let mut provider = load_fixture(&bytes, digest, br#"{"mode":"ok"}"#)?;
        assert_eq!(provider.invoke(request, &cancelled)?, br#"{"ok":true}"#);
        drop(provider);

        for mode in ["invalid", "duplicate"] {
            let mut provider =
                load_fixture(&bytes, digest, format!(r#"{{"mode":"{mode}"}}"#).as_bytes())?;
            let error = provider.invoke(request, &cancelled).unwrap_err();
            assert!(error.to_string().contains("invalid or duplicate reply"));
        }

        // Every call so far, including the protocol errors, must be
        // followed by exactly one destruction.
        let log = library.with_extension("trace");
        assert_eq!(fs::read(&log)?, b"ixixix");
        fs::remove_file(&log)?;
        let mut provider = load_fixture(&bytes, digest, br#"{"mode":"cancel"}"#)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&cancelled);
        let started = log.clone();
        let signaler = thread::spawn(move || {
            for _ in 0..1000 {
                if fs::read(&started).is_ok_and(|trace| trace == b"i") {
                    signal.store(true, Ordering::Release);
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
            panic!("provider never signalled entry");
        });
        let error = provider.invoke(request, &cancelled).unwrap_err();
        signaler.join().unwrap();
        assert!(error.to_string().contains("cancelled"));
        drop(provider);
        assert_eq!(fs::read(&log)?, b"icx");

        let mut provider = load_fixture(&bytes, digest, br#"{"mode":"ok"}"#)?;
        let error = provider
            .invoke(request, &AtomicBool::new(true))
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"));
        assert_eq!(fs::read(&log)?, b"icx");
        assert_eq!(
            provider.invoke(request, &AtomicBool::new(false))?,
            br#"{"ok":true}"#
        );
        drop(provider);
        assert_eq!(fs::read(log)?, b"icxix");
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn compile_c(include: &Path, source: &Path, output: &Path, shared: bool) -> Result<()> {
        let mut command = Command::new("cc");
        command.args(["-std=c11", "-Wall", "-Wextra", "-Werror"]);
        if shared {
            command.args(["-shared", "-fPIC"]);
            let log = serde_json::to_string(&output.with_extension("trace"))?;
            command.arg(format!("-DQT_FIXTURE_LOG={log}"));
        }
        let status = command
            .arg("-I")
            .arg(include)
            .arg(source)
            .arg("-o")
            .arg(output)
            .status()
            .context("could not run C compiler")?;
        ensure!(
            status.success(),
            "C compiler rejected ABI conformance fixture"
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn assert_c_layout(program: &Path) -> Result<()> {
        let output = Command::new(program).output()?;
        ensure!(output.status.success(), "C ABI layout fixture failed");
        let values: BTreeMap<_, _> = std::str::from_utf8(&output.stdout)?
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| Ok((key, value.parse::<usize>()?)))
            .collect::<Result<_>>()?;
        let value = |key| {
            values
                .get(key)
                .copied()
                .ok_or_else(|| anyhow!("missing C ABI value {key}"))
        };
        assert_eq!(value("byte_span.size")?, size_of::<ByteSpan>());
        assert_eq!(value("byte_span.align")?, std::mem::align_of::<ByteSpan>());
        assert_eq!(value("byte_span.ptr")?, std::mem::offset_of!(ByteSpan, ptr));
        assert_eq!(value("byte_span.len")?, std::mem::offset_of!(ByteSpan, len));
        assert_eq!(value("host.size")?, size_of::<HostCallV1>());
        assert_eq!(value("host.align")?, std::mem::align_of::<HostCallV1>());
        assert_eq!(
            value("host.abi_version")?,
            std::mem::offset_of!(HostCallV1, abi_version)
        );
        assert_eq!(
            value("host.struct_size")?,
            std::mem::offset_of!(HostCallV1, struct_size)
        );
        assert_eq!(
            value("host.context")?,
            std::mem::offset_of!(HostCallV1, context)
        );
        assert_eq!(
            value("host.write_reply")?,
            std::mem::offset_of!(HostCallV1, write_reply)
        );
        assert_eq!(
            value("host.read_blob")?,
            std::mem::offset_of!(HostCallV1, read_blob)
        );
        assert_eq!(
            value("host.is_cancelled")?,
            std::mem::offset_of!(HostCallV1, is_cancelled)
        );
        assert_eq!(value("host.log")?, std::mem::offset_of!(HostCallV1, log));
        assert_eq!(value("provider.size")?, size_of::<ProviderApiV1>());
        assert_eq!(
            value("provider.align")?,
            std::mem::align_of::<ProviderApiV1>()
        );
        assert_eq!(
            value("provider.abi_version")?,
            std::mem::offset_of!(ProviderApiV1, abi_version)
        );
        assert_eq!(
            value("provider.struct_size")?,
            std::mem::offset_of!(ProviderApiV1, struct_size)
        );
        assert_eq!(
            value("provider.create")?,
            std::mem::offset_of!(ProviderApiV1, create)
        );
        assert_eq!(
            value("provider.invoke")?,
            std::mem::offset_of!(ProviderApiV1, invoke)
        );
        assert_eq!(
            value("provider.destroy")?,
            std::mem::offset_of!(ProviderApiV1, destroy)
        );
        assert_eq!(value("status.ok")?, OK as usize);
        assert_eq!(value("status.bad_abi")?, BAD_ABI as usize);
        assert_eq!(value("status.invalid_request")?, INVALID_REQUEST as usize);
        assert_eq!(value("status.cancelled")?, CANCELLED as usize);
        assert_eq!(value("status.internal_error")?, INTERNAL_ERROR as usize);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn load_fixture(bytes: &[u8], digest: [u8; 32], config: &[u8]) -> Result<NativeProvider> {
        NativeProvider::load(bytes, digest, &host_target(), config, true)
    }
}
