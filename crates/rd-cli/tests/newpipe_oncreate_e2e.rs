//! E2E regression for the real NewPipe `Application.onCreate`.
//!
//! The golden APK run surfaced initialization and UI compatibility gaps; pin
//! those regressions here alongside the intrinsic-level tests.
//!
//! Pinned regressions include initialization, the drawer header binding,
//! and preferences during `Application.onCreate`.
//!
//! The APK is not versioned (GH-05 policy), so the test skips when it is not
//! present, like the F-Droid `onCreate` E2E and the README smoke tests. CI can
//! pass a separately hash-verified upstream release via `RD_NEWPIPE_GOLDEN_APK`.

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn newpipe_attach_base_context_does_not_regress_preferences_and_arrays() {
    let override_apk = std::env::var_os("RD_NEWPIPE_GOLDEN_APK").map(PathBuf::from);
    let apk = override_apk
        .clone()
        .unwrap_or_else(|| repo_root().join("golden-apks/org.schabi.newpipe.apk"));
    if !apk.exists() {
        assert!(
            override_apk.is_none(),
            "RD_NEWPIPE_GOLDEN_APK points to a missing APK: {}",
            apk.display()
        );
        eprintln!(
            "PULANDO: {} ausente — rode ./golden-apks/fetch.sh org.schabi.newpipe",
            apk.display()
        );
        return;
    }

    let out = Command::new(env!("CARGO_BIN_EXE_rd"))
        .env(
            "RD_TRACE_METHOD",
            "Lorg/schabi/newpipe/App;->attachBaseContext",
        )
        .env("RD_TRACE_NEWPIPE_FLOW", "1")
        .args(["app", "run", "--trace", &apk.to_string_lossy()])
        .output()
        .expect("rd app run executa");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    eprintln!("NewPipe rd app run exit status: {}", out.status);
    for line in combined.lines().filter(|line| {
        line.starts_with("[feed-")
            || line.starts_with("[flow-call]")
            || line.starts_with("[flow-return]")
    }) {
        eprintln!("{line}");
    }
    for line in combined
        .lines()
        .rev()
        .take(20)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        eprintln!("{line}");
    }

    // NewPipe 0.29.3 (versionCode 1017) calls super.attachBaseContext via
    // an Application method reference. Require evidence that the override ran;
    // the launch-success assertion below separately rejects later failures.
    let version = rd_apk::Apk::open(&apk)
        .expect("parse golden APK")
        .manifest
        .version_code;
    if version == Some(1017) {
        assert!(
            combined.contains("T/RustyDroid: call Lorg/schabi/newpipe/App;->attachBaseContext"),
            "NewPipe stopped before its Application override: {combined}"
        );
        assert!(
            !combined.contains("método Landroid/app/Application;->attachBaseContext"),
            "inherited Application.attachBaseContext stopped resolving: {combined}"
        );
    }

    // 1. binarySearch gap
    assert!(
        !combined.contains("Collections;->binarySearch"),
        "Collections.binarySearch voltou a faltar no launch: {combined}"
    );
    // 2. NavigationView's app:headerLayout must be inflated for the binding
    //    to find its drawer_header_* children.
    assert!(
        !combined.contains("invoke em receiver null: Landroid/view/View;->getResources"),
        "NewPipe drawer header binding used a null view receiver: {combined}"
    );
    // 3. array resources / getTextArray gap
    assert!(
        !combined.contains("array-length em null"),
        "TypedArray.getTextArray voltou a devolver null: {combined}"
    );
    // 4. field hiding: the preference stack must not throw from the inflate
    assert!(
        !combined.contains("Error inflating class SwitchPreferenceCompat"),
        "field hiding regrediu (SwitchPreference.mListener): {combined}"
    );
    assert!(
        !combined.contains("Error inflating class MultiSelectListPreference"),
        "ARSC array resources regrediram: {combined}"
    );
    // 5. the socket factories must exist (okhttp builds its client eagerly);
    //    the modelled gap is the I/O itself, not the configuration.
    assert!(
        !combined.contains("SocketFactory;->getDefault"),
        "javax.net.SocketFactory.getDefault voltou a faltar: {combined}"
    );
    assert!(
        !combined
            .contains("Landroid/view/animation/PathInterpolator;-><init>(FFFF)V não resolvido"),
        "PathInterpolator constructor resolution regressed: {combined}"
    );
    assert!(
        !combined.contains("tag <CheckedTextView> sem mapeamento no framework host M3"),
        "CheckedTextView host inflation regressed: {combined}"
    );
    assert!(
        !combined.contains("invoke em receiver null: Landroid/view/View;->setOnClickListener"),
        "NewPipe tried to install a click listener on a null View: {combined}"
    );
    assert!(
        out.status.success(),
        "NewPipe app run did not complete successfully: {combined}"
    );
    // A successful launch is required; this test still does not claim a first frame.
}
