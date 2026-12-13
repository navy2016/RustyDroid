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
    let get_context_proto = dex.proto_idx("Landroid/content/Context;", vec![]);
    let get_context = dex.method_idx(
        "Landroid/content/ContentProvider;",
        get_context_proto,
        "getContext",
    );
    let get_instance_proto =
        dex.proto_idx(APP_INITIALIZER, vec!["Landroid/content/Context;".into()]);
    let get_app_initializer = dex.method_idx(APP_INITIALIZER, get_instance_proto, "getInstance");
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
            vec![
                "Landroid/content/Context;".into(),
                "Ljava/lang/Class;".into(),
            ],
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

    let ty = "Landroidx/room/migration/Migration;";
    let array = engine
        .heap
        .alloc_array_zeroed(rd_vm::heap::ElemKind::Obj, 1, ty)
        .unwrap();
    for end in [2, 3, 2] {
        let fields = vec![
            ("startVersion".into(), Value::Int(1)),
            ("endVersion".into(), Value::Int(end)),
        ];
        let item = engine.heap.alloc_instance(ty.into(), fields).unwrap();
        engine.heap.array_elems_mut(array).unwrap()[0] = Value::Obj(item);
        let result = engine
            .invoke_instance(
                builder,
                "addMigrations",
                "([Landroidx/room/migration/Migration;)Landroidx/room/RoomDatabase$Builder;",
                &[Value::Obj(array)],
            )
            .unwrap();
        assert_eq!(result, Value::Obj(builder));
        let key = format!("m8_migration_1_{end}");
        assert_eq!(
            engine.heap.get_field(container, &key).unwrap(),
            Value::Obj(item)
        );
    }
    engine.heap.array_elems_mut(array).unwrap()[0] = Value::Null;
    let sig = "([Landroidx/room/migration/Migration;)V";
    assert!(matches!(
        engine.invoke_instance(container, "addMigrations", sig, &[Value::Obj(array)]),
        Err(VmExit::Exception(t)) if t.class == "Ljava/lang/NullPointerException;"
    ));
    let other = engine
        .heap
        .alloc_instance(container_class.into(), vec![])
        .unwrap();
    for (owner, end, expected) in [(container, 2, 1), (container, 3, 1), (other, 2, 0)] {
        let versions = [Value::Int(1), Value::Int(end)];
        let found = engine
            .invoke_instance(owner, "contains", "(II)Z", &versions)
            .unwrap();
        assert_eq!(found, Value::Int(expected));
    }
}

#[test]
fn room_builder_dispatch_preserves_guest_and_host_state_at_the_same_invoke_site() {
    let migration = "Landroidx/room/migration/Migration;";
    let array = "[Landroidx/room/migration/Migration;";
    let mut dex = DexBuilder::new();
    dex.class(migration, "Ljava/lang/Object;");
    let builder = dex.class(ROOM_BUILDER, "Ljava/lang/Object;");
    let probe = dex.class("LRoomProbe;", "Ljava/lang/Object;");
    dex.instance_field(builder, "registered", migration);
    let registered = dex.field_idx(ROOM_BUILDER, migration, "registered");
    let add = [
        op11n(0x12, 0, 0),
        op23x(0x46, 0, 2, 0),
        op22c(0x5b, 0, 1, registered),
        op10x(0x0e),
    ]
    .concat();
    dex.r#virtual(
        builder,
        "addMigrations",
        "V",
        vec![array],
        ACC_PUBLIC,
        Some(dex.code(3, 2, 0, add)),
    );
    let proto = dex.proto_idx("V", vec![array.into()]);
    let add = dex.method_idx(ROOM_BUILDER, proto, "addMigrations");
    let run = [op35c(0x6e, 2, add, [0, 1, 0, 0, 0]), op10x(0x0e)].concat();
    dex.direct(
        probe,
        "run",
        "V",
        vec![ROOM_BUILDER, array],
        ACC_PUBLIC | ACC_STATIC,
        Some(dex.code(2, 2, 2, run)),
    );
    let mut engine = engine_of(&dex);
    let guest = engine.new_dex_instance_pub(ROOM_BUILDER).unwrap();
    let item = engine.new_dex_instance_pub(migration).unwrap();
    for (field, version) in [("startVersion", 1), ("endVersion", 2)] {
        engine
            .heap
            .put_field(item, field, Value::Int(version))
            .unwrap();
    }
    let items = engine
        .heap
        .alloc_array_zeroed(rd_vm::heap::ElemKind::Obj, 1, array)
        .unwrap();
    engine.heap.array_elems_mut(items).unwrap()[0] = Value::Obj(item);
    let factory = format!("(Landroid/content/Context;Ljava/lang/Class;){ROOM_BUILDER}");
    let host = m8::call_m8_static(
        &mut engine,
        m8::ROOM,
        "inMemoryDatabaseBuilder",
        &factory,
        &[Value::Null, Value::Null],
    )
    .unwrap();
    let Some(Value::Obj(host)) = host else {
        panic!("expected a host Room builder");
    };
    let sig = format!("({ROOM_BUILDER}{array})V");
    for receiver in [guest, host] {
        let args = [Value::Obj(receiver), Value::Obj(items)];
        engine
            .invoke_static("LRoomProbe;", "run", &sig, &args)
            .unwrap();
    }
    assert_eq!(
        engine.heap.get_field(guest, "registered").unwrap(),
        Value::Obj(item)
    );
    assert!(engine.heap.get_field(guest, "m8_room_migrations").is_err());
    assert!(engine.heap.get_field(host, "registered").is_err());
    let Value::Obj(container) = engine.heap.get_field(host, "m8_room_migrations").unwrap() else {
        panic!("expected the factory builder's migration container");
    };
    let versions = [Value::Int(1), Value::Int(2)];
    let found = engine
        .invoke_instance(container, "contains", "(II)Z", &versions)
        .unwrap();
    assert_eq!(found, Value::Int(1));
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
    let discovery_code = [
        op22c(0x52, 0, 1, token),
        op21c(0x67, 0, observed),
        op10x(0x0e),
    ]
    .concat();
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
