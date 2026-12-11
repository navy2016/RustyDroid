//! E2E regression for the real NewPipe `Application.onCreate`.
//!
//! Three gaps discovered by running the golden APK end to end are pinned here,
//! because each one stopped the app *before* any UI existed and each has a
//! unit test only at the intrinsic level:
//!
//! 1. `Collections.binarySearch(List, Object)` — used by
//!    `PreferenceManager.setDefaultValues` (PR #506);
//! 2. `TypedArray.getTextArray(int)` over ARSC array resources — used by
//!    `MultiSelectListPreference.onGetDefaultValue` (PR #507);
//! 3. Java field hiding on the VM heap — `SwitchPreference.mListener` used to
//!    collapse into `Preference.mListener` (PR #506).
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
        .args(["app", "run", "--trace", &apk.to_string_lossy()])
        .output()
        .expect("rd app run executa");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    eprintln!("NewPipe rd app run exit status: {}", out.status);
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
    // an Application method reference. A negative-only test could pass when
    // the app failed even earlier, so require evidence that the override ran
    // when launch itself has not yet succeeded. This does not claim that the
    // app reaches onCreate or a first frame.
    let version = rd_apk::Apk::open(&apk)
        .expect("parse golden APK")
        .manifest
        .version_code;
    if version == Some(1017) {
        assert!(
            out.status.success()
                || combined
                    .contains("T/RustyDroid: call Lorg/schabi/newpipe/App;->attachBaseContext"),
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
    // 2. array resources / getTextArray gap
    assert!(
        !combined.contains("array-length em null"),
        "TypedArray.getTextArray voltou a devolver null: {combined}"
    );
    // 3. field hiding: the preference stack must not throw from the inflate
    assert!(
        !combined.contains("Error inflating class SwitchPreferenceCompat"),
        "field hiding regrediu (SwitchPreference.mListener): {combined}"
    );
    assert!(
        !combined.contains("Error inflating class MultiSelectListPreference"),
        "ARSC array resources regrediram: {combined}"
    );
    // 4. the socket factories must exist (okhttp builds its client eagerly);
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
        !combined
            .contains("invoke em receiver null: Landroid/view/View;->setOnClickListener"),
        "RecyclerView.ViewHolder.itemView was not initialized: {combined}"
    );
    // These are regression markers, not proof of a successful launch. The last
    // run inflated CheckedTextView and then failed when Material's adapter read
    // the DEX-visible RecyclerView.ViewHolder.itemView field.
}
