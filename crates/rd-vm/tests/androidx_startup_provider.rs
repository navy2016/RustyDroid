#[macro_use]
mod common;

use common::apkfix::{a, ArscFix, AxNode, AxVal};
use common::*;
use rd_vm::androidx::APP_INITIALIZER;
use rd_vm::err::VmExit;
use rd_vm::m8::{self, ROOM_BUILDER, WORK_MANAGER};
use rd_vm::{Engine, Value};

const PROVIDER: &str = "Landroidx/startup/InitializationProvider;";
const INITIALIZER: &str = "Landroidx/work/WorkManagerInitializer;";
const CONFIGURATION: &str = "Landroidx/work/Configuration;";
const WORK_MANAGER_INITIALIZER_NAME: &str = "androidx.work.WorkManagerInitializer";
const PROVIDER_NAME: &str = "androidx.startup.InitializationProvider";

fn startup_engine(register_work_manager: bool, bundle_metadata: bool) -> Engine {
    let mut dex = DexBuilder::new();
    let provider_class = dex.class(PROVIDER, "Landroid/content/ContentProvider;");
    let initializer_class = dex.class(INITIALIZER, "Ljava/lang/Object;");
    dex.class(CONFIGURATION, "Ljava/lang/Object;");
    dex.class("LStartupActivity;", "Landroid/app/Activity;");
    let application_class = dex.class("LStartupApplication;", "Landroid/app/Application;");
    let app_initializer_class = dex.class(APP_INITIALIZER, "Ljava/lang/Object;");
    let app_initializer_constructor_proto = dex.proto_idx("V", vec![]);
    let app_initializer_constructor =
        dex.method_idx(APP_INITIALIZER, app_initializer_constructor_proto, "<init>");
    let app_initializer_type = dex.type_idx(APP_INITIALIZER);
    let mut get_instance = op21c(0x22, 0, app_initializer_type);
    get_instance.extend(op35c(0x70, 1, app_initializer_constructor, [0, 0, 0, 0, 0]));
    get_instance.extend(op11x(0x11, 0));
    let get_instance_code = dex.code(2, 1, 1, get_instance);
    dex.direct(
        app_initializer_class,
        "getInstance",
        APP_INITIALIZER,
        vec!["Landroid/content/Context;"],
        ACC_PUBLIC | ACC_STATIC,
        Some(get_instance_code),
    );
    let constructor_code = dex.code(1, 1, 0, op10x(0x0e));
    dex.direct(
        app_initializer_class,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(constructor_code),
    );
    let get_context_proto = dex.proto_idx("Landroid/content/Context;", vec![]);
    let get_context = dex.method_idx(
        "Landroid/content/ContentProvider;",
        get_context_proto,
        "getContext",
    );
    let discovery_parameter = if bundle_metadata {
        "Landroid/os/Bundle;"
    } else {
        "Ljava/lang/Class;"
    };
    let discover_proto = dex.proto_idx("V", vec![discovery_parameter.into()]);
    let discover = dex.method_idx(APP_INITIALIZER, discover_proto, "discoverAndInitialize");
    let provider_type = dex.type_idx(PROVIDER);
    let mut provider_on_create = op35c(0x6e, 1, get_context, [6, 0, 0, 0, 0]);
    provider_on_create.extend(op11x(0x0c, 1));
    provider_on_create.extend(op35c(0x71, 1, get_app_initializer, [1, 0, 0, 0, 0]));
    provider_on_create.extend(op11x(0x0c, 0));
    provider_on_create.extend(op21c(0x1c, 2, provider_type));
    if bundle_metadata {
        let component_type = dex.type_idx("Landroid/content/ComponentName;");
        let component_proto = dex.proto_idx(
            "V",
            vec!["Landroid/content/Context;".into(), "Ljava/lang/Class;".into()],
        );
        let component_init =
            dex.method_idx("Landroid/content/ComponentName;", component_proto, "<init>");
        let package_manager_proto = dex.proto_idx("Landroid/content/pm/PackageManager;", vec![]);
        let package_manager = dex.method_idx(
            "Landroid/content/Context;",
            package_manager_proto,
            "getPackageManager",
        );
        let provider_info_proto = dex.proto_idx(
            "Landroid/content/pm/ProviderInfo;",
            vec!["Landroid/content/ComponentName;".into(), "I".into()],
        );
        let provider_info = dex.method_idx(
            "Landroid/content/pm/PackageManager;",
            provider_info_proto,
            "getProviderInfo",
        );
        let metadata = dex.field_idx(
            "Landroid/content/pm/PackageItemInfo;",
            "Landroid/os/Bundle;",
            "metaData",
        );
        provider_on_create.extend(op21c(0x22, 3, component_type));
        provider_on_create.extend(op35c(0x70, 3, component_init, [3, 1, 2, 0, 0]));
        provider_on_create.extend(op35c(0x6e, 1, package_manager, [1, 0, 0, 0, 0]));
        provider_on_create.extend(op11x(0x0c, 4));
        provider_on_create.extend(op21s(0x13, 5, 128));
        provider_on_create.extend(op35c(0x6e, 3, provider_info, [4, 3, 5, 0, 0]));
        provider_on_create.extend(op11x(0x0c, 4));
        provider_on_create.extend(op22c(0x54, 2, 4, metadata));
    }
    provider_on_create.extend(op35c(0x6e, 2, discover, [0, 2, 0, 0, 0]));
    provider_on_create.extend(op11n(0x12, 0, 1));
    provider_on_create.extend(op11x(0x0f, 0));
    let provider_on_create_code = dex.code(7, 1, 3, provider_on_create);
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
        vec![
            "Landroid/content/Context;".into(),
            CONFIGURATION.to_string(),
        ],
    );
    let initialize = dex.method_idx(WORK_MANAGER, initialize_proto, "initialize");
    let get_work_manager_proto =
        dex.proto_idx(WORK_MANAGER, vec!["Landroid/content/Context;".into()]);
    let get_work_manager = dex.method_idx(WORK_MANAGER, get_work_manager_proto, "getInstance");
    let configuration_type = dex.type_idx(CONFIGURATION);
    let mut create = op21c(0x22, 0, configuration_type);
    create.extend(op35c(0x71, 2, initialize, [2, 0, 0, 0, 0]));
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
    let application_manager = dex.field_idx("LStartupApplication;", WORK_MANAGER, "manager");
    dex.static_field(application_class, "manager", WORK_MANAGER, SVal::Int(0));
    let mut application_on_create = op35c(0x71, 1, get_work_manager, [1, 0, 0, 0, 0]);
    application_on_create.extend(op11x(0x0c, 0));
    application_on_create.extend(op21c(0x69, 0, application_manager));
    application_on_create.extend(op10x(0x0e));
    let application_on_create = dex.code(2, 1, 1, application_on_create);
    if register_work_manager {
        dex.r#virtual(
            application_class,
            "onCreate",
            "V",
            vec![],
            ACC_PUBLIC,
            Some(application_on_create),
        );
    }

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
    engine.set_application_class("LStartupApplication;".to_string());
    engine.set_resources(rd_apk::Apk::from_bytes(zip.build()).expect("startup APK fixture parses"));
    engine
}

