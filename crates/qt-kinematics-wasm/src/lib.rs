//! Standalone pure planar arm example. No filesystem, WASI or network imports.
#![cfg(target_arch = "wasm32")]
wit_bindgen::generate!({path:"../../sdk/wit",world:"workspace-provider"});
use exports::workspace::plugin::provider::Guest;
use workspace::plugin::types::TransportError;

struct Arm;

// This deliberately bypasses the SDK WIT world.  The host must reject the
// resulting core Wasm import rather than accidentally providing ambient APIs.
#[cfg(feature = "wasm-test-denied-import")]
#[link(wasm_import_module = "forbidden:ambient")]
unsafe extern "C" {
    fn denied_import();
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    lengths: [f64; 2],
    angles: [f64; 2],
}

fn invalid() -> TransportError {
    TransportError {
        code: "INVALID_ARGUMENT".to_owned(),
        message: "expected two positive lengths and two finite joint angles".to_owned(),
    }
}

fn sandbox_fixture() -> Option<Result<Vec<u8>, TransportError>> {
    #[cfg(feature = "wasm-test-denied-import")]
    unsafe {
        denied_import();
    }
    if cfg!(feature = "wasm-test-cancel-inflight") {
        // The test host waits for this SDK call before setting cancellation;
        // the following loop therefore executes inside the guest.
        let _ = workspace::plugin::host::log(workspace::plugin::types::LogLevel::Info, "in-flight");
        loop {
            std::hint::spin_loop();
        }
    }
    if cfg!(feature = "wasm-test-trap") {
        panic!("intentional Wasm sandbox fault");
    }
    if cfg!(feature = "wasm-test-fuel") {
        // Exceeds the execution budget even on a fast host.
        loop {
            std::hint::spin_loop();
        }
    }
    if cfg!(feature = "wasm-test-memory") {
        // A growth of 257 pages alone exceeds the 16 MiB store limit.
        // If the host allows growth or merely returns -1 the harness fails.
        std::hint::black_box(core::arch::wasm32::memory_grow::<0>(257));
    }
    if cfg!(feature = "wasm-test-host-budget") {
        for _ in 0..65 {
            std::hint::black_box(workspace::plugin::host::is_cancelled());
        }
    }
    if cfg!(feature = "wasm-test-oversized-output") {
        return Some(Ok(vec![0; 64 * 1024 + 1]));
    }
    None
}

impl Guest for Arm {
    fn initialize(config: Vec<u8>) -> Result<(), TransportError> {
        if config != b"{}" {
            return Err(invalid());
        }
        Ok(())
    }
    fn invoke(request: Vec<u8>) -> Result<Vec<u8>, TransportError> {
        if workspace::plugin::host::is_cancelled() {
            return Err(TransportError {
                code: "CANCELLED".into(),
                message: "request cancelled".into(),
            });
        }
        if let Some(reply) = sandbox_fixture() {
            return reply;
        }
        let Input {
            lengths: [a, b],
            angles: [u, v],
        } = serde_json::from_slice(&request).map_err(|_| invalid())?;
        if a <= 0. || b <= 0. {
            return Err(invalid());
        }
        let x = a * u.cos() + b * (u + v).cos();
        let y = a * u.sin() + b * (u + v).sin();
        if !x.is_finite() || !y.is_finite() {
            return Err(invalid());
        }
        serde_json::to_vec(&serde_json::json!({"x":x,"y":y})).map_err(|_| invalid())
    }
    fn shutdown() -> Result<(), TransportError> {
        Ok(())
    }
}
export!(Arm);
