//! M3.2 — LayoutInflater headless: layout AXML real do APK → árvore de views
//! host (`rd-vm::framework`).
//!
//! Pipeline (setContentView(I)):
//! 1. `resources.arsc` resolve o resid → `@layout/<key>` (`Arsc::resolve_name`);
//! 2. o ZIP do APK entrega `res/layout/<key>.xml` (fallback: qualquer
//!    `res/layout*/<key>.xml` para configs — land/night — primeira em ordem);
//! 3. `rd_apk::axml::parse` decodifica o XML binário (attrs já tipados);
//! 4. cada elemento vira uma view host: `alloc_instance` + `attach_host_state`
//!    (hierarquia Android é BUILTIN no classpath — APKs reais não definem
//!    android.* no DEX) + attrs aplicados + `add_child` recursivo.
//!
//! Semântica de attrs do modelo headless (M3 — o render pixel foi o M4 ✅):
//! - `id` → resid numérico do view (findViewById e o dump do agente usam);
//! - `text` → string crua OU `@string/x` resolvida no arsc (fallback nome);
//! - `orientation`/`visibility`/`enabled` → estado host direto;
//! - `onClick` → nome de método resolvido na ACTIVITY corrente no toque;
//! - `layout_height` de FOLHA com dimensão → px (DENSITY 2.0 = viewport 360dp);
//!   match_parent/wrap_content e `layout_width` mantêm o default do modelo
//!   (largura = container, altura de leaf = touch target);
//! - `layout_weight` de filhos do LinearLayout é armazenado no LayoutParams
//!   para a distribuição de espaço na medição; attrs não modelados (textSize,
//!   padding, gravity, background/…) são IGNORADOS com log sob `RD_FW_DEBUG`.

use crate::engine::Engine;
use crate::err::VmExit;
use crate::framework;
use crate::heap::ObjRef;
use crate::value::Value;

use rd_apk::arsc::ResolvedValue;
use rd_apk::axml::{AttrValue, ComplexUnit, XmlAttribute, XmlElement};

/// Anti-overflow coordinate ceiling inside scrollable containers (#263):
/// permits multi-screen scrollable content (e.g. 1000dp = 2000px inside
/// `ScrollView` / `HorizontalScrollView` / `RecyclerView`) while still blocking
/// `i32::MAX`-scale coordinate wrap in layout and hit-testing.
const MAX_LAYOUT_DIM_PX: i32 = 65_536;

#[derive(Clone, Copy)]
struct AxisCaps {
    w: i32,
    h: i32,
}

impl AxisCaps {
    /// Active display (portrait 720x1440 by default; landscape swaps the axes).
    fn viewport(vm: &Engine) -> Self {
        let (w, h) = vm.viewport_px();
        Self { w, h }
    }
}

fn caps_for_desc(vm: &Engine, desc: &str, mut caps: AxisCaps) -> AxisCaps {
    let v_scroll = [
        "Landroid/widget/ScrollView;",
        "Landroidx/core/widget/NestedScrollView;",
        "Landroidx/recyclerview/widget/RecyclerView;",
        "Landroid/widget/AbsListView;",
        "Landroidx/viewpager2/widget/ViewPager2;",
        "Landroidx/coordinatorlayout/widget/CoordinatorLayout;",
    ];
    let h_scroll = [
        "Landroid/widget/HorizontalScrollView;",
        "Landroidx/recyclerview/widget/RecyclerView;",
        "Landroidx/viewpager/widget/ViewPager;",
        "Landroidx/viewpager2/widget/ViewPager2;",
        "Lcom/google/android/material/tabs/TabLayout;",
    ];
    if v_scroll.iter().any(|t| vm.cp.is_subtype(desc, t)) {
        caps.h = caps.h.max(MAX_LAYOUT_DIM_PX);
    }
    if h_scroll.iter().any(|t| vm.cp.is_subtype(desc, t)) {
        caps.w = caps.w.max(MAX_LAYOUT_DIM_PX);
    }
    caps
}

fn caps_for_parent_obj(vm: &Engine, parent: ObjRef) -> AxisCaps {
    let mut caps = AxisCaps::viewport(vm);
    if let Ok(cls) = vm.heap.class_of(parent) {
        caps = caps_for_desc(vm, cls, caps);
    }
    caps
}

/// Infla `layout_resid` (R.layout.x) do APK injetado e devolve a raiz da
/// árvore de views host. Quem anexa na window é o chamador (dispatch de
/// `Activity.setContentView(I)` → `framework::set_content_view`). O contexto
/// de `android:onClick` é a ACTIVITY corrente, resolvida no toque.
pub fn inflate_resource(vm: &mut Engine, layout_resid: u32) -> Result<ObjRef, VmExit> {
    let context = vm.fw.current_activity;
    let doc = load_layout_document(vm, layout_resid)?;
    let mut count = 0usize;
    inflate_element_depth(
        vm,
        &doc.root,
        0,
        &mut count,
        context,
        AxisCaps::viewport(vm),
    )
}

/// Equivalente host de `LayoutInflater.inflate(resource, root, attachToRoot)`.
/// Um root `<merge>` só é válido quando há ViewGroup e attachToRoot=true;
/// nesse caso seus filhos são adicionados diretamente ao root.
pub fn inflate_resource_into(
    vm: &mut Engine,
    layout_resid: u32,
    root: Option<ObjRef>,
    attach_to_root: bool,
) -> Result<ObjRef, VmExit> {
    let context = vm.fw.current_activity;
    inflate_resource_into_with_context(vm, layout_resid, root, attach_to_root, context)
}

pub(crate) fn inflate_resource_into_with_context(
    vm: &mut Engine,
    layout_resid: u32,
    root: Option<ObjRef>,
    attach_to_root: bool,
    context: Option<ObjRef>,
) -> Result<ObjRef, VmExit> {
    let doc = load_layout_document(vm, layout_resid)?;
    let initial_caps = root.map_or(AxisCaps::viewport(vm), |p| caps_for_parent_obj(vm, p));
    let mut count = 0usize;
    if doc.root.name == "merge" {
        let Some(root) = root.filter(|_| attach_to_root) else {
            return Err(inflate_error(
                "<merge> exige um ViewGroup root e attachToRoot=true",
            ));
        };
        count += 1;
        inflate_children(
            vm,
            root,
            &doc.root.children,
            1,
            &mut count,
            context,
            initial_caps,
        )?;
        return Ok(root);
    }

    let view = inflate_element_depth(vm, &doc.root, 0, &mut count, context, initial_caps)?;
    if let Some(parent) = root {
        assign_layout_params(vm, parent, view, &[&doc.root], initial_caps)?;
    }
    if let Some(root) = root.filter(|_| attach_to_root) {
        framework::attach_child(vm, root, view)?;
        Ok(root)
    } else {
        Ok(view)
    }
}