#[test]
fn manifest_startup_provider_initializes_registered_work_manager_before_application_launch() {
    for bundle_metadata in [false, true] {
        let mut engine = startup_engine(true, bundle_metadata);
        engine
            .launch_app("LStartupActivity;", "com.example.startup", Vec::new())
            .expect("launch after manifest providers initialize");

        assert_eq!(
            engine.androidx_startup_initialized(),
            [INITIALIZER],
            "only Initializer classes registered in provider metadata run"
        );
        let expected_manager = engine.fw.m8.work_manager.expect("initialized WorkManager");
        assert_eq!(
            engine
                .statics
                .get(&("LStartupApplication;".into(), "manager".into())),
            Some(&Value::Obj(expected_manager)),
            "Application.onCreate observes the initialized singleton"
        );
        for (sig, args) in [
            ("()Landroidx/work/WorkManager;", Vec::new()),
            (
                "(Landroid/content/Context;)Landroidx/work/WorkManager;",
                vec![Value::Null],
            ),
        ] {
            assert!(matches!(
                m8::call_m8_static(&mut engine, WORK_MANAGER, "getInstance", sig, &args).unwrap(),
                Some(Value::Obj(manager)) if manager == expected_manager
            ));
        }
        let provider = engine.new_dex_instance_pub(PROVIDER).unwrap();
        engine
            .invoke_instance(provider, "onCreate", "()Z", &[])
            .unwrap();
        assert_eq!(engine.fw.m8.work_manager, Some(expected_manager));
        assert_eq!(engine.androidx_startup_initialized(), [INITIALIZER]);
    }
}

