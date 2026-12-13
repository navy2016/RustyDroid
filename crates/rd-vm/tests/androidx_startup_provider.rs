#[macro_use]
mod common;

use common::apkfix::{a, ArscFix, AxNode, AxVal};
use common::*;
use rd_vm::androidx::{self, APP_INITIALIZER};
use rd_vm::err::VmExit;
use rd_vm::m8::{self, WORK_MANAGER};
use rd_vm::{Engine, Value};

const PROVIDER: &str = "Landroidx/startup/InitializationProvider;";
const INITIALIZER: &str = "Landroidx/work/WorkManagerInitializer;";
const CONFIGURATION: &str = "Landroidx/work/Configuration;";
const WORK_MANAGER_INITIALIZER_NAME: &str = "androidx.work.WorkManagerInitializer";
const PROVIDER_NAME: &str = "androidx.startup.InitializationProvider";

fn startup_engine(register_work_manager: bool) -> Engine {
    let mut dex = DexBuilder::new();
    let provider_class = dex.class(PROVIDER, "Landroid/content/ContentProvider;");
    let initializer_class = dex.class(INITIALIZER, "Ljava/lang/Object;");
    dex.class(CONFIGURATION, "Ljava/lang/Object;");
    dex.class("LStartupActivity;", "Landroid/app/Activity;");
    let get_context_proto = dex.proto_idx("Landroid/content/Context;", vec![]);
    let get_context = dex.method_idx(
        "Landroid/content/ContentProvider;",
        get_context_proto,
        "getContext",
    );
    let app_initializer_class = dex.class(APP_INITIALIZER, "Ljava/lang/Object;");
    let get_app_initializer_proto =
        dex.proto_idx(APP_INITIALIZER, vec!["Landroid/content/Context;".into()]);
    let get_app_initializer =
        dex.method_idx(APP_INITIALIZER, get_app_initializer_proto, "getInstance");
    let discover_proto = dex.proto_idx("V", vec!["Ljava/lang/Class;".into()]);
    let discover = dex.method_idx(APP_INITIALIZER, discover_proto, "discoverAndInitialize");
    let provider_type = dex.type_idx(PROVIDER);
    let mut provider_on_create = op21c(0x1c, 0, provider_type);
    provider_on_create.extend(op35c(0x6e, 1, get_context, [2, 0, 0, 0, 0]));
    provider_on_create.extend(op11x(0x0c, 1));
    provider_on_create.extend(op35c(0x71, 1, get_app_initializer, [1, 0, 0, 0, 0]));
    provider_on_create.extend(op11x(0x0c, 1));
    provider_on_create.extend(op35c(0x6e, 2, discover, [1, 0, 0, 0, 0]));
    provider_on_create.extend(op11n(0x12, 0, 1));
    provider_on_create.extend(op11x(0x0f, 0));
    let provider_on_create_code = dex.code(3, 1, 2, provider_on_create);
    dex.r#virtual(
        provider_class,
        "onCreate",
        "Z",
        vec![],
        ACC_PUBLIC,
        Some(provider_on_create_code),
    );
    let initialize_proto = dex.proto_idx(
        "V",
        vec!["Landroid/content/Context;".into(), CONFIGURATION.to_string()],
    );
    let initialize = dex.method_idx(WORK_MANAGER, initialize_proto, "initialize");
    let get_work_manager_proto =
        dex.proto_idx(WORK_MANAGER, vec!["Landroid/content/Context;".into()]);
    let get_work_manager = dex.method_idx(WORK_MANAGER, get_work_manager_proto, "getInstance");
    let configuration_type = dex.type_idx(CONFIGURATION);
    let mut create = op21c(0x22, 0, configuration_type);
    create.extend(op35c(0x71, 2, initialize, [2, 0, 1, 0, 0]));
    create.extend(op35c(0x71, 1, get_work_manager, [2, 0, 0, 0, 0]));
    create.extend(op11x(0x0c, 0));
    create.extend(op11x(0x11, 0));
    let initializer_create = dex.code(3, 2, 2, create);
    dex.r#virtual(
        initializer_class,
        "create",
        "Ljava/lang/Object;",
        vec!["Landroid/content/Context;"],
        ACC_PUBLIC,
        Some(initializer_create),
    );

    let provider_meta_data = if register_work_manager {
        vec![AxNode::new(
            "meta-data",
            vec![
                a(
                    true,
                    "name",
                    AxVal::Str(WORK_MANAGER_INITIALIZER_NAME.to_string()),
                ),
                a(true, "value", AxVal::Str("androidx.startup".to_string())),
            ],
            vec![],
        )]
    } else {
        Vec::new()
    };
    let provider = AxNode::new(
        "provider",
        vec![
            a(true, "name", AxVal::Str(PROVIDER_NAME.to_string())),
            a(
                true,
                "authorities",
                AxVal::Str("com.example.startup.androidx-startup".into()),
            ),
            a(true, "exported", AxVal::Bool(false)),
        ],
        provider_meta_data,
    );
    let mut zip = common::apkfix::ZipFix::new();
    zip.add(
        "AndroidManifest.xml",
        common::apkfix::build_manifest_axml_sdk_perms_with_providers(
            "com.example.startup",
            "LStartupActivity;",
            26,
            34,
            &[],
            vec![provider],
        ),
    );
    let classes_dex = dex.finish();
    zip.add("classes.dex", classes_dex);
    zip.add("resources.arsc", ArscFix::new().build());
    let mut engine = engine_of(&dex);
    engine.set_resources(
        rd_apk::Apk::from_bytes(zip.build()).expect("startup APK fixture parses"),
    );
    engine
}

