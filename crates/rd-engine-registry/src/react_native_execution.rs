//! Source-JS/ARM64 adapter with a distinct process type at the registry boundary.

use crate::{Artifact, EngineEvent, EngineSyscall};
use rd_apk::RdResult;

#[derive(Debug)]
pub struct ReactNativeProcess(crate::native_execution::NativeProcess);

impl ReactNativeProcess {
    pub fn from_apk_with_activity(
        apk: std::sync::Arc<rd_apk::Apk>,
        activity_desc: &str,
    ) -> RdResult<Self> {
        if activity_desc != "Lorg/rustydroid/nativeworkbench/MainActivity;" {
            return Err(rd_engine_react_native::error(
                "MISSING_ENTRY",
                "the React Native demo only launches its project-owned MainActivity",
            ));
        }
        crate::native_execution::NativeProcess::from_apk_with_activity(
            "react-native",
            apk,
            activity_desc,
        )
        .map(Self)
    }

    pub fn parse(artifact: Artifact<'_>) -> RdResult<Self> {
        if artifact.bytes.len() as u64 > 256 * 1024 * 1024 {
            return Err(rd_engine_react_native::error(
                "APK_TOO_LARGE",
                "React Native demo APK exceeds 256 MiB",
            ));
        }
        let apk = std::sync::Arc::new(rd_apk::Apk::from_bytes(artifact.bytes.to_vec())?);
        let activity = apk
            .manifest
            .application
            .components
            .iter()
            .find(|component| {
                matches!(component.kind, rd_apk::manifest::ComponentKind::Activity)
                    && component.is_launcher
                    && component.enabled != Some(false)
            })
            .ok_or_else(|| {
                rd_engine_react_native::error("MISSING_ENTRY", "no enabled launcher activity")
            })?;
        let activity_desc = format!("L{};", activity.class_name.replace('.', "/"));
        Self::from_apk_with_activity(apk, &activity_desc)
    }

    pub(crate) fn validate_apk(apk: &rd_apk::Apk) -> RdResult<()> {
        if apk.manifest.package != "org.rustydroid.demo.reactnative" {
            return Err(rd_engine_react_native::error(
                "APK_REJECTED",
                "only the project-owned React Native demo package is supported",
            ));
        }
        if apk.manifest.min_sdk < 26 {
            return Err(rd_engine_react_native::error(
                "UNSUPPORTED_API_FLOOR",
                "React Native demo requires minSdkVersion 26 or greater",
            ));
        }
        if apk.native_libs.len() != 1 || apk.native_libs[0] != "lib/arm64-v8a/librdcalc.so" {
            return Err(rd_engine_react_native::error(
                "UNSUPPORTED_ABI",
                "the React Native demo APK must contain only arm64-v8a native libraries",
            ));
        }
        if !apk.manifest.application.components.iter().any(|component| {
            matches!(component.kind, rd_apk::manifest::ComponentKind::Activity)
                && component.class_name == "org.rustydroid.nativeworkbench.MainActivity"
                && component.is_launcher
                && component.enabled != Some(false)
        }) {
            return Err(rd_engine_react_native::error(
                "MISSING_ENTRY",
                "the project-owned React Native MainActivity must be the enabled launcher",
            ));
        }
        rd_engine_react_native::read_demo_bundle(apk)?;
        Ok(())
    }

    pub(crate) fn validate_bridge(dexes: &[rd_dex::Dex]) -> RdResult<()> {
        let bridge = "Lio/rustydroid/reactnative/ReactNativeBridge;";
        for dex in dexes {
            for class in &dex.class_defs {
                if dex.type_str(class.class_idx) != bridge || class.class_data_off == 0 {
                    continue;
                }
                let data = rd_dex::classes::parse_class_data(&dex.data, class.class_data_off)
                    .map_err(|cause| rd_engine_react_native::error(&cause.code, cause.cause))?;
                for method in data.direct_methods.iter().chain(&data.virtual_methods) {
                    let method_id =
                        dex.method_ids
                            .get(method.method_idx as usize)
                            .ok_or_else(|| {
                                rd_engine_react_native::error(
                                    "DEX_PARSE_ERROR",
                                    "bridge method index out of bounds",
                                )
                            })?;
                    let proto = rd_vm::classpath::proto_descriptor(dex, method_id.proto_idx)
                        .map_err(|cause| rd_engine_react_native::error(&cause.code, cause.cause))?;
                    if dex.string(method_id.name_idx) == "evaluate"
                        && proto == "(Ljava/lang/String;)I"
                        && method.access_flags & rd_dex::fields::ACC_STATIC != 0
                        && method.access_flags & rd_dex::fields::ACC_NATIVE != 0
                    {
                        return Ok(());
                    }
                }
            }
        }
        Err(rd_engine_react_native::error(
            "MISSING_ENTRY",
            "source APK must declare static native ReactNativeBridge.evaluate(String)I",
        ))
    }

    pub fn report(&self) -> serde_json::Value {
        self.0.report()
    }

    pub(crate) fn engine_id(&self) -> &str {
        self.0.engine_id()
    }

    pub fn into_engine(self) -> rd_vm::Engine {
        self.0.into_engine()
    }

    pub fn event(&mut self, event: EngineEvent<'_>) -> RdResult<()> {
        self.0.event(event)
    }

    pub(crate) fn syscall(&mut self, call: EngineSyscall<'_>) -> RdResult<()> {
        self.0.syscall(call)
    }
}