#[test]
fn room_migration_container_uses_host_path_when_room_dex_is_absent() {
    let container_class = "Landroidx/room/RoomDatabase$MigrationContainer;";
    let mut engine = Engine::new(Vec::new(), rd_vm::VmConfig::default());
    let builder = engine
        .heap
        .alloc_instance(ROOM_BUILDER.to_string(), Vec::new())
        .unwrap();
    let migrations = Value::Obj(
        engine
            .heap
            .alloc_array(
                rd_vm::heap::ElemKind::Obj,
                0,
                "[Landroidx/room/migration/Migration;",
            )
            .unwrap(),
    );
    rd_vm::m8::call_m8_instance(
        &mut engine,
        ROOM_BUILDER,
        "addMigrations",
        "([Landroidx/room/migration/Migration;)V",
        builder,
        &[migrations],
    )
    .unwrap();
    let Value::Obj(container) = engine
        .heap
        .get_field(builder, "m8_room_migrations")
        .unwrap()
    else {
        panic!("Room migration container was not created");
    };
    assert_eq!(engine.heap.class_of(container).unwrap(), container_class);
    assert!(engine.cp.find_class(container_class).is_none());
}

#[test]
fn bundled_room_migration_container_constructor_and_add_migrations_use_dex() {
    let container_class = "Landroidx/room/RoomDatabase$MigrationContainer;";
    let mut dex = DexBuilder::new();
    let container_class_idx = dex.class(container_class, "Ljava/lang/Object;");
    dex.instance_field(container_class_idx, "initialized", "I");
    dex.instance_field(container_class_idx, "added", "I");
    let initialized = dex.field_idx(container_class, "I", "initialized");
    let added = dex.field_idx(container_class, "I", "added");
    let constructor_proto = dex.proto_idx("V", vec![]);
    let constructor = dex.method_idx(container_class, constructor_proto, "<init>");
    let mut constructor_units = op11n(0x12, 0, 7);
    constructor_units.extend(op22c(0x59, 0, 1, initialized));
    constructor_units.extend(op10x(0x0e));
    let constructor_code = dex.code(2, 1, 0, constructor_units);
    dex.direct(
        container_class_idx,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(constructor_code),
    );
    let add_proto = dex.proto_idx(
        "V",
        vec!["[Landroidx/room/migration/Migration;".into()],
    );
    let add_migrations = dex.method_idx(container_class, add_proto, "addMigrations");
    let mut add_units = op21s(0x13, 0, 11);
    add_units.extend(op22c(0x59, 0, 1, added));
    add_units.extend(op10x(0x0e));
    let add_code = dex.code(3, 2, 0, add_units);
    dex.r#virtual(
        container_class_idx,
        "addMigrations",
        "V",
        vec!["[Landroidx/room/migration/Migration;"],
        ACC_PUBLIC,
        Some(add_code),
    );
    let mut engine = engine_of(&dex);
    let container = engine.new_dex_instance_pub(container_class).unwrap();
    assert_eq!(
        engine.heap.get_field(container, "initialized").unwrap(),
        Value::Int(7)
    );
    let migrations = Value::Obj(
        engine
            .heap
            .alloc_array(
                rd_vm::heap::ElemKind::Obj,
                0,
                "[Landroidx/room/migration/Migration;",
            )
            .unwrap(),
    );
    engine
        .invoke_instance(
            container,
            "addMigrations",
            "([Landroidx/room/migration/Migration;)V",
            &[migrations],
        )
        .unwrap();
    assert_eq!(
        engine.heap.get_field(container, "added").unwrap(),
        Value::Int(11)
    );
}