#[test]
fn manifest_startup_provider_initializes_registered_work_manager_before_application_launch() {
    let mut engine = startup_engine(true);
    engine
        .launch_app("LStartupActivity;", "com.example.startup", Vec::new())
        .expect("launch after manifest providers initialize");

    assert_eq!(
        engine.androidx_startup_initialized(),
        [INITIALIZER],
        "only Initializer classes registered in provider metadata run"
    );
    let expected_manager = engine.fw.m8.work_manager;
    assert!(expected_manager.is_some());
    assert!(matches!(
        m8::call_m8_static(
            &mut engine,
            WORK_MANAGER,
            "getInstance",
            "(Landroid/content/Context;)Landroidx/work/WorkManager;",
            &[Value::Null],
        )
        .unwrap(),
        Some(Value::Obj(manager)) if Some(manager) == expected_manager
    ));
    assert!(matches!(
        m8::call_m8_static(
            &mut engine,
            WORK_MANAGER,
            "getInstance",
            "()Landroidx/work/WorkManager;",
            &[],
        )
        .unwrap(),
        Some(Value::Obj(manager)) if Some(manager) == expected_manager
    ));
}

#[test]
fn manifest_startup_provider_without_initializer_metadata_leaves_work_manager_uninitialized() {
    let mut engine = startup_engine(false);
    engine
        .launch_app("LStartupActivity;", "com.example.startup", Vec::new())
        .expect("launch without registered initializer");

    assert!(engine.androidx_startup_initialized().is_empty());
    assert!(engine.fw.m8.work_manager.is_none());
    assert!(matches!(
        m8::call_m8_static(
            &mut engine,
            WORK_MANAGER,
            "getInstance",
            "(Landroid/content/Context;)Landroidx/work/WorkManager;",
            &[Value::Null],
        ),
        Err(VmExit::Exception(throwable))
            if throwable.class == "Ljava/lang/IllegalStateException;"
    ));
    assert!(matches!(
        m8::call_m8_static(
            &mut engine,
            WORK_MANAGER,
            "getInstance",
            "()Landroidx/work/WorkManager;",
            &[],
        ),
        Err(VmExit::Exception(throwable))
            if throwable.class == "Ljava/lang/IllegalStateException;"
    ));
}