fn layout_param_attr<'a>(elements: &[&'a XmlElement], name: &str) -> Option<&'a XmlAttribute> {
    elements.iter().find_map(|element| {
        element
            .attrs
            .iter()
            .find(|attr| attr.is_android() && attr.name == name)
    })
}

fn layout_param_size(
    vm: &Engine,
    elements: &[&XmlElement],
    name: &str,
    cap: i32,
    default: i32,
) -> Result<i32, VmExit> {
    let Some(attr) = layout_param_attr(elements, name) else {
        return Ok(default);
    };
    match &attr.value {
        AttrValue::Int(value) if *value < 0 => Ok(*value), // MATCH_PARENT/WRAP_CONTENT
        AttrValue::Reference(resid) => ref_dimension_px(vm, name, *resid, cap),
        AttrValue::Int(value) if *value <= cap => Ok(*value),
        AttrValue::Int(value) => Err(inflate_error(format!(
            "android:{name}={value}px excede o limite de {cap}px"
        ))),
        _ => Ok(dimension_px(attr, cap, name)?.unwrap_or(default)),
    }
}

fn layout_param_weight(elements: &[&XmlElement]) -> Result<f32, VmExit> {
    let Some(attr) = layout_param_attr(elements, "layout_weight") else {
        return Ok(0.0);
    };
    let weight = match &attr.value {
        AttrValue::Float(value) => *value,
        AttrValue::Int(value) => *value as f32,
        AttrValue::String(value) => value.parse::<f32>().map_err(|_| {
            inflate_error(format!(
                "android:layout_weight={value:?} não é um float válido"
            ))
        })?,
        _ => {
            return Err(inflate_error(format!(
                "android:layout_weight={} não é um float válido",
                attr.value.as_text()
            )))
        }
    };
    if !weight.is_finite() || weight < 0.0 {
        return Err(inflate_error(format!(
            "android:layout_weight={weight} deve ser finito e não negativo"
        )));
    }
    Ok(weight)
}

fn layout_margin(
    vm: &Engine,
    elements: &[&XmlElement],
    name: &str,
    cap: i32,
    default: i32,
) -> Result<i32, VmExit> {
    let Some(attr) = layout_param_attr(elements, name) else {
        return Ok(default);
    };
    match &attr.value {
        AttrValue::Int(value) if value.unsigned_abs() <= cap as u32 => Ok(*value),
        AttrValue::Int(value) => Err(inflate_error(format!(
            "android:{name}={value}px excede o limite de margem"
        ))),
        AttrValue::Reference(resid) => ref_dimension_px(vm, name, *resid, cap),
        _ => Ok(dimension_px(attr, cap, name)?.unwrap_or(default)),
    }
}

fn layout_params_class(vm: &Engine, parent: ObjRef) -> Result<String, VmExit> {
    let parent_class = vm.heap.class_of(parent)?;
    // Many AndroidX/custom ViewGroups define their own nested LayoutParams and
    // cast children to it from onMeasure/onLayout. Prefer that actual DEX type
    // when present; platform widget defaults below cover framework classes that
    // are modeled natively and therefore have no LayoutParams class in the APK.
    let custom = format!("{}$LayoutParams;", parent_class.trim_end_matches(';'));
    if vm.cp.find_class(&custom).is_some()
        && vm
            .cp
            .is_subtype(&custom, "Landroid/view/ViewGroup$LayoutParams;")
    {
        return Ok(custom);
    }
    Ok(if vm
        .cp
        .is_subtype(parent_class, "Landroid/widget/LinearLayout;")
    {
        "Landroid/widget/LinearLayout$LayoutParams;"
    } else if vm
        .cp
        .is_subtype(parent_class, "Landroid/widget/FrameLayout;")
    {
        "Landroid/widget/FrameLayout$LayoutParams;"
    } else if vm.cp.is_subtype(parent_class, framework::RELATIVE_LAYOUT) {
        crate::window::RELATIVE_PARAMS
    } else if vm.cp.is_subtype(
        parent_class,
        "Landroidx/coordinatorlayout/widget/CoordinatorLayout;",
    ) {
        // CoordinatorLayout casts every child LayoutParams to this DEX
        // subtype during onAttachedToWindow/resetTouchBehaviors.
        "Landroidx/coordinatorlayout/widget/CoordinatorLayout$LayoutParams;"
    } else if vm.cp.is_subtype(
        parent_class,
        "Landroidx/constraintlayout/widget/ConstraintLayout;",
    ) {
        // S7: idem — o solver/checks do ConstraintLayout fazem cast dos
        // LayoutParams dos filhos para o subtipo próprio.
        "Landroidx/constraintlayout/widget/ConstraintLayout$LayoutParams;"
    } else if vm
        .cp
        .is_subtype(parent_class, "Landroidx/drawerlayout/widget/DrawerLayout;")
    {
        "Landroidx/drawerlayout/widget/DrawerLayout$LayoutParams;"
    } else if vm
        .cp
        .is_subtype(parent_class, "Landroidx/viewpager/widget/ViewPager;")
    {
        "Landroidx/viewpager/widget/ViewPager$LayoutParams;"
    } else if vm
        .cp
        .is_subtype(parent_class, "Landroidx/recyclerview/widget/RecyclerView;")
    {
        "Landroidx/recyclerview/widget/RecyclerView$LayoutParams;"
    } else {
        "Landroid/view/ViewGroup$MarginLayoutParams;"
    }
    .to_string())
}