#[test]
fn bundled_app_initializer_executes_its_dex_constructor_and_discovery() {
    let mut dex = DexBuilder::new();
    let library = dex.class(APP_INITIALIZER, "Ljava/lang/Object;");
    let probe = dex.class("LStartupProbe;", "Ljava/lang/Object;");
    dex.instance_field(library, "token", "I");
    dex.static_field(library, "observed", "I", SVal::Int(0));
    let token = dex.field_idx(APP_INITIALIZER, "I", "token");
    let observed = dex.field_idx(APP_INITIALIZER, "I", "observed");
    let constructor_proto = dex.proto_idx("V", vec![]);
    let constructor = dex.method_idx(APP_INITIALIZER, constructor_proto, "<init>");
    let constructor_code = [op11n(0x12, 0, 7), op22c(0x59, 0, 1, token), op10x(0x0e)].concat();
    let constructor_code = dex.code(2, 1, 0, constructor_code);
    dex.direct(
        library,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(constructor_code),
    );
    let initializer_type = dex.type_idx(APP_INITIALIZER);
    let get_instance_proto =
        dex.proto_idx(APP_INITIALIZER, vec!["Landroid/content/Context;".into()]);
    let get_instance = dex.method_idx(APP_INITIALIZER, get_instance_proto, "getInstance");
    let get_instance_code = [
        op21c(0x22, 0, initializer_type),
        op35c(0x70, 1, constructor, [0, 0, 0, 0, 0]),
        op11x(0x11, 0),
    ]
    .concat();
    let get_instance_code = dex.code(2, 1, 1, get_instance_code);
    dex.direct(
        library,
        "getInstance",
        APP_INITIALIZER,
        vec!["Landroid/content/Context;"],
        ACC_PUBLIC | ACC_STATIC,
        Some(get_instance_code),
    );
    let discover_proto = dex.proto_idx("V", vec!["Landroid/os/Bundle;".into()]);
    let discover = dex.method_idx(APP_INITIALIZER, discover_proto, "discoverAndInitialize");
    let discovery_code = [op22c(0x52, 0, 1, token), op21c(0x67, 0, observed), op10x(0x0e)].concat();
    let discovery_code = dex.code(3, 2, 0, discovery_code);
    dex.r#virtual(
        library,
        "discoverAndInitialize",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(discovery_code),
    );
    let run = [
        op11n(0x12, 0, 0),
        op35c(0x71, 1, get_instance, [0, 0, 0, 0, 0]),
        op11x(0x0c, 0),
        op11n(0x12, 1, 0),
        op35c(0x6e, 2, discover, [0, 1, 0, 0, 0]),
        op10x(0x0e),
    ]
    .concat();
    let run = dex.code(2, 0, 2, run);
    dex.direct(
        probe,
        "run",
        "V",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(run),
    );
    let mut engine = engine_of(&dex);
    engine
        .invoke_static("LStartupProbe;", "run", "()V", &[])
        .unwrap();
    assert_eq!(
        engine
            .statics
            .get(&(APP_INITIALIZER.into(), "observed".into())),
        Some(&Value::Int(7))
    );
    assert!(engine.fw.androidx.app_initializer.is_none());
    assert!(engine.androidx_startup_initialized().is_empty());
}

#[test]
fn manifest_startup_provider_without_initializer_metadata_leaves_work_manager_uninitialized() {
    for bundle_metadata in [false, true] {
        let mut engine = startup_engine(false, bundle_metadata);
        engine
            .launch_app("LStartupActivity;", "com.example.startup", Vec::new())
            .expect("launch without registered initializer");

        assert!(engine.androidx_startup_initialized().is_empty());
        assert!(engine.fw.m8.work_manager.is_none());
        for (sig, args) in [
            ("()Landroidx/work/WorkManager;", Vec::new()),
            (
                "(Landroid/content/Context;)Landroidx/work/WorkManager;",
                vec![Value::Null],
            ),
        ] {
            assert!(matches!(
                m8::call_m8_static(&mut engine, WORK_MANAGER, "getInstance", sig, &args),
                Err(VmExit::Exception(throwable))
                    if throwable.class == "Ljava/lang/IllegalStateException;"
            ));
        }
    }
}
