//! Source-JavaScript demo bridge supervised by Linux resource limits.

use rd_apk::{Apk, RdError, RdResult};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "worker")]
mod worker;
#[cfg(feature = "worker")]
pub use worker::worker_main;

pub const MODULE_ID: &str = "rd-engine-react-native";
pub const BUNDLE_PATH: &str = "assets/index.android.bundle";
pub const DEMO_BUNDLE: &[u8] =
    include_bytes!("../../../tools/rn-js-spike/fixtures/index.android.bundle");
pub const MAX_BUNDLE_BYTES: usize = 128 * 1024;
pub const MAX_INSTRUCTIONS: usize = 100_000;
pub const MAX_RESPONSE_BYTES: usize = 4096;
pub const WORKER_PATH_ENV: &str = "RD_JS_WORKER";
pub const LIMITATIONS: &str = "project-owned source-JS bridge demo; no React reconciler, Hermes bytecode, TurboModules, Fabric or third-party bundles; RLIMIT_AS is not an RSS ceiling and Linux rlimits are not a complete sandbox";
static WORKER_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub value: i32,
    pub js_instructions_used: u64,
    pub host_calls: u64,
}

pub fn error(code: &str, cause: impl Into<String>) -> RdError {
    RdError::new(code, cause, MODULE_ID).with_suggestion(
        "use the project-owned source-bundle demo on Linux with timeout and shell resource limits; enable react-native-engine in rd",
    )
}

pub fn read_demo_bundle(apk: &Apk) -> RdResult<Vec<u8>> {
    let entries: Vec<_> = apk
        .zip
        .entries()
        .iter()
        .filter(|e| e.name == BUNDLE_PATH)
        .collect();
    if entries.len() != 1 {
        return Err(error(
            "MISSING_ENTRY",
            "exactly one assets/index.android.bundle is required",
        ));
    }
    if entries[0].uncompressed_size > MAX_BUNDLE_BYTES as u64 {
        return Err(error("JS_BUNDLE_LIMIT", "source bundle exceeds 128 KiB"));
    }
    let bundle = apk.zip.read_entry(entries[0])?;
    validate_demo_bundle(&bundle)?;
    Ok(bundle)
}

pub fn validate_demo_bundle(bundle: &[u8]) -> RdResult<()> {
    if bundle.len() > MAX_BUNDLE_BYTES {
        return Err(error("JS_BUNDLE_LIMIT", "source bundle exceeds 128 KiB"));
    }
    if bundle.starts_with(&[0xc6, 0x1f, 0xbc, 0x03, 0xc1, 0x03, 0x19, 0x1f])
        || std::str::from_utf8(bundle).is_err()
        || bundle.contains(&0)
    {
        return Err(error(
            "UNSUPPORTED_JS_FORMAT",
            "Hermes bytecode and binary bundles are not supported",
        ));
    }
    if bundle != DEMO_BUNDLE {
        return Err(error(
            "JS_BUNDLE_REJECTED",
            "only the byte-identical project-owned source bundle may execute",
        ));
    }
    Ok(())
}

pub fn evaluate_demo(bundle: &[u8]) -> RdResult<Outcome> {
    validate_demo_bundle(bundle)?;
    let executable = match std::env::var_os(WORKER_PATH_ENV) {
        Some(path) => std::path::PathBuf::from(path),
        None => {
            std::env::current_exe().map_err(|e| error("JS_WORKER_UNAVAILABLE", e.to_string()))?
        }
    };
    let bytes = supervise(&executable, &["__react-native-worker"], bundle)?;
    let result: Result<Outcome, RdError> =
        serde_json::from_slice(&bytes).map_err(|e| error("JS_WORKER_PROTOCOL", e.to_string()))?;
    let outcome = result?;
    if outcome.host_calls > 1 {
        return Err(error(
            "JS_WORKER_PROTOCOL",
            "demo bundle host-call count exceeded its expected single bridge call",
        ));
    }
    if outcome.js_instructions_used > MAX_INSTRUCTIONS as u64 {
        return Err(error(
            "JS_WORKER_PROTOCOL",
            "worker instruction count exceeds the configured Boa budget",
        ));
    }
    Ok(outcome)
}