fn fallback_params(
    vm: &mut Engine,
    parent: ObjRef,
    metrics: LayoutMetrics,
) -> Result<ObjRef, VmExit> {
    let params_class = layout_params_class(vm, parent)?;
    let params = vm
        .heap
        .alloc_instance(params_class.clone(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    if vm.cp.find_class(&params_class).is_none() && !params_class.starts_with("Landroid/") {
        metrics.apply(vm, params)?;
        return Ok(params);
    }
    let size_ctor = vm.cp.find_own_method(&params_class, "<init>", "(II)V");
    let default_ctor = vm.cp.find_own_method(&params_class, "<init>", "()V");
    if size_ctor.is_none() && default_ctor.is_some() {
        vm.invoke_instance(params, "<init>", "()V", &[])?;
        metrics.apply(vm, params)?;
    } else {
        let args = [Value::Int(metrics.width), Value::Int(metrics.height)];
        vm.invoke_instance(params, "<init>", "(II)V", &args)?;
        metrics.apply_margins(vm, params)?;
    }
    Ok(params)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LayoutMetrics {
    width: i32,
    height: i32,
    margins: [i32; 4],
}

impl LayoutMetrics {
    pub(crate) fn apply(self, vm: &mut Engine, params: ObjRef) -> Result<(), VmExit> {
        let width = Value::Int(self.width);
        let height = Value::Int(self.height);
        crate::err::put_field_result(vm.heap.put_field(params, "width", width))?;
        crate::err::put_field_result(vm.heap.put_field(params, "height", height))?;
        self.apply_margins(vm, params)
    }

    fn apply_margins(self, vm: &mut Engine, params: ObjRef) -> Result<(), VmExit> {
        let [left, top, right, bottom] = self.margins;
        for (field, value) in [
            ("leftMargin", left),
            ("topMargin", top),
            ("rightMargin", right),
            ("bottomMargin", bottom),
        ] {
            crate::err::put_field_result(vm.heap.put_field(params, field, Value::Int(value)))?;
        }
        Ok(())
    }
}

fn generated_params(
    vm: &mut Engine,
    parent: ObjRef,
    elements: &[&XmlElement],
    metrics: LayoutMetrics,
) -> Result<Option<ObjRef>, VmExit> {
    const METHOD: &str = "generateLayoutParams";
    const PARAMS: &str = "Landroid/view/ViewGroup$LayoutParams;";
    const SIG: &str = "(Landroid/util/AttributeSet;)Landroid/view/ViewGroup$LayoutParams;";
    let class = vm.heap.class_of(parent)?;
    let Some((_, _, method)) = vm.cp.resolve_method(class, METHOD, SIG) else {
        return Ok(None);
    };
    if method.access_flags & crate::engine::ACC_ABSTRACT != 0 {
        return Ok(None);
    }
    let attrs = crate::xml_res::layout_attrs(vm, elements, metrics)?;
    let result = vm.invoke_instance(parent, METHOD, SIG, &[attrs])?;
    let Some(params) = result.as_ref()? else {
        return Err(inflate_error("generateLayoutParams returned null"));
    };
    let actual = vm.heap.class_of(params)?;
    if !vm.cp.is_subtype(actual, PARAMS) {
        let message = format!("generateLayoutParams returned {actual}");
        return Err(inflate_error(message));
    }
    Ok(Some(params))
}

fn apply_relative_rules(
    vm: &mut Engine,
    params: ObjRef,
    elements: &[&XmlElement],
) -> Result<(), VmExit> {
    if vm.heap.class_of(params)? == crate::window::RELATIVE_PARAMS {
        use crate::window::{ABOVE, ALIGN_PARENT_BOTTOM, ALIGN_PARENT_TOP, BELOW};
        for (name, verb) in [("layout_above", ABOVE), ("layout_below", BELOW)] {
            if let Some(attr) = layout_param_attr(elements, name) {
                let id = resid_of(attr).unwrap_or(0);
                crate::window::set_relative_rule(vm, params, verb, id as i32)?;
            }
        }
        let align = [
            ("layout_alignParentTop", ALIGN_PARENT_TOP),
            ("layout_alignParentBottom", ALIGN_PARENT_BOTTOM),
        ];
        for (name, verb) in align {
            if let Some(attr) = layout_param_attr(elements, name) {
                let enabled = match &attr.value {
                    AttrValue::Reference(res) => ref_bool(vm, name, *res)?,
                    value => value.as_bool().unwrap_or(false),
                };
                crate::window::set_relative_rule(vm, params, verb, -i32::from(enabled))?;
            }
        }
    }
    Ok(())
}

/// The parent supplies parameters even for inflate(..., root, false).
fn assign_layout_params(
    vm: &mut Engine,
    parent: ObjRef,
    child: ObjRef,
    elements: &[&XmlElement],
    caps: AxisCaps,
) -> Result<(), VmExit> {
    let width = layout_param_size(vm, elements, "layout_width", caps.w, -2)?;
    let height = layout_param_size(vm, elements, "layout_height", caps.h, -2)?;
    let margin_cap = caps.w.max(caps.h);
    let all = layout_margin(vm, elements, "layout_margin", margin_cap, 0)?;
    let horizontal = layout_margin(vm, elements, "layout_marginHorizontal", caps.w, all)?;
    let vertical = layout_margin(vm, elements, "layout_marginVertical", caps.h, all)?;
    let left = layout_margin(vm, elements, "layout_marginLeft", caps.w, horizontal)?;
    let right = layout_margin(vm, elements, "layout_marginRight", caps.w, horizontal)?;
    let top = layout_margin(vm, elements, "layout_marginTop", caps.h, vertical)?;
    let bottom = layout_margin(vm, elements, "layout_marginBottom", caps.h, vertical)?;
    let left = layout_margin(vm, elements, "layout_marginStart", caps.w, left)?;
    let right = layout_margin(vm, elements, "layout_marginEnd", caps.w, right)?;
    let metrics = LayoutMetrics {
        width,
        height,
        margins: [left, top, right, bottom],
    };
    let params = if let Some(params) = generated_params(vm, parent, elements, metrics)? {
        params
    } else {
        let params = fallback_params(vm, parent, metrics)?;
        apply_relative_rules(vm, params, elements)?;
        let parent_class = vm.heap.class_of(parent)?;
        if vm.cp.is_subtype(parent_class, framework::LINEARLAYOUT) {
            let weight = layout_param_weight(elements)?;
            let write = vm.heap.put_field(params, "weight", Value::Float(weight));
            crate::err::put_field_result(write)?;
        }
        params
    };
    crate::err::put_field_result(
        vm.heap
            .put_field(child, "mLayoutParams", Value::Obj(params)),
    )?;
    Ok(())
}

fn layout_resource_id(vm: &Engine, key: &str) -> Result<u32, VmExit> {
    let arsc = vm
        .resources()?
        .arsc
        .as_ref()
        .ok_or_else(|| inflate_error("APK sem resources.arsc"))?;
    let name = format!("@layout/{key}");
    for package in &arsc.packages {
        for id in package.resource_ids() {
            if package.resolve_name(id).as_deref() == Some(name.as_str()) {
                return Ok(id);
            }
        }
    }
    Err(inflate_error(format!("layout '{key}' não existe")))
}

fn load_layout_document(
    vm: &Engine,
    layout_resid: u32,
) -> Result<rd_apk::axml::AxmlDocument, VmExit> {
    let apk = vm.resources()?;
    let arsc = apk.arsc.as_ref().ok_or_else(|| {
        inflate_error("APK sem resources.arsc — LayoutInflater exige tabela de recursos")
    })?;
    let name = arsc.resolve_name(layout_resid).ok_or_else(|| {
        inflate_error(format!(
            "resid 0x{layout_resid:08x} não existe no resources.arsc"
        ))
    })?;
    let Some(key) = name.strip_prefix("@layout/") else {
        return Err(inflate_error(format!(
            "resid 0x{layout_resid:08x} não é layout (resolve para {name})"
        )));
    };
    // Compiled APKs may rename resource ZIP paths (e.g. `res/Ab.xml`) while
    // resources.arsc retains the actual path. Synthetic/legacy fixtures still
    // use the canonical-name fallback.
    let dev = vm.resource_device_config();
    let entry = layout_entry_for_resource(apk, arsc, &dev, layout_resid, key)?;
    let bytes = apk
        .container()
        .read(&entry)
        .map_err(|e| inflate_error(format!("{entry}: {e}")))?;
    rd_apk::axml::parse(&bytes).map_err(|e| inflate_error(format!("{entry}: {e}")))
}

/// Entrada ZIP do layout: caminho canônico primeiro; fallback varre configs
/// (`res/layout-land/…`, `res/layout-night/…`).
/// issue #61: a escolha NÃO é mais cega à ordem do ZIP — pontua qualificadores
/// conhecidos contra o device virtual (retrato, tema dia): qualificador que
/// CONTRADIZ o device perde; empate → ordem lexicográfica (determinística).
/// FALHA TIPADA se nenhuma existir.
fn layout_entry_for_resource(
    apk: &rd_apk::Apk,
    arsc: &rd_apk::arsc::Arsc,
    dev: &rd_apk::arsc::DeviceConfig,
    resid: u32,
    key: &str,
) -> Result<String, VmExit> {
    let mut current = resid;
    let mut seen = Vec::new();
    for _ in 0..64 {
        if seen.contains(&current) {
            break; // malformed resource alias cycle; use the legacy lookup below
        }
        seen.push(current);
        match arsc.resolve_value_for(current, dev) {
            Some(ResolvedValue::Str(path))
                if path.starts_with("res/")
                    && path.ends_with(".xml")
                    && apk.container().find(&path).is_some() =>
            {
                return Ok(path);
            }
            Some(ResolvedValue::Reference(next)) => current = next,
            _ => break,
        }
    }
    layout_entry(apk, key)
}

fn layout_entry(apk: &rd_apk::Apk, key: &str) -> Result<String, VmExit> {
    let canonical = format!("res/layout/{key}.xml");
    if apk.container().find(&canonical).is_some() {
        return Ok(canonical);
    }
    let suffix = format!("/{key}.xml");
    let mut best: Option<(u32, &str)> = None;
    for n in apk.container().names_with_prefix("res/layout") {
        // issue #46: o prefixo cru casa "res/layoutfoo/" — exigir res/layout/
        // (canonical já tratado acima) ou res/layout-<config>/
        if !n["res/layout".len()..].starts_with('-') {
            continue;
        }
        if !n.ends_with(&suffix) {
            continue;
        }
        let score = config_dir_score(n);
        let better = match best {
            None => true,
            Some((bs, bn)) => score < bs || (score == bs && n < bn),
        };
        if better {
            best = Some((score, n));
        }
    }
    match best {
        Some((_, n)) => Ok(n.to_string()),
        None => Err(crate::err::with_suggestion(
            crate::err::vm_error(
                "INFLATE",
                format!("layout '{key}' não encontrado no APK (sem res/layout/{key}.xml)"),
            ),
            "confira se o resid é R.layout.* deste APK",
        )
        .into()),
    }
}

/// issue #61: penalidade de um diretório `res/layout-<cfg>/` contra o device
/// virtual (retrato, tema dia, locale/densidade neutros no modelo headless).
/// Qualificadores conhecidos que contradizem o device perdem; desconhecidos
/// são neutros (o arquivo exato continua determinístico pelo desempate).
fn config_dir_score(name: &str) -> u32 {
    let mut s = 0u32;
    if name.contains("-land") {
        s += 4; // device é retrato
    }
    if name.contains("-night") {
        s += 4; // device é tema dia
    }
    s
}

/// issue #40: cap de profundidade da inflação — AXML hostil aninhado (a
/// profundidade é controlada pelo atacante) não pode esgotar a stack Rust e
/// abortar o processo. O caminho host é recursivo e os frames Rust, sobretudo
/// em builds debug, são muito maiores que os frames Dalvik; 128 níveis deixam
/// margem em stacks de worker/teste de 2 MiB e retornam erro INFLATE tipado.
const MAX_INFLATE_DEPTH: usize = 128;

/// issue #45: cap de CONTAGEM de views — proteção de CPU/memória adicional
/// (layout O(N) pós-inflação; 10k views ≈ apps reais; acima disso é hostil).
const MAX_INFLATE_VIEWS: usize = 10_000;

fn inflate_element_depth(
    vm: &mut Engine,
    el: &XmlElement,
    depth: usize,
    count: &mut usize,
    context: Option<ObjRef>,
    caps: AxisCaps,
) -> Result<ObjRef, VmExit> {
    if depth > MAX_INFLATE_DEPTH {
        return Err(inflate_error(format!(
            "AXML aninhado além de {MAX_INFLATE_DEPTH} níveis — estrutura hostil (cap do LayoutInflater)"
        )));
    }
    *count += 1;
    if *count > MAX_INFLATE_VIEWS {
        return Err(inflate_error(format!(
            "árvore de views excede {MAX_INFLATE_VIEWS} views — estrutura hostil (cap do LayoutInflater)"
        )));
    }
    let desc = view_desc_of(&el.name)?;
    if !vm.cp.is_subtype(&desc, framework::VIEW) {
        return Err(inflate_error(format!(
            "{}: classe {desc} não resolve para android.view.View na hierarquia DEX/plataforma",
            el.name
        )));
    }
    let r = vm
        .heap
        .alloc_instance(desc.clone(), Vec::new())
        .map_err(|e| {
            VmExit::Exception(crate::err::Throwable::new(
                "Ljava/lang/OutOfMemoryError;",
                format!(
                    "inflação de {desc}: {} bytes excedem o heap de {} bytes",
                    e.requested, e.budget
                ),
            ))
        })?;
    vm.attach_host_state(&desc, r)?;
    if desc == VIEW_STUB {
        // ViewStub começa GONE (como no Android); o XML pode sobrescrever.
        if let Some(framework::HostObj::View { vis, .. }) = vm.fw.objects.get_mut(&r) {
            *vis = framework::Vis::Gone;
        }
    }
    construct_inflated_view(vm, &desc, r, context)?;
    apply_attrs(vm, r, el, caps, context)?;
    if vm.cp.is_subtype(
        &desc,
        "Lcom/google/android/material/navigation/NavigationView;",
    ) {
        if let Some(attr) = el.attrs.iter().find(|attr| {
            !attr.is_android()
                && attr.name == "headerLayout"
                && attr.ns.as_deref().is_some_and(|namespace| {
                    namespace == "http://schemas.android.com/apk/res-auto"
                        || namespace.starts_with("http://schemas.android.com/apk/res/")
                })
        }) {
            let layout_resid = match &attr.value {
                AttrValue::Reference(resid) => *resid,
                _ => {
                    let key = attr
                        .raw
                        .as_deref()
                        .and_then(|raw| raw.strip_prefix("@layout/"))
                        .ok_or_else(|| {
                            inflate_error("NavigationView app:headerLayout sem valor")
                        })?;
                    layout_resource_id(vm, key)?
                }
            };
            let presenter = match vm.heap.get_field(r, "presenter") {
                Ok(Value::Obj(presenter)) => presenter,
                Ok(Value::Null) | Err(_) => {
                    let presenter = vm.heap.alloc_instance(
                        "Lcom/google/android/material/internal/NavigationMenuPresenter;".into(),
                        Vec::new(),
                    )?;
                    crate::err::put_field_result(vm.heap.put_field(
                        r,
                        "presenter",
                        Value::Obj(presenter),
                    ))?;
                    presenter
                }
                Ok(_) => return Err(inflate_error("NavigationView presenter is invalid")),
            };
            let header_layout = match vm.heap.get_field(presenter, "headerLayout") {
                Ok(Value::Obj(header_layout)) => header_layout,
                Ok(Value::Null) | Err(_) => {
                    let header_layout = vm
                        .heap
                        .alloc_instance("Landroid/widget/LinearLayout;".into(), Vec::new())?;
                    vm.attach_host_state("Landroid/widget/LinearLayout;", header_layout)?;
                    crate::err::put_field_result(vm.heap.put_field(
                        presenter,
                        "headerLayout",
                        Value::Obj(header_layout),
                    ))?;
                    header_layout
                }
                Ok(_) => {
                    return Err(inflate_error(
                        "NavigationView presenter headerLayout is invalid",
                    ));
                }
            };
            if matches!(
                vm.fw.get(header_layout),
                Some(framework::HostObj::View { parent: None, .. })
            ) {
                framework::attach_child(vm, r, header_layout)?;
            }
            let document = load_layout_document(vm, layout_resid)?;
            let header_caps = caps_for_parent_obj(vm, header_layout);
            let header =
                inflate_element_depth(vm, &document.root, depth + 1, count, context, header_caps)?;
            assign_layout_params(vm, header_layout, header, &[&document.root], header_caps)?;
            framework::attach_child(vm, header_layout, header)?;
        }
    }
    let child_caps = caps_for_desc(vm, &desc, caps);
    // issue #45: attach SEM re-layout — o setContentView leita a raiz
    // UMA vez (O(N)); re-layout por filho era O(N²). `<include>` é expandido
    // aqui porque pode carregar outro layout ou um root `<merge>`.
    inflate_children(vm, r, &el.children, depth + 1, count, context, child_caps)?;
    Ok(r)
}

/// DEX custom Views need their Android constructor to initialize host-visible
/// and library state (for example AppCompat's decor-padding Rect). Constructors
/// receive the selected Context and a non-null empty AttributeSet (Kotlin
/// views with `attrs: AttributeSet` reject null; AXML-backed adapter is
/// available for real XML inflation via XmlResourceParser).
fn construct_inflated_view(
    vm: &mut Engine,
    desc: &str,
    view: ObjRef,
    context: Option<ObjRef>,
) -> Result<(), VmExit> {
    if desc.starts_with("Landroid/") {
        return Ok(()); // platform Views are initialized by host state
    }
    let Some((dex_idx, class_def)) = vm.cp.find_class(desc) else {
        return Ok(()); // no DEX constructor to invoke
    };
    let class_identity = (dex_idx, class_def.class_idx);
    let Some(context) = context else {
        return Err(inflate_error(format!(
            "View {desc} requires a LayoutInflater Context for its DEX constructor"
        )));
    };
    // AttributeSet vazio não-nulo (Kotlin null-checks rejeitam null)
    let attrs = vm
        .heap
        .alloc_instance("Landroid/util/AttributeSet;".to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.fw
        .objects
        .insert(attrs, crate::framework::HostObj::EmptyAttributeSet);
    let candidates = [
        (
            "(Landroid/content/Context;Landroid/util/AttributeSet;I)V",
            vec![Value::Obj(context), Value::Obj(attrs), Value::Int(0)],
        ),
        (
            "(Landroid/content/Context;Landroid/util/AttributeSet;)V",
            vec![Value::Obj(context), Value::Obj(attrs)],
        ),
        ("(Landroid/content/Context;)V", vec![Value::Obj(context)]),
        ("()V", Vec::new()),
    ];
    for (sig, args) in candidates {
        let declared = vm
            .cp
            .resolve_method(desc, "<init>", sig)
            .is_some_and(|(owner_dex, owner, _)| (owner_dex, owner.class_idx) == class_identity);
        if declared {
            vm.invoke_instance(view, "<init>", sig, &args)?;
            return Ok(());
        }
    }
    Err(inflate_error(format!(
        "View {desc} has no supported DEX constructor (Context, AttributeSet[, defStyleAttr])"
    )))
}

fn inflate_children(
    vm: &mut Engine,
    parent: ObjRef,
    children: &[XmlElement],
    depth: usize,
    count: &mut usize,
    context: Option<ObjRef>,
    caps: AxisCaps,
) -> Result<(), VmExit> {
    for child in children {
        if child.name == "include" {
            if depth > MAX_INFLATE_DEPTH {
                return Err(inflate_error(format!(
                    "AXML aninhado além de {MAX_INFLATE_DEPTH} níveis — estrutura hostil (cap do LayoutInflater)"
                )));
            }
            *count += 1;
            if *count > MAX_INFLATE_VIEWS {
                return Err(inflate_error(format!(
                    "árvore de views excede {MAX_INFLATE_VIEWS} views — estrutura hostil (cap do LayoutInflater)"
                )));
            }
            let layout = child
                .attr("layout")
                .and_then(resid_of)
                .ok_or_else(|| inflate_error("<include> sem android:layout resource"))?;
            let included = load_layout_document(vm, layout)?;
            if included.root.name == "merge" {
                inflate_children(
                    vm,
                    parent,
                    &included.root.children,
                    depth + 1,
                    count,
                    context,
                    caps,
                )?;
            } else {
                let view =
                    inflate_element_depth(vm, &included.root, depth + 1, count, context, caps)?;
                // Os atributos android:* do include sobrescrevem atributos
                // correspondentes da view raiz incluída (notavelmente id).
                apply_attrs(vm, view, child, caps, context)?;
                assign_layout_params(vm, parent, view, &[child, &included.root], caps)?;
                framework::attach_child(vm, parent, view)?;
            }
        } else {
            let view = inflate_element_depth(vm, child, depth, count, context, caps)?;
            assign_layout_params(vm, parent, view, &[child], caps)?;
            framework::attach_child(vm, parent, view)?;
        }
    }
    Ok(())
}

/// Nome de elemento AXML → descritor de classe host.
/// Shorthand do Android (`<LinearLayout>`) OU caminho completo
/// (`<android.widget.LinearLayout>`).
/// `android.view.ViewStub`: placeholder que infla um layout sob demanda.
pub(crate) const VIEW_STUB: &str = "Landroid/view/ViewStub;";

fn view_desc_of(name: &str) -> Result<String, VmExit> {
    let known = match name {
        "View" => framework::VIEW,
        "TextView" => framework::TEXTVIEW,
        "CheckedTextView" => "Landroid/widget/CheckedTextView;",
        "ImageView" => "Landroid/widget/ImageView;",
        "ImageButton" => framework::IMAGE_BUTTON,
        "EditText" => "Landroid/widget/EditText;",
        "Button" => framework::BUTTON,
        "CheckBox" => "Landroid/widget/CheckBox;",
        "LinearLayout" => framework::LINEARLAYOUT,
        "androidx.recyclerview.widget.RecyclerView" => crate::m8::RECYCLER,
        "RecyclerView" => crate::m8::RECYCLER,
        "FrameLayout" => framework::FRAMELAYOUT,
        "RelativeLayout" => framework::RELATIVE_LAYOUT,
        "ViewStub" => VIEW_STUB,
        "Space" => "Landroid/widget/Space;",
        "Chronometer" => "Landroid/widget/Chronometer;",
        "ProgressBar" => framework::PROGRESS_BAR,
        "SeekBar" => framework::SEEK_BAR,
        "Spinner" => crate::android_spinner::SPINNER,
        "RadioButton" => "Landroid/widget/RadioButton;",
        "RadioGroup" => "Landroid/widget/RadioGroup;",
        "ScrollView" => "Landroid/widget/ScrollView;",
        "HorizontalScrollView" => "Landroid/widget/HorizontalScrollView;",
        "ListView" => "Landroid/widget/ListView;",
        other if other.contains('.') => {
            // FQCN — a checagem is_subtype(VIEW) no caller filtra o que o
            // framework host não implementa (ex.: ImageView/WebView)
            return Ok(format!("L{};", other.replace('.', "/")));
        }
        other => {
            return Err(inflate_error(format!(
                "tag <{other}> sem mapeamento no framework host M3"
            )));
        }
    };
    Ok(known.to_string())
}

/// Aplica os atributos android:* de um elemento à view host recém-inflada.
fn apply_attrs(
    vm: &mut Engine,
    r: ObjRef,
    el: &XmlElement,
    caps: AxisCaps,
    context: Option<ObjRef>,
) -> Result<(), VmExit> {
    let class = vm.heap.class_of(r)?;
    let progress_bar = vm.cp.is_subtype(class, framework::PROGRESS_BAR);
    let spinner = vm.cp.is_subtype(class, crate::android_spinner::SPINNER);
    let layer = matches!(
        class,
        framework::FRAMELAYOUT | "Landroidx/coordinatorlayout/widget/CoordinatorLayout;"
    );
    let mut progress = None;
    let mut seek_padding = false;
    for a in &el.attrs {
        // 未解析的样式、背景或前景不能作为叠放容器空白区域的依据。
        let decoration = a.is_android() && matches!(a.name.as_str(), "background" | "foreground");
        if layer && (a.name == "style" || decoration) {
            vm.view_props
                .insert((r, "rd_xml_background".into()), Value::Int(1));
        }
        if !a.is_android() {
            continue; // app:/tools:/custom — fora do escopo M3
        }
        match a.name.as_str() {
            "id" => {
                if let Some(id) = resid_of(a) {
                    if let Some(framework::HostObj::View { id: slot, .. }) =
                        vm.fw.objects.get_mut(&r)
                    {
                        *slot = id as i32;
                    }
                }
            }
            // ViewStub: layout a inflar e id da view inflada.
            "layout" if vm.heap.class_of(r).map(|c| c == VIEW_STUB).unwrap_or(false) => {
                if let Some(id) = resid_of(a) {
                    crate::err::put_field_result(vm.heap.put_field(
                        r,
                        "rd_stub_layout",
                        Value::Int(id as i32),
                    ))?;
                }
            }
            "inflatedId" if vm.heap.class_of(r).map(|c| c == VIEW_STUB).unwrap_or(false) => {
                if let Some(id) = resid_of(a) {
                    crate::err::put_field_result(vm.heap.put_field(
                        r,
                        "rd_stub_inflated_id",
                        Value::Int(id as i32),
                    ))?;
                }
            }
            "background" => {
                // android:background="@color/x" / "@drawable/x" → Drawable via the
                // same resolution as Resources.getDrawable. Unsupported files are
                // a logged gap (RD_FW_DEBUG), not a failed inflate.
                if let AttrValue::Attribute(attr) = &a.value {
                    // `?attr/x`: resolved through the context's theme. Without a
                    // theme or a modelable value, a transparent ColorDrawable keeps
                    // the background non-null (apps read it back) without inventing
                    // a color. Theme drawables are not rasterized (no pixels).
                    let d = match crate::android_res::theme_attribute_drawable(vm, context, *attr)?
                    {
                        Some(d) => d,
                        None => {
                            let d = vm.new_object("Landroid/graphics/drawable/ColorDrawable;")?;
                            vm.invoke_instance(d, "<init>", "(I)V", &[Value::Int(0)])?;
                            Value::Obj(d)
                        }
                    };
                    vm.invoke_instance(
                        r,
                        "setBackground",
                        "(Landroid/graphics/drawable/Drawable;)V",
                        &[d],
                    )?;
                }
                if let AttrValue::Reference(res) = &a.value {
                    match crate::android_res::drawable_of_resid(vm, *res as i32) {
                        Ok(drawable @ Value::Obj(_)) => {
                            vm.invoke_instance(
                                r,
                                "setBackground",
                                "(Landroid/graphics/drawable/Drawable;)V",
                                &[drawable],
                            )?;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            if std::env::var("RD_FW_DEBUG").is_ok() {
                                eprintln!("[inflate] background {res:#x} sem drawable: {e:?}");
                            }
                        }
                    }
                }
            }
            "entries" if spinner => {
                if let AttrValue::Reference(id) = &a.value {
                    crate::android_spinner::entries(vm, r, context, *id)?;
                }
            }
            "text" => {
                let s = attr_text(vm, a)?;
                if let Some(framework::HostObj::View { text, .. }) = vm.fw.objects.get_mut(&r) {
                    *text = s;
                }
            }
            "orientation" => {
                let o = match &a.value {
                    AttrValue::Int(i) => (*i != 0) as i32, // 0=h, 1=v
                    AttrValue::String(s) => match s.as_str() {
                        "vertical" => 1,
                        _ => 0,
                    },
                    _ => 0,
                };
                if let Some(framework::HostObj::View { orientation, .. }) =
                    vm.fw.objects.get_mut(&r)
                {
                    *orientation = o;
                }
            }
            "visibility" => {
                // issue #46: 3 estados reais — 0=VISIBLE, 1=INVISIBLE, 2=GONE
                // (antes: colapsava em bool e GONE consumia espaço do layout)
                let vis_state = match &a.value {
                    AttrValue::Int(i) => framework::Vis::from_java(*i),
                    AttrValue::String(s) => match s.as_str() {
                        "invisible" => framework::Vis::Invisible,
                        "gone" => framework::Vis::Gone,
                        _ => framework::Vis::Visible,
                    },
                    _ => framework::Vis::Visible,
                };
                if let Some(framework::HostObj::View { vis, .. }) = vm.fw.objects.get_mut(&r) {
                    *vis = vis_state;
                }
            }
            "min" | "max" | "progress" if progress_bar => {
                let integer = match &a.value {
                    AttrValue::Reference(id) => {
                        let resolved = crate::android_res::value_of(vm, *id as i32);
                        match resolved {
                            Ok(ResolvedValue::Integer(i)) => Some(i),
                            _ => None,
                        }
                    }
                    AttrValue::Int(_) | AttrValue::String(_) => a.as_i32(),
                    _ => None,
                };
                let Some(value) = integer else {
                    let name = &a.name;
                    return Err(inflate_error(format!("android:{name} requires an integer")));
                };
                // 编译后的属性顺序不保证先给出上下限，收齐后再约束进度。
                let p = progress.get_or_insert_with(|| framework::Progress::read(vm, r));
                match a.name.as_str() {
                    "min" => p.min = value,
                    "max" => p.max = value,
                    _ => p.value = value,
                }
            }
            name if name.starts_with("padding") && vm.is_seek_bar(r) => {
                seek_padding = true;
            }
            "checked" if vm.is_compound_button(r) => {
                let checked = match &a.value {
                    AttrValue::Reference(res) => ref_bool(vm, "checked", *res)?,
                    value => value.as_bool().unwrap_or(false),
                };
                vm.set_compound_checked(r, checked)?;
            }
            "clickable" => {
                let flag = match &a.value {
                    AttrValue::Reference(res) => ref_bool(vm, "clickable", *res)?,
                    value => value.as_bool().unwrap_or(false),
                };
                let args = [Value::Int(i32::from(flag))];
                vm.invoke_instance(r, "setClickable", "(Z)V", &args)?;
            }
            "enabled" => {
                // issue #61: referência @bool/@string RESOLVE no arsc (o deferral
                // "M4" da #46 quebrou — nunca mais default silencioso)
                let en = match &a.value {
                    AttrValue::Reference(res) => ref_bool(vm, "enabled", *res)?,
                    v => v.as_bool().unwrap_or(true),
                };
                if let Some(framework::HostObj::View { enabled, .. }) = vm.fw.objects.get_mut(&r) {
                    *enabled = en;
                }
            }
            "onClick" => {
                let m = a
                    .raw
                    .clone()
                    .or_else(|| a.value.as_string().map(str::to_string))
                    .ok_or_else(|| {
                        inflate_error(format!(
                            "android:onClick sem nome de método em <{}>",
                            el.name
                        ))
                    })?;
                if let Some(framework::HostObj::View { click_method, .. }) =
                    vm.fw.objects.get_mut(&r)
                {
                    *click_method = Some(m);
                }
            }
            "layout_height" if el.children.is_empty() => {
                // FOLHA: dimensão explícita → px; match_parent/wrap_content
                // mantêm o default do modelo (touch target). Contêineres têm
                // a altura COMPUTADA pelo passe de layout (soma/max).
                // issue #61: @dimen/x por referência RESOLVE no arsc (deferral
                // da #46 quebrou — bounds errados sem pista não volta).
                let px = match &a.value {
                    AttrValue::Reference(res) => {
                        Some(ref_dimension_px(vm, "layout_height", *res, caps.h)?)
                    }
                    _ => dimension_px(a, caps.h, "altura")?,
                };
                if let Some(px) = px {
                    if let Some(framework::HostObj::View { h, .. }) = vm.fw.objects.get_mut(&r) {
                        *h = px;
                    }
                }
            }
            "layout_width" => {
                // issue #59/#61/#263: largura explícita → w_explicit (vence o slot
                // distribuído no layout); validada contra caps.w.
                // match_parent/wrap_content/negativo → None (slot do pai).
                let px = match &a.value {
                    AttrValue::Reference(res) => {
                        Some(ref_dimension_px(vm, "layout_width", *res, caps.w)?)
                    }
                    _ => dimension_px(a, caps.w, "largura")?,
                };
                if let Some(px) = px {
                    if let Some(framework::HostObj::View { w_explicit, .. }) =
                        vm.fw.objects.get_mut(&r)
                    {
                        *w_explicit = Some(px);
                    }
                }
            }
            other => {
                if std::env::var("RD_FW_DEBUG").is_ok() {
                    eprintln!("[fw] inflate: attr android:{other} ignorado no modelo headless M3");
                }
            }
        }
    }
    if let Some(p) = progress {
        p.apply(vm, r, false)?;
    }
    if seek_padding {
        let size = |name, cap, default| layout_param_size(vm, &[el], name, cap, default);
        let all = size("padding", caps.w.max(caps.h), 0)?;
        let horizontal = size("paddingHorizontal", caps.w, all)?;
        let vertical = size("paddingVertical", caps.h, all)?;
        let left = size("paddingLeft", caps.w, horizontal)?;
        let right = size("paddingRight", caps.w, horizontal)?;
        let args = [
            Value::Int(size("paddingStart", caps.w, left)?),
            Value::Int(size("paddingTop", caps.h, vertical)?),
            Value::Int(size("paddingEnd", caps.w, right)?),
            Value::Int(size("paddingBottom", caps.h, vertical)?),
        ];
        let wrap = size("layout_height", caps.h, -2)? == -2;
        let relative = ["paddingStart", "paddingEnd"]
            .iter()
            .any(|name| layout_param_attr(&[el], name).is_some());
        let method = if relative {
            "setPaddingRelative"
        } else {
            "setPadding"
        };
        vm.invoke_instance(r, method, "(IIII)V", &args)?;
        // 纯宿主布局直接读取叶子高度，不经过 onMeasure。
        if wrap {
            let (_, height) = vm.seek_bar_size(r);
            if let Some(framework::HostObj::View { h, .. }) = vm.fw.objects.get_mut(&r) {
                *h = height.min(caps.h);
            }
        }
    }
    Ok(())
}

/// resid de `android:id` — `@+id/x`/`@id/x` chegam como Reference tipada do
/// AXML compilado; fallback hex/decimal no raw (AXML sem resource map).
fn resid_of(a: &XmlAttribute) -> Option<u32> {
    match &a.value {
        AttrValue::Reference(res) => Some(*res),
        _ => a.as_u32(),
    }
}

/// Texto de atributo: string crua OU referência resolvida no arsc (fallback
/// nome qualificado — mesmo padrão do manifest.resolve_label).
fn attr_text(vm: &mut Engine, a: &XmlAttribute) -> Result<String, VmExit> {
    match &a.value {
        AttrValue::String(s) => Ok(s.clone()),
        AttrValue::Reference(res) => vm.resolve_string(*res),
        AttrValue::Null => Ok(String::new()),
        _ => Ok(a.text()),
    }
}

/// `layout_height`/`layout_width` com dimensão → px do modelo headless
/// (DENSITY 2.0). `None` = match_parent/wrap_content/int negativo (usa
/// default do modelo).
/// issue #45: dimensão que excede o viewport é ERRO TIPADO (antes: i32::MAX
/// cru passava e os consumidores estouravam — panic em debug, wrap silencioso
/// em release → coordenadas negativas → dump/hit-test corruptos).
/// issue #59: o teto é POR EIXO — largura ≤ WINDOW_W (720), altura ≤
/// WINDOW_H (1440); usar WINDOW_W nos dois rejeitava layout_height legal
/// de 361–1440px (falso-positivo INFLATE em apps reais comuns).
fn dimension_px(a: &XmlAttribute, cap: i32, eixo: &str) -> Result<Option<i32>, VmExit> {
    let px = match &a.value {
        AttrValue::Dimension(v, u) => {
            let scale = match u {
                ComplexUnit::Px => 1.0,
                _ => framework::DENSITY, // dip/sp/pt/in/mm → escala do viewport
            };
            Some(((*v as f64) * (scale as f64)).round())
        }
        AttrValue::Int(i) if *i >= 0 => Some(*i as f64), // px puro
        _ => None,
    };
    match px {
        None => Ok(None),
        Some(f) if f >= 0.0 && f <= cap as f64 => Ok(Some(f as i32)),
        // Margens negativas são legais no Android (sobreposição de layout, ex.:
        // o teclado do Zoom usa marginTop de -8dp); limitadas pelo teto do eixo.
        // Largura/altura negativas continuam sendo erro (validação do main).
        Some(f) if f < 0.0 && eixo.contains("margin") && f >= -(cap as f64) => {
            Ok(Some(f as i32))
        }
        Some(f) => Err(inflate_error(format!(
            "dimensão de layout {f}px excede o viewport de {cap}px no eixo {eixo} (hostil ou bug do app)"
        ))),
    }
}

/// issue #61 / #263: `@dimen/x` por referência → px, validado contra o teto do eixo.
/// Segue cadeias de Reference (alias) até 8 saltos. NÃO resolve (ou resolve
/// para tipo errado) → INFLATE tipado — nunca default silencioso.
fn ref_dimension_px(vm: &Engine, attr: &str, resid: u32, cap: i32) -> Result<i32, VmExit> {
    let mut cur = resid;
    for _ in 0..8 {
        match vm.resolve_resource_value(cur).map_err(|e| {
            inflate_error(format!(
                "android:{attr}=@0x{resid:08x}: referência não resolvida ({})",
                match &e {
                    VmExit::Error(rd) => rd.cause.clone(),
                    other => other.to_string(),
                }
            ))
        })? {
            ResolvedValue::Reference(next) => {
                cur = next;
            }
            ResolvedValue::Dimension { value, unit } => {
                let scale = match unit {
                    ComplexUnit::Px => 1.0,
                    _ => framework::DENSITY, // dip/sp/pt/in/mm → escala do viewport
                };
                let f = ((value as f64) * (scale as f64)).round();
                // Margens podem ser negativas (sobreposição legal); demais
                // dimensões mantêm a janela [0, cap].
                let lower = if attr.contains("margin") { -(cap as f64) } else { 0.0 };
                if f < lower || f > cap as f64 {
                    return Err(inflate_error(format!(
                        "android:{attr}=@0x{resid:08x}: dimensão {f}px excede o viewport de {cap}px no eixo (hostil ou bug do app)"
                    )));
                }
                return Ok(f as i32);
            }
            ResolvedValue::Integer(i) | ResolvedValue::Color(i) if i >= 0 && i <= cap => return Ok(i), // px puro
            ResolvedValue::Integer(i) | ResolvedValue::Color(i) if i > cap => {
                return Err(inflate_error(format!(
                    "android:{attr}=@0x{resid:08x}: dimensão {i}px excede o viewport de {cap}px no eixo (hostil ou bug do app)"
                )));
            }
            other => {
                return Err(inflate_error(format!(
                    "android:{attr}=@0x{resid:08x}: resolve para {other:?} — esperado dimensão (@dimen)"
                )))
            }
        }
    }
    Err(inflate_error(format!(
        "android:{attr}=@0x{resid:08x}: cadeia de referências além de 8 saltos (ciclo no arsc)"
    )))
}

/// issue #61: `@bool/x` por referência → boolean (cadeias de Reference idem).
/// NÃO resolve ou tipo errado → INFLATE tipado — nunca default silencioso.
fn ref_bool(vm: &Engine, attr: &str, resid: u32) -> Result<bool, VmExit> {
    let mut cur = resid;
    for _ in 0..8 {
        match vm.resolve_resource_value(cur).map_err(|e| {
            inflate_error(format!(
                "android:{attr}=@0x{resid:08x}: referência não resolvida ({})",
                match &e {
                    VmExit::Error(rd) => rd.cause.clone(),
                    other => other.to_string(),
                }
            ))
        })? {
            ResolvedValue::Reference(next) => {
                cur = next;
            }
            ResolvedValue::Boolean(b) => return Ok(b),
            ResolvedValue::Integer(i) | ResolvedValue::Color(i) => return Ok(i != 0),
            other => {
                return Err(inflate_error(format!(
                "android:{attr}=@0x{resid:08x}: resolve para {other:?} — esperado boolean (@bool)"
            )))
            }
        }
    }
    Err(inflate_error(format!(
        "android:{attr}=@0x{resid:08x}: cadeia de referências além de 8 saltos (ciclo no arsc)"
    )))
}

fn inflate_error(cause: impl Into<String>) -> VmExit {
    crate::err::with_suggestion(
        crate::err::vm_error("INFLATE", cause),
        "verifique res/layout/*.xml — tags/attrs fora do escopo M3 falham tipadas (nunca silenciosas)",
    )
    .into()
}