fn supervise(executable: &Path, args: &[&str], input: &[u8]) -> RdResult<Vec<u8>> {
    if !cfg!(target_os = "linux") {
        return Err(error(
            "JS_WORKER_UNAVAILABLE",
            "OS resource supervision is implemented only on Linux",
        ));
    }
    let temp_root = std::env::temp_dir().join(format!(
        "rustydroid-rn-worker-{}-{}",
        std::process::id(),
        WORKER_SEQUENCE.fetch_add(1, Ordering::Relaxed),
    ));
    std::fs::create_dir(&temp_root)
        .map_err(|cause| error("JS_WORKER_UNAVAILABLE", cause.to_string()))?;
    let mut command = Command::new("/usr/bin/timeout");
    command
        .args(["-s", "KILL", "-k", "1", "5", "/bin/sh", "-c"])
        .arg(concat!(
            "ulimit -v 524288 || exit 201; ",
            "ulimit -t 3 || exit 202; ",
            "ulimit -s 8192 || exit 203; ",
            "ulimit -n 32 || exit 204; ",
            "ulimit -c 0 || exit 205; ",
            "exec \"$@\""
        ))
        .arg("rustydroid-js-worker")
        .arg(executable)
        .args(args)
        .env_clear()
        .env("LANG", "C")
        .current_dir(&temp_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(source) => {
            std::fs::remove_dir(&temp_root).ok();
            return Err(error("JS_WORKER_UNAVAILABLE", source.to_string()));
        }
    };
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    // Both pipes must progress while timeout owns the process group, including
    // workers that never read stdin or fill stdout before reading their input.
    let (status, written, output) = std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let reader = scope.spawn(move || {
            let mut output = Vec::with_capacity(MAX_RESPONSE_BYTES + 1);
            let mut chunk = [0u8; 1024];
            loop {
                let read = stdout.read(&mut chunk)?;
                if read == 0 {
                    break;
                }
                let remaining = MAX_RESPONSE_BYTES + 1 - output.len();
                output.extend_from_slice(&chunk[..read.min(remaining)]);
                if output.len() > MAX_RESPONSE_BYTES {
                    break;
                }
            }
            Ok::<_, std::io::Error>(output)
        });
        (child.wait(), writer.join(), reader.join())
    });
    let status = status.map_err(|e| error("JS_WORKER_FAILED", e.to_string()));
    let output = output
        .map_err(|_| error("JS_WORKER_FAILED", "worker reader panicked"))
        .and_then(|result| result.map_err(|e| error("JS_WORKER_PROTOCOL", e.to_string())));
    let written = written
        .map_err(|_| error("JS_WORKER_FAILED", "worker writer panicked"))
        .and_then(|result| result.map_err(|e| error("JS_WORKER_PROTOCOL", e.to_string())));
    let cleanup = std::fs::remove_dir_all(&temp_root)
        .map_err(|cause| error("JS_WORKER_FAILED", cause.to_string()));
    let output = output?;
    if output.len() > MAX_RESPONSE_BYTES {
        cleanup?;
        return Err(error(
            "JS_WORKER_OUTPUT_LIMIT",
            "worker response exceeds 4096 bytes",
        ));
    }
    let status = status?;
    cleanup?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::ExitStatusExt;
        if matches!(status.code(), Some(124 | 137)) || matches!(status.signal(), Some(9 | 24)) {
            return Err(error(
                "JS_WORKER_TIMEOUT",
                "worker exceeded wall-clock or CPU budget",
            ));
        }
        let failed_limit = match status.code() {
            Some(201) => Some("address space"),
            Some(202) => Some("CPU time"),
            Some(203) => Some("stack size"),
            Some(204) => Some("open files"),
            Some(205) => Some("core file size"),
            _ => None,
        };
        if let Some(limit) = failed_limit {
            return Err(error(
                "JS_WORKER_UNAVAILABLE",
                format!("worker could not set the {limit} resource limit"),
            ));
        }
    }
    if !status.success() {
        return Err(error(
            "JS_WORKER_FAILED",
            format!("resource-limited worker exited with {status}"),
        ));
    }
    written?;
    if output.is_empty() {
        return Err(error(
            "JS_WORKER_PROTOCOL",
            "worker returned an empty response",
        ));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owned_source_bundle_is_accepted() {
        validate_demo_bundle(DEMO_BUNDLE).unwrap();
        for bytes in [b"while(true){}".as_slice(), b"\xff", b"a\0b"] {
            assert!(validate_demo_bundle(bytes).is_err());
        }
        assert_eq!(
            validate_demo_bundle(&vec![b' '; MAX_BUNDLE_BYTES + 1])
                .unwrap_err()
                .code,
            "JS_BUNDLE_LIMIT"
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn supervisor_bounds_failures_output_and_non_reading_workers() {
        assert_eq!(
            supervise(Path::new("/bin/sh"), &["-c", "exit 7"], b"")
                .unwrap_err()
                .code,
            "JS_WORKER_FAILED"
        );
        let output_error =
            supervise(Path::new("/bin/sh"), &["-c", "exec /usr/bin/yes x"], b"").unwrap_err();
        assert_eq!(
            output_error.code, "JS_WORKER_OUTPUT_LIMIT",
            "unexpected worker output error: {output_error:?}"
        );
        assert_eq!(
            supervise(
                Path::new("/bin/sleep"),
                &["20"],
                &vec![b'x'; MAX_BUNDLE_BYTES]
            )
            .unwrap_err()
            .code,
            "JS_WORKER_TIMEOUT"
        );
    }
}
