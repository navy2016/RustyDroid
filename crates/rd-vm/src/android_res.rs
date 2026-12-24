//! Resources, DisplayMetrics, Configuration, Theme, TypedArray, TypedValue,
//! LocaleList and `java.util.Locale`.
//!
//! **Device model.** The VM models the MCP device profile (moto-e5, the
//! contractual floor): 720×1440 px at 280 dpi. That gives density 1.75 and
//! 411×822 dp, portrait, `uiMode` NORMAL | NIGHT_NO, `fontScale` 1.0.
//! Override with `RD_DENSITY_DPI`, `RD_SCREEN_W`/`RD_SCREEN_H`,
//! `RD_NIGHT_MODE=1` and `RD_LOCALE` (BCP-47, default `en-US`).
//!
//! **DisplayMetrics and Configuration** are host objects with real heap
//! fields (`density`, `densityDpi`, `widthPixels`, …, `screenWidthDp`,
//! `fontScale`, `uiMode`, `locale`, …), so DEX `iget` reads them directly.
//! The `Configuration(Configuration)` copy constructor, `setTo`,
//! `updateFrom`, `diff`, `equals`, `getLocales`, `setLocale(s)` and
//! `isNightModeActive` follow AOSP.
//!
//! **Resources** lookups go to `resources.arsc` (best config): `getString`
//! (± format args), `getText`, `getDimension*` (unit conversion via the
//! model's density/fontScale), `getInteger`, `getBoolean`, `getColor`,
//! `getValue(TypedValue)`, `getIdentifier`, `getResource*Name`. Reference
//! chains are followed. An unknown id throws
//! `Resources$NotFoundException`, as AOSP does.
//!
//! **主题和样式属性**：解析范围限于 APK 资源表；缺少系统主题项时仍使用属性缺失语义。
//!
//! **Context family.** `getResources`, `getTheme`, `obtainStyledAttributes`,
//! `getMainLooper`, `getBaseContext`, `isRestricted`, `getAttributionTag`,
//! `getAttributionSource`, `getAssets`, `getApplicationInfo`,
//! `getText` and `getString(I, Object…)` are answered for any receiver that
//! is a `Context` subtype. That covers Activity, Application, Service, and
//! DEX `ContextWrapper`s, whatever class the method ref names. `getResources`
//! also covers Views. `getApplicationInfo` delegates to the same host model
//! `PackageManager` serves for the own package (android_pm.rs).
//!
//! **AssetManager (APK-Tester ladder 12/12).** `Context.getAssets()` and
//! `Resources.getAssets()` return one canonical host `AssetManager` per VM.
//! `open(String[, int])` streams the REAL bytes of `assets/<name>` from the
//! attached APK ZIP (Lei de Ouro nº 2 — compat > elegância) as a host
//! `ByteArrayInputStream`; a missing entry raises the same typed
//! `FileNotFoundException` AOSP raises. `list(path)` reports the immediate
//! entries under `assets/<path>/` (first level, like AOSP). `openFd` always
//! throws `FileNotFoundException` ("probably compressed") — matching an APK
//! whose entries are deflated, which is the common case.

use crate::engine::Engine;
use crate::err::{Throwable, VmExit};
use crate::heap::{ElemKind, ObjRef};
use crate::value::Value;
use rd_apk::arsc::ResolvedValue;
use rd_apk::axml::ComplexUnit;

const RESOURCES: &str = "Landroid/content/res/Resources;";
const DM: &str = "Landroid/util/DisplayMetrics;";
const CONFIG: &str = "Landroid/content/res/Configuration;";
const THEME: &str = "Landroid/content/res/Resources$Theme;";
const TYPED_ARRAY: &str = "Landroid/content/res/TypedArray;";
const TYPED_VALUE: &str = "Landroid/util/TypedValue;";
const LOCALE: &str = "Ljava/util/Locale;";
const LOCALE_LIST: &str = "Landroid/os/LocaleList;";
const ASSET_MANAGER: &str = "Landroid/content/res/AssetManager;";
const FILE_NOT_FOUND: &str = "Ljava/io/FileNotFoundException;";

/// Configuration fields copied by the copy constructor / setTo / diff.
const CONFIG_FIELDS: &[&str] = &[
    "fontScale",
    "densityDpi",
    "screenWidthDp",
    "screenHeightDp",
    "smallestScreenWidthDp",
    "orientation",
    "uiMode",
    "locale",
    "keyboard",
    "keyboardHidden",
    "hardKeyboardHidden",
    "navigation",
    "navigationHidden",
    "touchscreen",
    "screenLayout",
    "colorMode",
    "mcc",
    "mnc",
    "fontWeightAdjustment",
    "rd_locales",
];

fn env_u32(k: &str, d: u32) -> u32 {
    std::env::var(k)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

pub(crate) struct Device {
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) dpi: u32,
}

pub(crate) fn device() -> Device {
    Device {
        w: env_u32("RD_SCREEN_W", 720),
        h: env_u32("RD_SCREEN_H", 1440),
        dpi: env_u32("RD_DENSITY_DPI", 280),
    }
}

fn exc(c: &str, m: impl Into<String>) -> VmExit {
    VmExit::Exception(Throwable::new(c, m.into()))
}

fn put(vm: &mut Engine, r: ObjRef, f: &str, v: Value) -> Result<(), VmExit> {
    crate::err::put_field_result(vm.heap.put_field(r, f, v))
}

fn get(vm: &Engine, r: ObjRef, f: &str) -> Value {
    vm.heap.get_field(r, f).unwrap_or(Value::Null)
}

fn s(vm: &mut Engine, t: impl Into<String>) -> Result<Value, VmExit> {
    Ok(Value::Obj(crate::intrinsics::alloc_string(vm, t.into())?))
}

fn str_of(vm: &Engine, v: &Value) -> Option<String> {
    match v {
        Value::Obj(r) => vm.heap.as_str(*r).ok().map(str::to_string),
        _ => None,
    }
}

/// Singleton per key, stored in the static table.
fn singleton(
    vm: &mut Engine,
    key: &str,
    class: &str,
    init: fn(&mut Engine, ObjRef) -> Result<(), VmExit>,
) -> Result<ObjRef, VmExit> {
    let k = ("Lrd/Resources;".to_string(), key.to_string());
    if let Some(Value::Obj(r)) = vm.statics.get(&k) {
        return Ok(*r);
    }
    let r = vm.heap.alloc_instance(class.to_string(), Vec::new())?;
    vm.statics.insert(k, Value::Obj(r));
    init(vm, r)?;
    Ok(r)
}

fn resources(vm: &mut Engine) -> Result<ObjRef, VmExit> {
    singleton(vm, "resources", RESOURCES, |_, _| Ok(()))
}

/// The canonical host `AssetManager` for this VM — what every
/// `Context.getAssets()`/`Resources.getAssets()` call hands back (AOSP has
/// one manager per Resources, and one Resources per process context set).
fn asset_manager(vm: &mut Engine) -> Result<ObjRef, VmExit> {
    singleton(vm, "asset_manager", ASSET_MANAGER, |_, _| Ok(()))
}

// ── assets/ lookups (APK-Tester ladder) ────────────────────────────────

/// Rejects paths the AOSP asset layer never resolves: absolute, empty
/// segments, `.`/`..` traversal and backslashes. Keeping this check on THIS
/// side of the zip lookup means an app can never pivot `assets/…` into an
/// arbitrary ZIP entry.
pub(crate) fn asset_path_is_hostile(file: &str) -> bool {
    file.is_empty()
        || file.starts_with('/')
        || file.contains('\\')
        || file
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
}

/// Reads `assets/<file>` from the attached APK — real bytes, no stub. A
/// missing entry is the typed `FileNotFoundException` AOSP throws (never a
/// silent empty stream — Lei nº 1).
fn open_asset(vm: &mut Engine, file: &str) -> Result<Value, VmExit> {
    let entry = format!("assets/{file}");
    if asset_path_is_hostile(file) {
        return Err(exc(FILE_NOT_FOUND, entry));
    }
    let apk = vm.resources()?;
    let bytes = apk
        .zip
        .read(&entry)
        .map_err(|e| exc(FILE_NOT_FOUND, format!("{entry}: {e}")))?;
    crate::jio_chars::new_byte_input_stream(vm, bytes)
}

/// Immediate entries under `assets/<path>/` — the first level only, which is
/// what AOSP `AssetManager.list` reports (directories show up as bare names,
/// the caller lists them again to descend).
fn list_assets(vm: &mut Engine, path: &str) -> Result<Value, VmExit> {
    if asset_path_is_hostile(path) && !path.is_empty() {
        return Err(exc(FILE_NOT_FOUND, format!("assets/{path}")));
    }
    let apk = vm.resources()?;
    let mut prefix = String::from("assets/");
    if !path.is_empty() {
        prefix.push_str(path.trim_end_matches('/'));
        prefix.push('/');
    }
    let mut names: Vec<String> = Vec::new();
    for entry in apk.zip.names() {
        let Some(rest) = entry.strip_prefix(prefix.as_str()) else {
            continue;
        };
        if rest.is_empty() {
            continue; // a directory entry for the prefix itself
        }
        let head = rest.split('/').next().unwrap_or(rest);
        if !names.iter().any(|n| n == head) {
            names.push(head.to_string());
        }
    }
    let items = names
        .into_iter()
        .map(|n| s(vm, n))
        .collect::<Result<Vec<Value>, VmExit>>()?;
    crate::arrays::new_array(vm, "[Ljava/lang/String;", ElemKind::Obj, items)
}

fn metrics(vm: &mut Engine) -> Result<ObjRef, VmExit> {
    singleton(vm, "metrics", DM, |vm, r| {
        let d = device();
        let density = d.dpi as f32 / 160.0;
        put(vm, r, "density", Value::Float(density))?;
        put(vm, r, "scaledDensity", Value::Float(density))?;
        put(vm, r, "densityDpi", Value::Int(d.dpi as i32))?;
        put(vm, r, "widthPixels", Value::Int(d.w as i32))?;
        put(vm, r, "heightPixels", Value::Int(d.h as i32))?;
        put(vm, r, "xdpi", Value::Float(d.dpi as f32))?;
        put(vm, r, "ydpi", Value::Float(d.dpi as f32))
    })
}

fn configuration(vm: &mut Engine) -> Result<ObjRef, VmExit> {
    singleton(vm, "configuration", CONFIG, |vm, r| {
        let d = device();
        let density = d.dpi as f32 / 160.0;
        let (wdp, hdp) = ((d.w as f32 / density) as i32, (d.h as f32 / density) as i32);
        put(vm, r, "fontScale", Value::Float(1.0))?;
        put(vm, r, "densityDpi", Value::Int(d.dpi as i32))?;
        put(vm, r, "screenWidthDp", Value::Int(wdp))?;
        put(vm, r, "screenHeightDp", Value::Int(hdp))?;
        put(vm, r, "smallestScreenWidthDp", Value::Int(wdp.min(hdp)))?;
        put(
            vm,
            r,
            "orientation",
            Value::Int(if d.h >= d.w { 1 } else { 2 }),
        )?;
        let night = std::env::var("RD_NIGHT_MODE")
            .map(|v| v == "1")
            .unwrap_or(false);
        put(
            vm,
            r,
            "uiMode",
            Value::Int(0x01 | if night { 0x20 } else { 0x10 }),
        )?;
        put(vm, r, "keyboard", Value::Int(1))?; // KEYBOARD_NOKEYS
        put(vm, r, "keyboardHidden", Value::Int(1))?;
        put(vm, r, "hardKeyboardHidden", Value::Int(2))?;
        put(vm, r, "navigation", Value::Int(1))?; // NAVIGATION_NONAV
        put(vm, r, "navigationHidden", Value::Int(1))?;
        put(vm, r, "touchscreen", Value::Int(3))?; // TOUCHSCREEN_FINGER
        put(vm, r, "screenLayout", Value::Int(0x02 | 0x10 | 0x100))?; // NORMAL|LONG_NO|LTR
        put(vm, r, "colorMode", Value::Int(0x05))?;
        put(vm, r, "mcc", Value::Int(0))?;
        put(vm, r, "mnc", Value::Int(0))?;
        put(vm, r, "fontWeightAdjustment", Value::Int(0))?;
        let loc = default_locale(vm)?;
        put(vm, r, "locale", Value::Obj(loc))
    })
}

// ── Locale ─────────────────────────────────────────────────────────────

fn new_locale(vm: &mut Engine, lang: &str, country: &str, variant: &str) -> Result<ObjRef, VmExit> {
    let r = vm.heap.alloc_instance(LOCALE.to_string(), Vec::new())?;
    let (l, c, v) = (
        s(vm, lang.to_lowercase())?,
        s(vm, country.to_uppercase())?,
        s(vm, variant)?,
    );
    put(vm, r, "rd_lang", l)?;
    put(vm, r, "rd_country", c)?;
    put(vm, r, "rd_variant", v)?;
    Ok(r)
}

fn parse_tag(tag: &str) -> (String, String) {
    let mut parts = tag.split(['-', '_']);
    let lang = parts.next().unwrap_or("").to_string();
    let country = parts
        .find(|p| p.len() == 2 || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())))
        .unwrap_or("")
        .to_string();
    (if lang == "und" { String::new() } else { lang }, country)
}

fn default_locale(vm: &mut Engine) -> Result<ObjRef, VmExit> {
    let k = ("Lrd/Resources;".to_string(), "locale".to_string());
    if let Some(Value::Obj(r)) = vm.statics.get(&k) {
        return Ok(*r);
    }
    let tag = std::env::var("RD_LOCALE").unwrap_or_else(|_| "en-US".into());
    let (l, c) = parse_tag(&tag);
    let r = new_locale(vm, &l, &c, "")?;
    vm.statics.insert(k, Value::Obj(r));
    Ok(r)
}

/// Constantes estáticas de `java.util.Locale` (issue #330). O JDK predefine
/// 21 constantes públicas em `Locale.java`; cada uma materializa aqui uma
/// instância canônica via `new_locale` (antes: `sget-object Locale.US`
/// devolvia `Value::Null` — NPE em `<clinit>` de APKs reais, ex.
/// org.primftpd_71.apk com `DateTimeFormatter.ofPattern(p, Locale.US)`).
///
/// Aliases do JDK compartilham UMA instância (`CHINA = SIMPLIFIED_CHINESE`,
/// `PRC = CHINA`, `TAIWAN = TRADITIONAL_CHINESE` — atribuições diretas em
/// Locale.java): o lookup confere todas as chaves do grupo antes de alocar,
/// então `Locale.PRC == Locale.CHINA` por identidade, enquanto instâncias
/// construídas pelo guest (`new Locale("zh","CN")`) seguem objetos distintos,
/// exatamente como no JVM.
pub(crate) fn host_static(
    vm: &mut Engine,
    owner: &str,
    field: &str,
) -> Result<Option<Value>, VmExit> {
    if owner != LOCALE {
        return Ok(None);
    }
    let (canonical, lang, country) = match field {
        "ROOT" => ("ROOT", "", ""),
        "ENGLISH" => ("ENGLISH", "en", ""),
        "FRENCH" => ("FRENCH", "fr", ""),
        "GERMAN" => ("GERMAN", "de", ""),
        "ITALIAN" => ("ITALIAN", "it", ""),
        "JAPANESE" => ("JAPANESE", "ja", ""),
        "KOREAN" => ("KOREAN", "ko", ""),
        "CHINESE" => ("CHINESE", "zh", ""),
        // Locale.java: CHINA = SIMPLIFIED_CHINESE; PRC = CHINA
        "SIMPLIFIED_CHINESE" | "CHINA" | "PRC" => ("SIMPLIFIED_CHINESE", "zh", "CN"),
        // Locale.java: TAIWAN = TRADITIONAL_CHINESE
        "TRADITIONAL_CHINESE" | "TAIWAN" => ("TRADITIONAL_CHINESE", "zh", "TW"),
        "FRANCE" => ("FRANCE", "fr", "FR"),
        "GERMANY" => ("GERMANY", "de", "DE"),
        "ITALY" => ("ITALY", "it", "IT"),
        "JAPAN" => ("JAPAN", "ja", "JP"),
        "KOREA" => ("KOREA", "ko", "KR"),
        "UK" => ("UK", "en", "GB"),
        "US" => ("US", "en", "US"),
        "CANADA" => ("CANADA", "en", "CA"),
        "CANADA_FRENCH" => ("CANADA_FRENCH", "fr", "CA"),
        _ => return Ok(None),
    };
    let group: &[&str] = match canonical {
        "SIMPLIFIED_CHINESE" => &["SIMPLIFIED_CHINESE", "CHINA", "PRC"],
        "TRADITIONAL_CHINESE" => &["TRADITIONAL_CHINESE", "TAIWAN"],
        // MSRV 1.76 (E0716): `&[canonical]` criava um temporário que morria
        // no fim do statement. `from_ref` empresta a variável local, que vive
        // até o fim da função.
        _ => std::slice::from_ref(&canonical),
    };
    for name in group {
        if let Some(v) = vm
            .statics
            .get(&(LOCALE.to_string(), (*name).to_string()))
            .cloned()
        {
            return Ok(Some(v));
        }
    }
    let r = new_locale(vm, lang, country, "")?;
    Ok(Some(Value::Obj(r)))
}

fn locale_parts(vm: &Engine, r: ObjRef) -> (String, String, String) {
    let f = |n: &str| str_of(vm, &get(vm, r, n)).unwrap_or_default();
    (f("rd_lang"), f("rd_country"), f("rd_variant"))
}

fn language_tag(vm: &Engine, r: ObjRef) -> String {
    let (l, c, _) = locale_parts(vm, r);
    match (l.is_empty(), c.is_empty()) {
        (true, _) => "und".into(),
        (false, true) => l,
        (false, false) => format!("{l}-{c}"),
    }
}

fn locale_list(vm: &mut Engine, locales: Vec<Value>) -> Result<ObjRef, VmExit> {
    let r = vm
        .heap
        .alloc_instance(LOCALE_LIST.to_string(), Vec::new())?;
    let arr = crate::arrays::new_array(vm, "[Ljava/util/Locale;", ElemKind::Obj, locales)?;
    put(vm, r, "rd_locales", arr)?;
    Ok(r)
}

fn locale_list_items(vm: &Engine, r: ObjRef) -> Vec<Value> {
    match get(vm, r, "rd_locales") {
        Value::Obj(a) => vm
            .heap
            .as_array_elems(a)
            .map(|(e, _)| e.to_vec())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

// ── arsc-backed lookups ────────────────────────────────────────────────

/// `Resources.getColorStateList`: cor simples vira `ColorStateList.valueOf`
/// (um estado vazio). Seletor XML (`res/color/*.xml`) é lido por
/// `color_selector::parse_selector`; forma fora do modelo falha visível com o
/// caminho, não um `null` silencioso.
#[inline(never)]
fn color_state_list_of(vm: &mut Engine, id: i32, theme: &[u32]) -> Result<Value, VmExit> {
    let mut fallback_theme = Vec::new();
    let theme = if theme.is_empty() {
        if let Some(app_theme) = vm
            .fw
            .resources
            .as_ref()
            .and_then(|apk| apk.manifest.application.theme_res)
        {
            fallback_theme.push(app_theme);
        }
        fallback_theme.as_slice()
    } else {
        theme
    };
    match value_of(vm, id)? {
        ResolvedValue::Color(c) | ResolvedValue::Integer(c) => Ok(Value::Obj(
            crate::android_drawable::csl_new(vm, vec![Vec::new()], vec![c])?,
        )),
        ResolvedValue::Str(path) if path.ends_with(".xml") => {
            let (states, colors) = resolve_color_selector_xml(vm, id, &path, theme, 0)?;
            Ok(Value::Obj(crate::android_drawable::csl_new(
                vm, states, colors,
            )?))
        }
        _ => Err(not_found(id)),
    }
}

fn selector_not_implemented(id: i32, path: &str) -> VmExit {
    VmExit::Error(crate::err::not_implemented(format!(
        "Resources.getColorStateList(0x{:x}): seletor de cor {path} tem forma não modelada",
        id as u32
    )))
}

#[inline(never)]
fn resolve_color_selector_xml(
    vm: &Engine,
    id: i32,
    path: &str,
    theme: &[u32],
    depth: u8,
) -> Result<(Vec<Vec<i32>>, Vec<i32>), VmExit> {
    if depth >= 4 || path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return Err(selector_not_implemented(id, path));
    }
    let Some(bytes) = crate::jresources::read_resource(vm, path)? else {
        return Err(not_found(id));
    };
    let Some(raw) = crate::color_selector::parse_selector(&bytes) else {
        return Err(selector_not_implemented(id, path));
    };
    let mut states = Vec::with_capacity(raw.items.len());
    let mut colors = Vec::with_capacity(raw.items.len());
    for item in raw.items {
        let base = resolve_selector_color(vm, id, path, item.color, theme, depth)?;
        let color = match item.alpha {
            Some(alpha) => {
                let factor = resolve_selector_alpha(vm, id, path, alpha, theme)?;
                crate::color_selector::modulate_color_alpha(base, factor)
            }
            None => base as i32,
        };
        states.push(item.state);
        colors.push(color);
    }
    Ok((states, colors))
}

fn resolve_selector_color(
    vm: &Engine,
    root_id: i32,
    path: &str,
    color: crate::vector_drawable::RawColor,
    theme: &[u32],
    depth: u8,
) -> Result<u32, VmExit> {
    use crate::vector_drawable::RawColor;

    match color {
        RawColor::Literal(c) => Ok(c),
        RawColor::Ref(ref_id) => {
            resolve_selector_color_ref(vm, root_id, path, ref_id, theme, depth)
        }
        RawColor::Attr(attr_id) => match style_attribute_in(vm, theme, attr_id) {
            Some(ResolvedValue::Color(c) | ResolvedValue::Integer(c)) => Ok(c as u32),
            Some(ResolvedValue::Reference(ref_id)) => {
                resolve_selector_color_ref(vm, root_id, path, ref_id, theme, depth + 1)
            }
            _ => Err(selector_not_implemented(root_id, path)),
        },
    }
}

fn resolve_selector_color_ref(
    vm: &Engine,
    root_id: i32,
    path: &str,
    ref_id: u32,
    theme: &[u32],
    depth: u8,
) -> Result<u32, VmExit> {
    if depth >= 4 {
        return Err(selector_not_implemented(root_id, path));
    }
    match value_of(vm, ref_id as i32)? {
        ResolvedValue::Color(c) | ResolvedValue::Integer(c) => Ok(c as u32),
        ResolvedValue::Attribute(attr_id) => resolve_selector_color(
            vm,
            root_id,
            path,
            crate::vector_drawable::RawColor::Attr(attr_id),
            theme,
            depth + 1,
        ),
        ResolvedValue::Str(nested_path) if nested_path.ends_with(".xml") => {
            let (states, colors) =
                resolve_color_selector_xml(vm, ref_id as i32, &nested_path, theme, depth + 1)?;
            // 嵌套颜色选择器在 AOSP 中取其默认色作为该条目的基准色。
            let default = states
                .iter()
                .rposition(|s| s.is_empty())
                .and_then(|i| colors.get(i).copied())
                .or_else(|| colors.first().copied())
                .ok_or_else(|| selector_not_implemented(root_id, path))?;
            Ok(default as u32)
        }
        _ => Err(selector_not_implemented(root_id, path)),
    }
}

fn resolve_selector_alpha(
    vm: &Engine,
    root_id: i32,
    path: &str,
    alpha: crate::color_selector::RawAlpha,
    theme: &[u32],
) -> Result<f32, VmExit> {
    use crate::color_selector::RawAlpha;

    let from_resolved = |value: ResolvedValue| -> Option<f32> {
        match value {
            ResolvedValue::Float(f) if f.is_finite() => Some(f),
            ResolvedValue::Integer(i) => Some(i as f32),
            ResolvedValue::Str(s) => s.trim().parse::<f32>().ok().filter(|f| f.is_finite()),
            _ => None,
        }
    };
    match alpha {
        RawAlpha::Literal(f) => Ok(f),
        RawAlpha::Ref(ref_id) => {
            let resolved = value_of(vm, ref_id as i32)?;
            from_resolved(resolved).ok_or_else(|| selector_not_implemented(root_id, path))
        }
        RawAlpha::Attr(attr_id) => {
            let resolved = match style_attribute_in(vm, theme, attr_id) {
                Some(ResolvedValue::Reference(ref_id)) => value_of(vm, ref_id as i32)?,
                Some(other) => other,
                None => return Err(selector_not_implemented(root_id, path)),
            };
            from_resolved(resolved).ok_or_else(|| selector_not_implemented(root_id, path))
        }
    }
}

pub(crate) fn not_found(id: i32) -> VmExit {
    exc(
        "Landroid/content/res/Resources$NotFoundException;",
        format!("Resource ID #0x{:x}", id as u32),
    )
}

// APK 的 ARSC 不包含 android.R.string；此处仅提供已核实的 AOSP 默认文本。
pub(crate) fn framework_string(id: u32) -> Option<&'static str> {
    match id {
        0x0104_0000 => Some("Cancel"),
        0x0104_000a => Some("OK"),
        _ => None,
    }
}

/// Framework colors (`android.R.color.*`, package `0x01`). The APK's
/// `resources.arsc` never contains them, and an unknown id is a
/// `NotFoundException`. Values are the AOSP constants (developer.android.com,
/// `R.color`): `black` = `0xff000000`, `white` = `0xffffffff`, `darker_gray` =
/// `0xffaaaaaa`. Only these three are served, because only these were
/// verified against the docs; other framework ids stay `NotFoundException`.
///
/// `0x0106000c` is requested by `PreviewView` on the CameraX path (Comprix,
/// Scanner tab, 2026-11-06).
const FRAMEWORK_COLORS: &[(u32, u32)] = &[
    (0x0106_0000, 0xffaa_aaaa), // android.R.color.darker_gray
    (0x0106_000b, 0xffff_ffff), // android.R.color.white
    (0x0106_000c, 0xff00_0000), // android.R.color.black
    (0x0106_000d, 0x0000_0000), // android.R.color.transparent
];

fn framework_color(id: u32) -> Option<ResolvedValue> {
    FRAMEWORK_COLORS
        .iter()
        .find(|(rid, _)| *rid == id)
        .map(|(_, argb)| ResolvedValue::Color(*argb as i32))
}

/// Framework integers (`android.R.integer.config_*AnimTime`, package `0x01`,
/// ids from the public `R.integer` docs: short `0x010e0000`, medium
/// `0x010e0001`, long `0x010e0002`). Values are the AOSP `config.xml`
/// defaults in milliseconds: short 200, medium 400, long 500.
const FRAMEWORK_INTEGERS: &[(u32, i32)] = &[
    (0x010e_0000, 200), // android.R.integer.config_shortAnimTime
    (0x010e_0001, 400), // android.R.integer.config_mediumAnimTime
    (0x010e_0002, 500), // android.R.integer.config_longAnimTime
];

fn framework_integer(id: u32) -> Option<ResolvedValue> {
    FRAMEWORK_INTEGERS
        .iter()
        .find(|(rid, _)| *rid == id)
        .map(|(_, v)| ResolvedValue::Integer(*v))
}

/// Framework IDs (`android.R.id.*`, package `0x01`, type `0x06`). The value
/// of an id resource is the id itself — apps pass it to `findViewById` or
/// compare it. Without this, `getResourceEntryName`/`getIdentifier` on a
/// framework id throws `NotFoundException` (Contacts/Gallery hit
/// `0x106000d` = `android.R.id.` entry 13).
fn framework_id(id: u32) -> Option<ResolvedValue> {
    // Package 0x01 (android), type 0x06 (id)
    if (id >> 24) == 0x01 && ((id >> 16) & 0xff) == 0x06 {
        return Some(ResolvedValue::Integer(id as i32));
    }
    None
}

/// Lê `path` do APK e, se for um `<vector>`, devolve um
/// `Landroid/graphics/drawable/VectorDrawable;` com os paths já achatados e as
/// cores resolvidas. `Ok(None)` = o arquivo não é um vetor (PNG, `<shape>`…),
/// e o chamador emite o gap estruturado.
fn vector_drawable_for(vm: &mut Engine, path: &str) -> Result<Option<Value>, VmExit> {
    use crate::vector_drawable::{self, RawColor};

    if path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return Ok(None);
    }
    let bytes = match vm.resources().and_then(|apk| {
        apk.zip
            .read(path)
            .map_err(|e| crate::err::vm_error("NOT_FOUND", format!("{path}: {e}")).into())
    }) {
        Ok(b) => b,
        // Recurso apontando para arquivo ausente: não é "fora do modelo",
        // é um APK inconsistente — mesmo assim não derruba o app.
        Err(_) => return Ok(None),
    };
    let Some(raw) = vector_drawable::parse_vector(&bytes) else {
        return Ok(None);
    };

    // Resolve `@color/…` com o mesmo caminho de recursos do resto do modelo.
    let resolve = |c: RawColor| -> Option<u32> {
        match c {
            RawColor::Literal(v) => Some(v),
            RawColor::Ref(id) => match value_of(vm, id as i32) {
                Ok(ResolvedValue::Integer(v) | ResolvedValue::Color(v)) => Some(v as u32),
                _ => None,
            },
            RawColor::Attr(_) => None,
        }
    };

    let mut paths = Vec::with_capacity(raw.paths.len());
    let mut dropped = 0usize;
    for p in raw.paths {
        // Cor não resolvível vira transparência (e o path é contado em gap).
        let fill = match p.fill {
            Some(c) => resolve(c)
                .map(|v| apply_alpha(v, p.fill_alpha))
                .unwrap_or(0),
            None => 0,
        };
        let stroke = p.stroke.and_then(|(c, w)| resolve(c).map(|v| (v, w)));
        if fill == 0 && stroke.is_none() {
            dropped += 1;
            continue;
        }
        paths.push(vector_drawable::VPath {
            polylines: p.polylines,
            fill,
            stroke,
            even_odd: p.even_odd,
        });
    }
    if paths.is_empty() {
        return Ok(None);
    }
    let gaps = raw.gaps;
    if dropped > 0 {
        // Sem cor resolvível, o path não é desenhado — e isso é dito.
        let mut g = gaps;
        g.push(format!("{dropped} path(s) sem cor resolvível"));
        let spec = vector_drawable::VectorSpec {
            viewport: raw.viewport,
            intrinsic: raw.intrinsic,
            paths,
            gaps: g,
        };
        return alloc_vector(vm, spec, path);
    }
    let spec = vector_drawable::VectorSpec {
        viewport: raw.viewport,
        intrinsic: raw.intrinsic,
        paths,
        gaps,
    };
    alloc_vector(vm, spec, path)
}

fn raw_dim_px(
    vm: &Engine,
    dim: Option<crate::shape_drawable::RawDim>,
    theme: &[u32],
    gaps: &mut Vec<String>,
) -> Option<f32> {
    use crate::shape_drawable::RawDim;
    let v = match dim? {
        RawDim::Lit(value, unit) => ResolvedValue::Dimension { value, unit },
        RawDim::Ref(id) => match value_of(vm, id as i32) {
            Ok(v) => v,
            Err(_) => {
                gaps.push(format!("dimensão 0x{id:08x} não resolvida"));
                return None;
            }
        },
        RawDim::Attr(attr) => {
            let resolved = style_attribute_in(vm, theme, attr).and_then(|val| match val {
                ResolvedValue::Reference(id) => value_of(vm, id as i32).ok(),
                other => Some(other),
            });
            match resolved {
                Some(v) => v,
                None => {
                    gaps.push(format!("atributo de dimensão ?0x{attr:08x} não resolvido"));
                    return None;
                }
            }
        }
    };
    match dimension_px(vm, &v, 0) {
        Ok(f) => Some(f.max(0.0)),
        Err(_) => {
            gaps.push("dimensão do <shape> em unidade não suportada".into());
            None
        }
    }
}

fn build_shape_drawable(
    vm: &mut Engine,
    raw: crate::shape_drawable::RawShape,
    theme: &[u32],
) -> Result<Value, VmExit> {
    use crate::vector_drawable::RawColor;
    let mut gaps = raw.gaps;
    let color = |c: Option<RawColor>, what: &str, gaps: &mut Vec<String>| -> i32 {
        match c {
            None => 0,
            Some(RawColor::Literal(v)) => v as i32,
            Some(RawColor::Ref(id)) => match value_of(vm, id as i32) {
                Ok(ResolvedValue::Integer(v) | ResolvedValue::Color(v)) => v,
                _ => {
                    gaps.push(format!("{what} 0x{id:08x} não resolve para cor"));
                    0
                }
            },
            Some(RawColor::Attr(attr)) => {
                let resolved = style_attribute_in(vm, theme, attr).and_then(|val| match val {
                    ResolvedValue::Reference(id) => value_of(vm, id as i32).ok(),
                    other => Some(other),
                });
                match resolved {
                    Some(ResolvedValue::Integer(v) | ResolvedValue::Color(v)) => v,
                    _ => {
                        gaps.push(format!("{what} ?0x{attr:08x} não resolve para cor"));
                        0
                    }
                }
            }
        }
    };
    let solid = color(raw.solid, "cor do <solid>", &mut gaps);
    let (stroke_color, stroke_width) = match raw.stroke {
        Some((c, w)) => (color(Some(c), "cor do <stroke>", &mut gaps), Some(w)),
        None => (0, None),
    };
    let radius = raw_dim_px(vm, raw.radius, theme, &mut gaps).unwrap_or(0.0);
    let corners = raw
        .corners
        .map(|c| raw_dim_px(vm, c, theme, &mut gaps).unwrap_or(radius));
    let stroke_px = raw_dim_px(vm, stroke_width, theme, &mut gaps).unwrap_or(0.0);
    let iw = raw_dim_px(vm, raw.size.0, theme, &mut gaps).map_or(-1, |v| v.round() as i32);
    let ih = raw_dim_px(vm, raw.size.1, theme, &mut gaps).map_or(-1, |v| v.round() as i32);

    let d = vm
        .heap
        .alloc_instance(
            "Landroid/graphics/drawable/GradientDrawable;".to_string(),
            Vec::new(),
        )
        .map_err(crate::err::oom_throwable)?;
    for (field, value) in [
        ("rd_visible", Value::Int(1)),
        ("rd_alpha", Value::Int(255)),
        ("rd_color", Value::Int(solid)),
        ("rd_gshape", Value::Int(raw.shape)),
        ("rd_rtl", Value::Float(corners[0])),
        ("rd_rtr", Value::Float(corners[1])),
        ("rd_rbr", Value::Float(corners[2])),
        ("rd_rbl", Value::Float(corners[3])),
        ("rd_sw", Value::Int(stroke_px.round() as i32)),
        ("rd_sc", Value::Int(stroke_color)),
        ("rd_iw", Value::Int(iw)),
        ("rd_ih", Value::Int(ih)),
    ] {
        put(vm, d, field, value)?;
    }
    if !gaps.is_empty() {
        let sref = crate::intrinsics::alloc_string(vm, gaps.join("; "))
            .map_err(|_| crate::err::vm_error("OOM", "string de gap"))?;
        put(vm, d, "rd_ggaps", Value::Obj(sref))?;
    }
    Ok(Value::Obj(d))
}

/// `<shape>` → `GradientDrawable` (ver `shape_drawable.rs`). `Ok(None)` quando
/// o arquivo não é um `<shape>`.
fn shape_drawable_for(vm: &mut Engine, path: &str, theme: &[u32]) -> Result<Option<Value>, VmExit> {
    if path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return Ok(None);
    }
    let Ok(bytes) = vm.resources().and_then(|apk| {
        apk.zip
            .read(path)
            .map_err(|e| crate::err::vm_error("NOT_FOUND", format!("{path}: {e}")).into())
    }) else {
        return Ok(None);
    };
    let Some(raw) = crate::shape_drawable::parse_shape(&bytes) else {
        return Ok(None);
    };
    Ok(Some(build_shape_drawable(vm, raw, theme)?))
}

// `<inset>` → `InsetDrawable`：仅在子 Drawable 本身可实例化（`<shape>` 或已建模资源引用）时返回。
fn inset_drawable_for(
    vm: &mut Engine,
    path: &str,
    theme: &[u32],
    depth: u8,
) -> Result<Option<Value>, VmExit> {
    if depth >= 4 || path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return Ok(None);
    }
    let Ok(bytes) = vm.resources().and_then(|apk| {
        apk.zip
            .read(path)
            .map_err(|e| crate::err::vm_error("NOT_FOUND", format!("{path}: {e}")).into())
    }) else {
        return Ok(None);
    };
    let Some(raw) = crate::shape_drawable::parse_inset(&bytes) else {
        return Ok(None);
    };
    let child = if let Some(ref_id) = raw.drawable_ref {
        match drawable_of_resid_inner(vm, ref_id as i32, theme, depth + 1) {
            Ok(v @ Value::Obj(_)) => v,
            _ => return Ok(None),
        }
    } else if let Some(shape) = raw.child_shape {
        build_shape_drawable(vm, shape, theme)?
    } else {
        return Ok(None);
    };
    let mut gaps = Vec::new();
    let insets = raw
        .insets
        .map(|dim| raw_dim_px(vm, dim, theme, &mut gaps).unwrap_or(0.0).round() as i32);
    let cls = crate::android_drawable::INSET_DRAWABLE.to_string();
    let d = vm
        .heap
        .alloc_instance(cls, Vec::new())
        .map_err(crate::err::oom_throwable)?;
    for (field, value) in [
        ("rd_visible", Value::Int(1)),
        ("rd_alpha", Value::Int(255)),
        ("rd_wrapped", child),
        ("rd_inset_l", Value::Int(insets[0])),
        ("rd_inset_t", Value::Int(insets[1])),
        ("rd_inset_r", Value::Int(insets[2])),
        ("rd_inset_b", Value::Int(insets[3])),
    ] {
        put(vm, d, field, value)?;
    }
    Ok(Some(Value::Obj(d)))
}

// `<selector>` → `StateListDrawable`：逐项实例化已建模子 Drawable 并注册状态匹配表。
fn selector_drawable_for(
    vm: &mut Engine,
    path: &str,
    theme: &[u32],
    depth: u8,
) -> Result<Option<Value>, VmExit> {
    if depth >= 4 || path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return Ok(None);
    }
    let Ok(bytes) = vm.resources().and_then(|apk| {
        apk.zip
            .read(path)
            .map_err(|e| crate::err::vm_error("NOT_FOUND", format!("{path}: {e}")).into())
    }) else {
        return Ok(None);
    };
    let Some(raw) = crate::shape_drawable::parse_drawable_selector(&bytes) else {
        return Ok(None);
    };
    let mut children = Vec::with_capacity(raw.items.len());
    for item in raw.items {
        let child = if let Some(ref_id) = item.drawable_ref {
            match drawable_of_resid_inner(vm, ref_id as i32, theme, depth + 1) {
                Ok(v @ Value::Obj(_)) => v,
                _ => return Ok(None),
            }
        } else if let Some(shape) = item.child_shape {
            build_shape_drawable(vm, shape, theme)?
        } else {
            return Ok(None);
        };
        children.push((item.state, child));
    }
    let cls = "Landroid/graphics/drawable/StateListDrawable;".to_string();
    let d = vm
        .heap
        .alloc_instance(cls, Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.invoke_instance(d, "<init>", "()V", &[])?;
    let add_sig = "([ILandroid/graphics/drawable/Drawable;)V";
    for (state, child) in children {
        let spec = vm.heap.alloc_array(ElemKind::Int, state.len(), "[I")?;
        let elems: Vec<Value> = state.into_iter().map(Value::Int).collect();
        *vm.heap.array_elems_mut(spec)? = elems;
        vm.invoke_instance(d, "addState", add_sig, &[Value::Obj(spec), child])?;
    }
    Ok(Some(Value::Obj(d)))
}

fn apply_alpha(color: u32, alpha: f32) -> u32 {
    let a = ((color >> 24) & 0xFF) as f32 * alpha.clamp(0.0, 1.0);
    (color & 0x00FF_FFFF) | ((a as u32) << 24)
}

fn alloc_vector(
    vm: &mut Engine,
    spec: crate::vector_drawable::VectorSpec,
    path: &str,
) -> Result<Option<Value>, VmExit> {
    let d = vm
        .heap
        .alloc_instance(
            "Landroid/graphics/drawable/VectorDrawable;".to_string(),
            Vec::new(),
        )
        .map_err(crate::err::oom_throwable)?;
    put(vm, d, "rd_visible", Value::Int(1))?;
    put(vm, d, "rd_alpha", Value::Int(255))?;
    put(vm, d, "rd_vpath", Value::Null)?;
    put(vm, d, "rd_vsrc", Value::Null)?;
    // Intrínseco em dp (o produto por densidade é feito no layout).
    put(vm, d, "rd_vw", Value::Int(spec.intrinsic.0.round() as i32))?;
    put(vm, d, "rd_vh", Value::Int(spec.intrinsic.1.round() as i32))?;
    if !spec.gaps.is_empty() {
        // Ressalvas estruturais ficam no objeto para o dump de gaps do agente.
        let joined = spec.gaps.join("; ");
        let sref = crate::intrinsics::alloc_string(vm, joined)
            .map_err(|_| crate::err::vm_error("OOM", "string de gap"))?;
        put(vm, d, "rd_vgaps", Value::Obj(sref))?;
    }
    let _ = path;
    vm.gfx.objs.insert(d, crate::graphics::G::Vector(spec));
    Ok(Some(Value::Obj(d)))
}

pub(crate) fn value_of(vm: &Engine, id: i32) -> Result<ResolvedValue, VmExit> {
    if let Some(v) = framework_color(id as u32) {
        return Ok(v);
    }
    if let Some(v) = framework_id(id as u32) {
        return Ok(v);
    }
    if let Some(v) = framework_integer(id as u32) {
        return Ok(v);
    }
    let mut cur = id as u32;
    for _ in 0..8 {
        // Every hop may leave the app's table: `@color/x` → `@android:color/y`
        // is a framework reference that the APK's ARSC cannot resolve.
        if let Some(v) = framework_color(cur).or_else(|| framework_id(cur)) {
            return Ok(v);
        }
        match vm.resolve_resource_value(cur) {
            Ok(ResolvedValue::Reference(next)) => cur = next,
            Ok(v) => return Ok(v),
            Err(_) => return Err(not_found(id)),
        }
    }
    Err(not_found(id))
}

pub(crate) fn dimension_px(vm: &Engine, v: &ResolvedValue, id: i32) -> Result<f32, VmExit> {
    let d = device();
    let density = d.dpi as f32 / 160.0;
    Ok(match v {
        ResolvedValue::Dimension { value, unit } => match unit {
            ComplexUnit::Px => *value,
            ComplexUnit::Dip => value * density,
            ComplexUnit::Sp => value * density, // fontScale 1.0
            ComplexUnit::Pt => value * d.dpi as f32 / 72.0,
            ComplexUnit::In => value * d.dpi as f32,
            ComplexUnit::Mm => value * d.dpi as f32 / 25.4,
            _ => return Err(not_found(id)),
        },
        ResolvedValue::Integer(i) | ResolvedValue::Color(i) => *i as f32,
        ResolvedValue::Float(f) => *f,
        _ => {
            let _ = vm;
            return Err(not_found(id));
        }
    })
}

pub(crate) fn string_res(vm: &Engine, id: i32) -> Result<String, VmExit> {
    let resid = id as u32;
    if resid >> 24 == 0x01 {
        return framework_string(resid)
            .map(str::to_owned)
            .ok_or_else(|| not_found(id));
    }
    let dev = vm.resource_device_config();
    match vm
        .fw
        .resources
        .as_ref()
        .and_then(|a| a.arsc.as_ref())
        .and_then(|a| a.resolve_string_for(resid, &dev))
    {
        Some(t) => Ok(t),
        None => Err(not_found(id)),
    }
}

fn identifier(vm: &Engine, name: &str, def_type: Option<&str>, def_pkg: Option<&str>) -> i32 {
    let Some(arsc) = vm.fw.resources.as_ref().and_then(|a| a.arsc.as_ref()) else {
        return 0;
    };
    // "pkg:type/entry" | "type/entry" | "entry"
    let (pkg, rest) = match name.split_once(':') {
        Some((p, r)) => (Some(p), r),
        None => (def_pkg, name),
    };
    let (ty, entry) = match rest.split_once('/') {
        Some((t, e)) => (Some(t), e),
        None => (def_type, rest),
    };
    let Some(ty) = ty else { return 0 };
    let want = format!("@{ty}/{entry}");
    for p in &arsc.packages {
        if pkg.is_some_and(|n| n != p.name && n != "android" && !p.name.is_empty())
            && pkg != Some(p.name.as_str())
        {
            continue;
        }
        for id in p.resource_ids() {
            if p.resolve_name(id).as_deref() == Some(want.as_str()) {
                return id as i32;
            }
        }
    }
    0
}

fn apply_dimension_metrics(vm: &Engine, unit: i32, value: f32, metrics_ref: Option<ObjRef>) -> f32 {
    let metric = |field: &str| {
        metrics_ref
            .and_then(|metrics| vm.heap.get_field(metrics, field).ok())
            .and_then(|value| match value {
                Value::Float(number) => Some(number),
                Value::Double(number) => Some(number as f32),
                _ => None,
            })
            .unwrap_or_else(|| match field {
                "xdpi" | "ydpi" => device().dpi as f32,
                _ => device().dpi as f32 / 160.0,
            })
    };
    match unit {
        0 => value,                     // COMPLEX_UNIT_PX
        1 => value * metric("density"), // COMPLEX_UNIT_DIP
        2 => value * metric("scaledDensity"),
        3 => value * metric("xdpi") / 72.0,
        4 => value * metric("xdpi"),
        5 => value * metric("xdpi") / 25.4,
        _ => 0.0,
    }
}

// AOSP TypedValue.complexToFloat：bits 8..31 为带符号尾数，bits 4..5 为小数位档位。
fn complex_to_float(complex: i32) -> f32 {
    const RADIX_MULTS: [f32; 4] = [0.003_906_25, 3.051_758e-5, 1.192_092_9e-7, 4.656_613e-10];
    let mantissa = (complex as u32 & 0xFFFF_FF00) as i32;
    let radix = ((complex as u32 >> 4) & 0x3) as usize;
    mantissa as f32 * RADIX_MULTS[radix]
}

fn complex_to_dimension(vm: &Engine, data: i32, metrics_ref: Option<ObjRef>) -> f32 {
    let unit = data & 0xF;
    apply_dimension_metrics(vm, unit, complex_to_float(data), metrics_ref)
}

// AOSP TypedValue.complexToDimensionPixelSize：向远离零方向四舍五入，非零值至少保留 ±1px。
fn complex_to_dimension_pixel_size(vm: &Engine, data: i32, metrics_ref: Option<ObjRef>) -> i32 {
    let value = complex_to_dimension(vm, data, metrics_ref);
    let f = if value < 0.0 {
        value - 0.5
    } else {
        value + 0.5
    };
    let res = f as i32;
    if res != 0 {
        return res;
    }
    if value == 0.0 {
        return 0;
    }
    if value > 0.0 {
        1
    } else {
        -1
    }
}

// 将解码后的标量尺寸编码回 Android complex 格式，供 TypedValue.complexTo* 与 getDimension 复用。
fn encode_complex_dimension(value: f32, unit: ComplexUnit) -> i32 {
    let unit_bits = match unit {
        ComplexUnit::Px => 0u32,
        ComplexUnit::Dip => 1,
        ComplexUnit::Sp => 2,
        ComplexUnit::Pt => 3,
        ComplexUnit::In => 4,
        ComplexUnit::Mm => 5,
        _ => 0,
    };
    let i = (value.round() as i32).clamp(-8_388_608, 8_388_607);
    let (radix, mantissa) = if (i as f32 - value).abs() < 1e-4 {
        (0u32, i << 8)
    } else if (value * 128.0).abs() <= 8_388_607.0 {
        let m = (value * 128.0).round() as i32;
        (1u32, m << 8)
    } else {
        (0u32, i << 8)
    };
    ((mantissa as u32 & 0xFFFF_FF00) | (radix << 4) | unit_bits) as i32
}

fn fill_typed_value(vm: &mut Engine, tv: ObjRef, id: i32, v: &ResolvedValue) -> Result<(), VmExit> {
    // TypedValue.TYPE_*: STRING 3, FLOAT 4, DIMENSION 5, INT_DEC 16, BOOLEAN 18, INT_COLOR_ARGB8 28
    let (ty, data, string) = match v {
        ResolvedValue::Reference(id) => (1, *id as i32, None),
        ResolvedValue::Attribute(id) => (2, *id as i32, None),
        ResolvedValue::Str(t) => (3, 0, Some(t.clone())),
        ResolvedValue::Float(f) => (4, f.to_bits() as i32, None),
        ResolvedValue::Dimension { value, unit } => {
            (5, encode_complex_dimension(*value, *unit), None)
        }
        ResolvedValue::Integer(i) => (16, *i, None),
        // TYPE_INT_COLOR_ARGB8 (TypedValue.TYPE_FIRST_COLOR_INT)
        ResolvedValue::Color(i) => (28, *i, None),
        ResolvedValue::Boolean(b) => (18, *b as i32, None),
    };
    put(vm, tv, "type", Value::Int(ty))?;
    put(vm, tv, "data", Value::Int(data))?;
    put(vm, tv, "resourceId", Value::Int(id))?;
    put(vm, tv, "density", Value::Int(device().dpi as i32))?;
    let sv = match string {
        Some(t) => s(vm, t)?,
        None => Value::Null,
    };
    put(vm, tv, "string", sv)
}

fn typed_array(vm: &mut Engine, attrs: Option<&Value>) -> Result<Value, VmExit> {
    let n = match attrs {
        Some(Value::Obj(a)) => vm
            .heap
            .as_array_elems(*a)
            .map(|(e, _)| e.len())
            .unwrap_or(0),
        _ => 0,
    };
    let r = vm
        .heap
        .alloc_instance(TYPED_ARRAY.to_string(), Vec::new())?;
    put(vm, r, "rd_len", Value::Int(n as i32))?;
    Ok(Value::Obj(r))
}

fn parse_theme_id(raw: &str) -> Option<u32> {
    let raw = raw.strip_prefix('@').unwrap_or(raw);
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

// 沿 ContextWrapper 链收集由高到低的主题叠加栈，保证 ThemeOverlay 与 applyStyle 未覆盖的属性可回退到基主题。
fn theme_ids_for_context(vm: &Engine, context: ObjRef) -> Vec<u32> {
    let mut ids = Vec::new();
    let mut push_unique = |id: u32| {
        if id != 0 && !ids.contains(&id) {
            ids.push(id);
        }
    };
    let mut context = context;
    for _ in 0..16 {
        if let Some(Value::Obj(theme)) = vm.view_props.get(&(context, "ctx:theme".to_string())) {
            for id in theme_style_ids(vm, *theme) {
                push_unique(id);
            }
        } else if let Some(Value::Int(id)) = vm
            .view_props
            .get(&(context, "rd_theme_override".to_string()))
        {
            push_unique(*id as u32);
        }
        match vm.view_props.get(&(context, "ctx:mBase".to_string())) {
            Some(Value::Obj(base)) if *base != context => context = *base,
            _ => break,
        }
    }
    let Some(apk) = vm.fw.resources.as_ref() else {
        return ids;
    };
    if let Ok(class) = vm.heap.class_of(context) {
        if vm.cp.is_subtype(class, "Landroid/app/Activity;") {
            let name = class
                .trim_start_matches('L')
                .trim_end_matches(';')
                .replace('/', ".");
            if let Some(id) = apk
                .manifest
                .application
                .components
                .iter()
                .find(|component| component.class_name == name)
                .and_then(|component| component.theme.as_deref())
                .and_then(parse_theme_id)
            {
                push_unique(id);
            }
        }
    }
    if let Some(id) = apk.manifest.application.theme_res {
        push_unique(id);
    }
    ids
}

fn theme_style_ids(vm: &Engine, theme: ObjRef) -> Vec<u32> {
    let mut ids = Vec::new();
    if let Ok(Value::Obj(arr)) = vm.heap.get_field(theme, "rd_theme_stack") {
        if let Ok((elems, _)) = vm.heap.as_array_elems(arr) {
            for elem in elems {
                if let Ok(id) = elem.as_int() {
                    let id = id as u32;
                    if id != 0 && !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
    }
    if ids.is_empty() {
        if let Ok(Value::Int(id)) = vm.heap.get_field(theme, "rd_theme_id") {
            if id != 0 {
                ids.push(id as u32);
            }
        }
    }
    ids
}

fn write_theme_style_ids(vm: &mut Engine, theme: ObjRef, ids: &[u32]) -> Result<(), VmExit> {
    let top = ids.first().copied().unwrap_or(0) as i32;
    put(vm, theme, "rd_theme_id", Value::Int(top))?;
    let arr = vm.heap.alloc_array(ElemKind::Int, ids.len(), "[I")?;
    let elems: Vec<Value> = ids.iter().map(|&id| Value::Int(id as i32)).collect();
    *vm.heap.array_elems_mut(arr)? = elems;
    put(vm, theme, "rd_theme_stack", Value::Obj(arr))
}

pub(crate) fn style_attribute_in(
    vm: &Engine,
    styles: &[u32],
    attr_id: u32,
) -> Option<ResolvedValue> {
    let arsc = vm.fw.resources.as_ref()?.arsc.as_ref()?;
    arsc.resolve_theme_attribute(styles, None, attr_id)
}

fn obtain_styled_attributes(
    vm: &mut Engine,
    styles: &[u32],
    sig: &str,
    args: &[Value],
) -> Result<Value, VmExit> {
    let (set, attrs, explicit_style, def_style_attr, def_style_res) = match sig {
        "([I)Landroid/content/res/TypedArray;" => (None, args.first(), 0u32, 0u32, 0u32),
        "(I[I)Landroid/content/res/TypedArray;" => {
            let res_id = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0) as u32;
            (None, args.get(1), res_id, 0u32, 0u32)
        }
        "(Landroid/util/AttributeSet;[I)Landroid/content/res/TypedArray;" => {
            (args.first(), args.get(1), 0u32, 0u32, 0u32)
        }
        "(Landroid/util/AttributeSet;[III)Landroid/content/res/TypedArray;" => {
            let def_attr = args.get(2).and_then(|v| v.as_int().ok()).unwrap_or(0) as u32;
            let def_res = args.get(3).and_then(|v| v.as_int().ok()).unwrap_or(0) as u32;
            (args.first(), args.get(1), 0u32, def_attr, def_res)
        }
        _ => {
            let attrs = args
                .iter()
                .find(|v| matches!(v, Value::Obj(a) if vm.heap.as_array_elems(*a).is_ok()));
            (args.first(), attrs, 0u32, 0u32, 0u32)
        }
    };
    let ta = typed_array(vm, attrs)?;
    if let Value::Obj(t) = ta {
        // AOSP 约定：仅当 defStyleAttr 为 0 或在主题中未解析到样式时，才回退使用 defStyleRes。
        let style = if explicit_style != 0 {
            explicit_style
        } else if def_style_attr != 0 {
            match style_attribute_in(vm, styles, def_style_attr) {
                Some(ResolvedValue::Reference(style)) if style != 0 => style,
                _ => def_style_res,
            }
        } else {
            def_style_res
        };
        if style != 0 || !styles.is_empty() {
            let widget_style = (style != 0).then_some(style);
            crate::xml_res::fill_theme_typed_array(vm, t, attrs, styles, widget_style);
        }
        crate::xml_res::fill_typed_array(vm, t, set, attrs);
    }
    Ok(ta)
}

fn format_string(vm: &mut Engine, fmt: String, arr: &Value) -> Result<Value, VmExit> {
    let f = s(vm, fmt)?;
    vm.invoke_static(
        "Ljava/lang/String;",
        "format",
        "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;",
        &[f, arr.clone()],
    )
}

pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    Ok(Some(match (class, name, sig) {
        (TYPED_VALUE, "applyDimension", "(IFLandroid/util/DisplayMetrics;)F") => {
            let unit = args
                .first()
                .and_then(|value| value.as_int().ok())
                .unwrap_or(0);
            let value = args
                .get(1)
                .and_then(|value| value.as_float().ok())
                .unwrap_or(0.0);
            let metrics_ref = args.get(2).and_then(|value| value.as_ref().ok().flatten());
            Value::Float(apply_dimension_metrics(vm, unit, value, metrics_ref))
        }
        (TYPED_VALUE, "complexToFloat", "(I)F") => {
            let data = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
            Value::Float(complex_to_float(data))
        }
        (TYPED_VALUE, "complexToDimension", "(ILandroid/util/DisplayMetrics;)F") => {
            let data = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
            let metrics_ref = args.get(1).and_then(|v| v.as_ref().ok().flatten());
            Value::Float(complex_to_dimension(vm, data, metrics_ref))
        }
        (TYPED_VALUE, "complexToDimensionPixelSize", "(ILandroid/util/DisplayMetrics;)I") => {
            let data = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
            let metrics_ref = args.get(1).and_then(|v| v.as_ref().ok().flatten());
            Value::Int(complex_to_dimension_pixel_size(vm, data, metrics_ref))
        }
        (TYPED_VALUE, "complexToDimensionPixelOffset", "(ILandroid/util/DisplayMetrics;)I") => {
            let data = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
            let metrics_ref = args.get(1).and_then(|v| v.as_ref().ok().flatten());
            Value::Int(complex_to_dimension(vm, data, metrics_ref) as i32)
        }
        (RESOURCES, "getSystem", _) => Value::Obj(resources(vm)?),
        (LOCALE, "getDefault", "()Ljava/util/Locale;") => Value::Obj(default_locale(vm)?),
        // `Locale.getDefault(Category)`: o modelo tem um único locale padrão, então
        // as categorias (DISPLAY/FORMAT) devolvem o mesmo valor.
        (LOCALE, "getDefault", "(Ljava/util/Locale$Category;)Ljava/util/Locale;") => {
            Value::Obj(default_locale(vm)?)
        }
        (LOCALE, "setDefault", "(Ljava/util/Locale$Category;Ljava/util/Locale;)V") => {
            if let Some(Value::Obj(l)) = args.get(1) {
                vm.statics
                    .insert(("Lrd/Resources;".into(), "locale".into()), Value::Obj(*l));
            }
            Value::Null
        }
        (LOCALE, "setDefault", "(Ljava/util/Locale;)V") => {
            if let Some(Value::Obj(l)) = args.first() {
                vm.statics
                    .insert(("Lrd/Resources;".into(), "locale".into()), Value::Obj(*l));
            }
            Value::Null
        }
        (LOCALE, "forLanguageTag", _) => {
            let t = str_of(vm, args.first().unwrap_or(&Value::Null))
                .ok_or_else(|| exc("Ljava/lang/NullPointerException;", "languageTag"))?;
            let (l, c) = parse_tag(&t);
            Value::Obj(new_locale(vm, &l, &c, "")?)
        }
        (LOCALE_LIST, "getDefault" | "getAdjustedDefault", _) => {
            let l = default_locale(vm)?;
            Value::Obj(locale_list(vm, vec![Value::Obj(l)])?)
        }
        (LOCALE_LIST, "getEmptyLocaleList", _) => Value::Obj(locale_list(vm, Vec::new())?),
        (LOCALE_LIST, "forLanguageTags", _) => {
            let t = str_of(vm, args.first().unwrap_or(&Value::Null)).unwrap_or_default();
            let mut ls = Vec::new();
            for tag in t.split(',').filter(|x| !x.is_empty()) {
                let (l, c) = parse_tag(tag);
                ls.push(Value::Obj(new_locale(vm, &l, &c, "")?));
            }
            Value::Obj(locale_list(vm, ls)?)
        }
        _ => return Ok(None),
    }))
}

pub(crate) fn instance_intrinsic(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let int = |i: usize| args.get(i).and_then(|v| v.as_int().ok()).unwrap_or(0);
    match mref_class {
        ASSET_MANAGER => {
            return Ok(Some(match (name, sig) {
                ("<init>", "()V") => Value::Null,
                ("open", "(Ljava/lang/String;)Ljava/io/InputStream;")
                | ("open", "(Ljava/lang/String;I)Ljava/io/InputStream;") => {
                    // accessMode (UNKNOWN/RANDOM/STREAMING/BUFFER) all stream
                    // the same bytes; ByteArrayInputStream already supports
                    // mark/reset, which is what ACCESS_BUFFER asks for.
                    let file =
                        str_of(vm, args.first().unwrap_or(&Value::Null)).ok_or_else(|| {
                            exc("Ljava/lang/NullPointerException;", "fileName == null")
                        })?;
                    open_asset(vm, &file)?
                }
                ("openFd", "(Ljava/lang/String;)Landroid/content/res/AssetFileDescriptor;")
                | (
                    "openNonAssetFd",
                    "(Ljava/lang/String;)Landroid/content/res/AssetFileDescriptor;",
                ) => {
                    // Zip entries in a stock APK are deflated: no fd to hand
                    // out. AOSP throws the exact same typed error here.
                    return Err(exc(
                        FILE_NOT_FOUND,
                        "This file can not be opened as a file descriptor; it is probably compressed",
                    ));
                }
                ("list", "(Ljava/lang/String;)[Ljava/lang/String;") => {
                    let path = str_of(vm, args.first().unwrap_or(&Value::Null))
                        .ok_or_else(|| exc("Ljava/lang/NullPointerException;", "path == null"))?;
                    list_assets(vm, &path)?
                }
                ("close", "()V") => Value::Null,
                _ => return Ok(None),
            }));
        }
        RESOURCES => {
            return Ok(Some(match (name, sig) {
                ("getDrawable", "(I)Landroid/graphics/drawable/Drawable;")
                | (
                    "getDrawable",
                    "(ILandroid/content/res/Resources$Theme;)Landroid/graphics/drawable/Drawable;",
                ) => {
                    let id = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
                    let theme = args
                        .get(1)
                        .and_then(|v| v.as_ref().ok().flatten())
                        .map(|t| theme_style_ids(vm, t))
                        .unwrap_or_default();
                    drawable_of_resid_with_theme(vm, id, &theme)?
                }
                ("getDisplayMetrics", _) => Value::Obj(metrics(vm)?),
                ("getConfiguration", _) => Value::Obj(configuration(vm)?),
                ("getAssets", "()Landroid/content/res/AssetManager;") => {
                    Value::Obj(asset_manager(vm)?)
                }
                ("getString", "(I)Ljava/lang/String;")
                | ("getText", "(I)Ljava/lang/CharSequence;") => {
                    let t = string_res(vm, int(0))?;
                    s(vm, t)?
                }
                ("getText", "(ILjava/lang/CharSequence;)Ljava/lang/CharSequence;") => {
                    match string_res(vm, int(0)) {
                        Ok(t) => s(vm, t)?,
                        Err(_) => args.get(1).cloned().unwrap_or(Value::Null),
                    }
                }
                ("getString", "(I[Ljava/lang/Object;)Ljava/lang/String;") => {
                    let t = string_res(vm, int(0))?;
                    format_string(vm, t, &args[1])?
                }
                ("getDimension", "(I)F") => {
                    let v = value_of(vm, int(0))?;
                    Value::Float(dimension_px(vm, &v, int(0))?)
                }
                ("getDimensionPixelSize", "(I)I") => {
                    // AOSP: round, and never 0 for a non-zero value
                    let v = value_of(vm, int(0))?;
                    let f = dimension_px(vm, &v, int(0))?;
                    let r = (f + 0.5).floor() as i32;
                    Value::Int(if r == 0 && f != 0.0 {
                        if f > 0.0 {
                            1
                        } else {
                            -1
                        }
                    } else {
                        r
                    })
                }
                ("getDimensionPixelOffset", "(I)I") => {
                    let v = value_of(vm, int(0))?;
                    Value::Int(dimension_px(vm, &v, int(0))? as i32)
                }
                ("getDrawable", _) => {
                    // Color resources become a ColorDrawable carrying the
                    // colour; anything else is a plain Drawable state
                    // object (XML drawable rasterization is handled by
                    // the layout inflater path, not Resources).
                    match value_of(vm, int(0))? {
                        ResolvedValue::Integer(i) | ResolvedValue::Color(i) => {
                            let d = vm.heap.alloc_instance(
                                "Landroid/graphics/drawable/ColorDrawable;".to_string(),
                                vec![("rd_color".to_string(), Value::Int(i))],
                            )?;
                            Value::Obj(d)
                        }
                        _ => Value::Obj(vm.heap.alloc_instance(
                            "Landroid/graphics/drawable/Drawable;".to_string(),
                            Vec::new(),
                        )?),
                    }
                }
                ("getColorStateList", "(I)Landroid/content/res/ColorStateList;")
                | (
                    "getColorStateList",
                    "(ILandroid/content/res/Resources$Theme;)Landroid/content/res/ColorStateList;",
                ) => {
                    let theme = args
                        .get(1)
                        .and_then(|v| v.as_ref().ok().flatten())
                        .map(|t| theme_style_ids(vm, t))
                        .unwrap_or_default();
                    color_state_list_of(vm, int(0), &theme)?
                }
                ("getInteger", "(I)I") | ("getColor", _) => match value_of(vm, int(0))? {
                    ResolvedValue::Integer(i) | ResolvedValue::Color(i) => Value::Int(i),
                    _ => return Err(not_found(int(0))),
                },
                ("getBoolean", "(I)Z") => match value_of(vm, int(0))? {
                    ResolvedValue::Boolean(b) => Value::Int(b as i32),
                    ResolvedValue::Integer(i) | ResolvedValue::Color(i) => {
                        Value::Int((i != 0) as i32)
                    }
                    _ => return Err(not_found(int(0))),
                },
                ("getFloat", "(I)F") => match value_of(vm, int(0))? {
                    ResolvedValue::Float(f) => Value::Float(f),
                    _ => return Err(not_found(int(0))),
                },
                ("getValue", "(ILandroid/util/TypedValue;Z)V") => {
                    let v = value_of(vm, int(0))?;
                    if let Some(Value::Obj(tv)) = args.get(1) {
                        fill_typed_value(vm, *tv, int(0), &v)?;
                    }
                    Value::Null
                }
                ("getIdentifier", _) => {
                    let n = str_of(vm, &args[0]).unwrap_or_default();
                    let t = str_of(vm, args.get(1).unwrap_or(&Value::Null));
                    let p = str_of(vm, args.get(2).unwrap_or(&Value::Null));
                    Value::Int(identifier(vm, &n, t.as_deref(), p.as_deref()))
                }
                ("getResourceName", _)
                | ("getResourceEntryName", _)
                | ("getResourceTypeName", _)
                | ("getResourcePackageName", _) => {
                    let id = int(0) as u32;
                    let Some(arsc) = vm.fw.resources.as_ref().and_then(|a| a.arsc.as_ref()) else {
                        return Err(not_found(id as i32));
                    };
                    let (Some(nm), Some(p)) = (arsc.resolve_name(id), arsc.package_for(id)) else {
                        return Err(not_found(id as i32));
                    };
                    let pkg = p.name.clone();
                    let (ty, entry) = nm
                        .trim_start_matches('@')
                        .split_once('/')
                        .map(|(a, b)| (a.to_string(), b.to_string()))
                        .unwrap_or_default();
                    let out = match name {
                        "getResourceName" => format!("{pkg}:{ty}/{entry}"),
                        "getResourceEntryName" => entry,
                        "getResourceTypeName" => ty,
                        _ => pkg,
                    };
                    s(vm, out)?
                }
                ("newTheme", _) => {
                    Value::Obj(vm.heap.alloc_instance(THEME.to_string(), Vec::new())?)
                }
                ("obtainAttributes", _) => {
                    let ta = typed_array(vm, args.get(1))?;
                    if let Value::Obj(t) = ta {
                        crate::xml_res::fill_typed_array(vm, t, args.first(), args.get(1));
                    }
                    ta
                }
                ("obtainTypedArray", _) => typed_array(vm, args.get(1))?,
                ("updateConfiguration", _) | ("flushLayoutCache", _) => Value::Null,
                _ => return Ok(None),
            }));
        }
        THEME => {
            return Ok(Some(match name {
                "resolveAttribute" => {
                    let styles = theme_style_ids(vm, recv);
                    let attr_id = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0) as u32;
                    let Some(mut value) = style_attribute_in(vm, &styles, attr_id) else {
                        return Ok(Some(Value::Int(0)));
                    };
                    let Some(Value::Obj(out)) = args.get(1) else {
                        return Err(exc(
                            "Ljava/lang/NullPointerException;",
                            "Theme.resolveAttribute outValue == null",
                        ));
                    };
                    let resolve_refs = args.get(2).and_then(|v| v.as_int().ok()).unwrap_or(0) != 0;
                    // AOSP: with resolveRefs, a reference value is followed and
                    // `resourceId` is the referenced resource (SplashScreen reads
                    // `postSplashScreenTheme` this way to call setTheme).
                    // resourceId: the reference the value came from (0 when it did not come
                    // from one, never the attribute id). Taken before resolveRefs follows it.
                    let referenced = match &value {
                        ResolvedValue::Reference(r) => *r as i32,
                        _ => 0,
                    };
                    if resolve_refs {
                        if let ResolvedValue::Reference(id) = &value {
                            value =
                                value_of(vm, *id as i32).unwrap_or(ResolvedValue::Reference(*id));
                        }
                    }
                    fill_typed_value(vm, *out, referenced, &value)?;
                    Value::Int(1)
                }
                "obtainStyledAttributes" => {
                    let styles = theme_style_ids(vm, recv);
                    obtain_styled_attributes(vm, &styles, sig, args)?
                }
                "applyStyle" => {
                    let style = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0) as u32;
                    let force = args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0) != 0;
                    if style != 0 {
                        let mut ids = theme_style_ids(vm, recv);
                        if force {
                            ids.retain(|&id| id != style);
                            ids.insert(0, style);
                        } else if !ids.contains(&style) {
                            ids.push(style);
                        }
                        write_theme_style_ids(vm, recv, &ids)?;
                    }
                    Value::Null
                }
                "setTo" => {
                    if let Some(Value::Obj(source)) = args.first() {
                        let ids = theme_style_ids(vm, *source);
                        write_theme_style_ids(vm, recv, &ids)?;
                    }
                    Value::Null
                }
                "rebase" => Value::Null,
                "getResources" => Value::Obj(resources(vm)?),
                "getChangingConfigurations" => Value::Int(0),
                _ => return Ok(None),
            }));
        }
        TYPED_ARRAY => {
            let def = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
            return Ok(Some(match name {
                "hasValue" | "hasValueOrEmpty" => Value::Int(0),
                "length" => get(vm, recv, "rd_len"),
                "getIndexCount" | "getChangingConfigurations" | "getType" => Value::Int(0),
                "getIndex" => Value::Int(0),
                "getResources" => Value::Obj(resources(vm)?),
                "getBoolean"
                | "getInt"
                | "getInteger"
                | "getFloat"
                | "getColor"
                | "getResourceId"
                | "getDimensionPixelSize"
                | "getDimensionPixelOffset"
                | "getDimension"
                | "getFraction"
                | "getLayoutDimension"
                | "getSourceResourceId" => {
                    // (index, default) — getFraction(index, base, pbase, default); getLayoutDimension(index, name|default)
                    let last = args.len().saturating_sub(1);
                    if name == "getLayoutDimension" && sig.contains("Ljava/lang/String;") {
                        return Err(exc(
                            "Ljava/lang/UnsupportedOperationException;",
                            "attribute not specified",
                        ));
                    }
                    def(last)
                }
                "getString"
                | "getText"
                | "getNonResourceString"
                | "getDrawable"
                | "getColorStateList"
                | "getFont"
                | "peekValue"
                | "getTextArray"
                | "getPositionDescription" => Value::Null,
                "getValue" => Value::Int(0),
                "recycle" | "close" => Value::Null,
                _ => return Ok(None),
            }));
        }
        CONFIG => {
            return Ok(Some(match (name, sig) {
                ("<init>", "()V") => Value::Null,
                ("<init>", "(Landroid/content/res/Configuration;)V") | ("setTo", _) => {
                    if let Some(Value::Obj(o)) = args.first() {
                        for f in CONFIG_FIELDS {
                            let v = get(vm, *o, f);
                            put(vm, recv, f, v)?;
                        }
                    }
                    Value::Null
                }
                ("updateFrom", _) | ("diff", _) => {
                    let Some(Value::Obj(o)) = args.first().cloned() else {
                        return Ok(Some(Value::Int(0)));
                    };
                    let mut changed = 0i32;
                    for (i, f) in CONFIG_FIELDS.iter().enumerate() {
                        let (a, b) = (get(vm, recv, f), get(vm, o, f));
                        if !crate::arrays::obj_equals(vm, &a, &b)? {
                            changed |= 1 << (i % 31);
                            if name == "updateFrom" {
                                put(vm, recv, f, b)?;
                            }
                        }
                    }
                    Value::Int(changed)
                }
                ("equals", _) => {
                    let Some(Value::Obj(o)) = args.first().cloned() else {
                        return Ok(Some(Value::Int(0)));
                    };
                    let mut eq = true;
                    for f in CONFIG_FIELDS {
                        let (a, b) = (get(vm, recv, f), get(vm, o, f));
                        if !crate::arrays::obj_equals(vm, &a, &b)? {
                            eq = false;
                            break;
                        }
                    }
                    Value::Int(eq as i32)
                }
                ("hashCode", "()I") => {
                    let mut h = 17i32;
                    for f in [
                        "fontScale",
                        "densityDpi",
                        "screenWidthDp",
                        "screenHeightDp",
                        "uiMode",
                        "orientation",
                    ] {
                        let v = match get(vm, recv, f) {
                            Value::Int(i) => i,
                            Value::Float(x) => x.to_bits() as i32,
                            _ => 0,
                        };
                        h = h.wrapping_mul(31).wrapping_add(v);
                    }
                    Value::Int(h)
                }
                ("getLocales", _) => {
                    if let Value::Obj(l) = get(vm, recv, "rd_locales") {
                        Value::Obj(l)
                    } else {
                        let loc = match get(vm, recv, "locale") {
                            Value::Obj(l) => l,
                            _ => default_locale(vm)?,
                        };
                        Value::Obj(locale_list(vm, vec![Value::Obj(loc)])?)
                    }
                }
                ("setLocale", _) => {
                    let l = args.first().cloned().unwrap_or(Value::Null);
                    put(vm, recv, "locale", l)?;
                    put(vm, recv, "rd_locales", Value::Null)?;
                    Value::Null
                }
                ("setLocales", _) => {
                    let ll = args.first().cloned().unwrap_or(Value::Null);
                    if let Value::Obj(l) = ll {
                        let first = locale_list_items(vm, l)
                            .first()
                            .cloned()
                            .unwrap_or(Value::Null);
                        put(vm, recv, "locale", first)?;
                    }
                    put(vm, recv, "rd_locales", ll)?;
                    Value::Null
                }
                ("isNightModeActive", _) => {
                    let ui = get(vm, recv, "uiMode").as_int().unwrap_or(0);
                    Value::Int(((ui & 0x30) == 0x20) as i32)
                }
                ("getLayoutDirection", _) => Value::Int(0),
                ("isScreenRound", _) | ("isScreenWideColorGamut", _) | ("isScreenHdr", _) => {
                    Value::Int(0)
                }
                ("isLayoutSizeAtLeast", _) => Value::Int((int(0) <= 2) as i32),
                _ => return Ok(None),
            }));
        }
        DM => {
            return Ok(match (name, sig) {
                ("<init>", "()V") => Some(Value::Null),
                ("setToDefaults", _) | ("setTo", _) => {
                    let src = match args.first() {
                        Some(Value::Obj(o)) => *o,
                        _ => metrics(vm)?,
                    };
                    for f in [
                        "density",
                        "scaledDensity",
                        "densityDpi",
                        "widthPixels",
                        "heightPixels",
                        "xdpi",
                        "ydpi",
                    ] {
                        let v = get(vm, src, f);
                        put(vm, recv, f, v)?;
                    }
                    Some(Value::Null)
                }
                _ => None,
            });
        }
        TYPED_VALUE => {
            return Ok(match (name, sig) {
                ("<init>", "()V") => Some(Value::Null),
                ("getDimension", "(Landroid/util/DisplayMetrics;)F") => {
                    let data = get(vm, recv, "data").as_int().unwrap_or(0);
                    let metrics_ref = args.first().and_then(|v| v.as_ref().ok().flatten());
                    Some(Value::Float(complex_to_dimension(vm, data, metrics_ref)))
                }
                ("getFloat", "()F") => Some(Value::Float(f32::from_bits(
                    get(vm, recv, "data").as_int().unwrap_or(0) as u32,
                ))),
                ("coerceToString", _) => Some(get(vm, recv, "string")),
                _ => None,
            });
        }
        LOCALE => {
            return Ok(Some(match (name, sig) {
                ("<init>", _) => {
                    let p: Vec<String> = args
                        .iter()
                        .map(|a| str_of(vm, a).unwrap_or_default())
                        .collect();
                    let (l, c, v) = (
                        p.first().cloned().unwrap_or_default(),
                        p.get(1).cloned().unwrap_or_default(),
                        p.get(2).cloned().unwrap_or_default(),
                    );
                    let (l, c) = (s(vm, l.to_lowercase())?, s(vm, c.to_uppercase())?);
                    put(vm, recv, "rd_lang", l)?;
                    put(vm, recv, "rd_country", c)?;
                    let v = s(vm, v)?;
                    put(vm, recv, "rd_variant", v)?;
                    Value::Null
                }
                ("getLanguage", _) => {
                    let (l, _, _) = locale_parts(vm, recv);
                    s(vm, l)?
                }
                ("getCountry", _) => {
                    let (_, c, _) = locale_parts(vm, recv);
                    s(vm, c)?
                }
                ("getVariant", _) => {
                    let (_, _, v) = locale_parts(vm, recv);
                    s(vm, v)?
                }
                ("toLanguageTag", _) => {
                    let t = language_tag(vm, recv);
                    s(vm, t)?
                }
                ("toString", _) => {
                    let (l, c, v) = locale_parts(vm, recv);
                    let mut t = l;
                    if !c.is_empty() || !v.is_empty() {
                        t.push('_');
                        t.push_str(&c);
                    }
                    if !v.is_empty() {
                        t.push('_');
                        t.push_str(&v);
                    }
                    s(vm, t)?
                }
                ("equals", _) => match args.first() {
                    Some(Value::Obj(o))
                        if vm.heap.class_of(*o).map(|c| c == LOCALE).unwrap_or(false) =>
                    {
                        Value::Int((locale_parts(vm, recv) == locale_parts(vm, *o)) as i32)
                    }
                    _ => Value::Int(0),
                },
                ("hashCode", _) => {
                    let t = language_tag(vm, recv);
                    Value::Int(
                        t.encode_utf16()
                            .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)),
                    )
                }
                _ => return Ok(None),
            }));
        }
        LOCALE_LIST => {
            let items = locale_list_items(vm, recv);
            return Ok(Some(match (name, sig) {
                ("<init>", "([Ljava/util/Locale;)V") => {
                    let ls = match args.first() {
                        Some(Value::Obj(a)) => vm.heap.as_array_elems(*a)?.0.to_vec(),
                        _ => Vec::new(),
                    };
                    let arr =
                        crate::arrays::new_array(vm, "[Ljava/util/Locale;", ElemKind::Obj, ls)?;
                    put(vm, recv, "rd_locales", arr)?;
                    Value::Null
                }
                ("get", "(I)Ljava/util/Locale;") => {
                    items.get(int(0) as usize).cloned().unwrap_or(Value::Null)
                }
                ("size", _) => Value::Int(items.len() as i32),
                ("isEmpty", _) => Value::Int(items.is_empty() as i32),
                ("toLanguageTags", _) => {
                    let tags: Vec<String> = items
                        .iter()
                        .filter_map(|v| {
                            if let Value::Obj(l) = v {
                                Some(language_tag(vm, *l))
                            } else {
                                None
                            }
                        })
                        .collect();
                    s(vm, tags.join(","))?
                }
                ("indexOf", _) => {
                    let mut idx = -1;
                    for (i, it) in items.iter().enumerate() {
                        if let (Value::Obj(a), Some(Value::Obj(b))) = (it, args.first()) {
                            if locale_parts(vm, *a) == locale_parts(vm, *b) {
                                idx = i as i32;
                                break;
                            }
                        }
                    }
                    Value::Int(idx)
                }
                _ => return Ok(None),
            }));
        }
        _ => {}
    }
    // View.getResources
    if name == "getResources" && sig == "()Landroid/content/res/Resources;" {
        if vm.cp.is_subtype(recv_class, "Landroid/content/Context;")
            || vm.cp.is_subtype(recv_class, "Landroid/view/View;")
            || matches!(
                vm.fw.get(recv),
                Some(crate::framework::HostObj::View { .. })
            )
        {
            return Ok(Some(Value::Obj(resources(vm)?)));
        }
        return Ok(None);
    }
    // the Context family, whatever class the method ref names
    if !matches!(
        name,
        "getTheme"
            | "setTheme"
            | "obtainStyledAttributes"
            | "getMainLooper"
            | "getBaseContext"
            | "isRestricted"
            | "isDeviceProtectedStorage"
            | "getAttributionTag"
            | "getAttributionSource"
            | "isUiContext"
            | "getAssets"
            | "getApplicationInfo"
            | "getText"
            | "getString"
            | "getColor"
            | "getColorStateList"
            | "getDrawable"
            | "getResources"
    ) || !vm.cp.is_subtype(recv_class, "Landroid/content/Context;")
    {
        return Ok(None);
    }
    Ok(Some(match (name, sig) {
        // `Context.getDrawable(int)` (API 21+) é `getResources().getDrawable(id,
        // getTheme())`. Cores viram `ColorDrawable` (o modelo de
        // `android_drawable.rs`); arquivos (vetor/PNG) **não** são rasterizados
        // aqui, e isso vira gap ESTRUTURADO com o caminho do recurso, em vez de
        // um null silencioso (o Android real nunca devolve null: lança
        // `Resources.NotFoundException`).
        ("getDrawable", "(I)Landroid/graphics/drawable/Drawable;") => {
            let id = match args.first() {
                Some(Value::Int(v)) => *v,
                _ => {
                    return Err(crate::err::vm_error("INVALID_ARG", "getDrawable sem resid").into())
                }
            };
            let theme = theme_ids_for_context(vm, recv);
            drawable_of_resid_with_theme(vm, id, &theme)?
        }

        ("getTheme", _) => {
            let key = (recv, "ctx:theme".to_string());
            let theme = match vm.view_props.get(&key) {
                Some(Value::Obj(t)) => *t,
                _ => {
                    // 须在写入 ctx:theme 之前采集主题栈，否则空对象会遮蔽先前的 setTheme 覆盖值。
                    let ids = theme_ids_for_context(vm, recv);
                    let t = vm
                        .heap
                        .alloc_instance(THEME.to_string(), Vec::new())
                        .map_err(crate::err::oom_throwable)?;
                    write_theme_style_ids(vm, t, &ids)?;
                    vm.view_props.insert(key, Value::Obj(t));
                    t
                }
            };
            Value::Obj(theme)
        }
        ("setTheme", _) => {
            let style = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
            vm.view_props
                .insert((recv, "rd_theme_override".to_string()), Value::Int(style));
            let key = (recv, "ctx:theme".to_string());
            if let Some(Value::Obj(theme)) = vm.view_props.remove(&key) {
                let ids = theme_ids_for_context(vm, recv);
                vm.view_props.insert(key, Value::Obj(theme));
                write_theme_style_ids(vm, theme, &ids)?;
            }
            Value::Null
        }
        ("obtainStyledAttributes", _) => {
            let styles = theme_ids_for_context(vm, recv);
            obtain_styled_attributes(vm, &styles, sig, args)?
        }
        ("getMainLooper", _) => Value::Obj(vm.main_looper_obj()?),
        ("getAssets", _) => Value::Obj(asset_manager(vm)?),
        // APK-Tester ladder follow-up: the short route the LadderActivity uses
        // (`ApplicationInfo appInfo = getApplicationInfo()`), same object the
        // PackageManager serves for the own package (minSdk/targetSdk come from
        // the attached APK manifest).
        ("getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;") => {
            Value::Obj(crate::android_pm::context_app_info(vm)?)
        }
        // ContextWrapper with no attached base: the platform ContextImpl
        // (not a ContextWrapper, so unwrap loops terminate)
        ("getBaseContext", _) => Value::Obj(crate::intrinsics::context_impl(vm)?),
        ("isRestricted", _) => Value::Int(0),
        // App comum: o contexto não é o de armazenamento protegido do device.
        ("isDeviceProtectedStorage", _) => Value::Int(0),
        ("getAttributionTag", _) => Value::Null,
        // API 31 `Context.isUiContext()`: true for the UI context family
        // (Activity, ContextThemeWrapper and their app subclasses), false for
        // Application/Service/ContextImpl. Compose checks it before creating
        // window/recomposer resources, so it must not be a blind constant.
        ("isUiContext", "()Z") => Value::Int(i32::from(
            vm.cp.is_subtype(recv_class, "Landroid/app/Activity;")
                || vm
                    .cp
                    .is_subtype(recv_class, "Landroid/view/ContextThemeWrapper;"),
        )),
        ("getAttributionSource", "()Landroid/content/AttributionSource;") => {
            match get(vm, recv, "mAttributionSource") {
                value @ Value::Obj(_) => value,
                _ => {
                    let source = vm.heap.alloc_instance(
                        "Landroid/content/AttributionSource;".to_string(),
                        Vec::new(),
                    )?;
                    put(vm, recv, "mAttributionSource", Value::Obj(source))?;
                    Value::Obj(source)
                }
            }
        }
        ("getText", "(I)Ljava/lang/CharSequence;") | ("getString", "(I)Ljava/lang/String;") => {
            let t = string_res(vm, int(0))?;
            s(vm, t)?
        }
        ("getString", "(I[Ljava/lang/Object;)Ljava/lang/String;") => {
            let t = string_res(vm, int(0))?;
            format_string(vm, t, &args[1])?
        }
        ("getColorStateList", "(I)Landroid/content/res/ColorStateList;") => {
            let theme = theme_ids_for_context(vm, recv);
            color_state_list_of(vm, int(0), &theme)?
        }
        ("getColor", "(I)I") => match value_of(vm, int(0))? {
            ResolvedValue::Integer(i) | ResolvedValue::Color(i) => Value::Int(i),
            _ => return Err(not_found(int(0))),
        },
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::{parse_tag, Engine, Value};
    use rd_testsupport::apkfix::{build_apk, ArscFix};

    #[test]
    fn widget_text_appearance_uses_the_active_theme() {
        use crate::heap::ElemKind;
        use rd_testsupport::apkfix::{build_apk_themed, ArscVal};

        let mut arsc = ArscFix::new();
        let style_attr = arsc.add_attr("buttonStyle");
        let appearance = arsc.add_attr("textAppearanceButton");
        let missing = arsc.add_attr("missingAppearance");
        let enforce = arsc.add_attr("enforceTextAppearance");
        let normal = arsc.add_style("Normal", 0, vec![]);
        let accent = arsc.add_style("Accent", 0, vec![]);
        let items = vec![
            (0x0101_0034, ArscVal::Attr(appearance)),
            (enforce, ArscVal::Bool(true)),
        ];
        let button = arsc.add_style("Button", 0, items);
        let unresolved = vec![(0x0101_0034, ArscVal::Attr(missing))];
        let broken = arsc.add_style("MissingAppearance", button, unresolved);
        let base = arsc.add_style(
            "Base",
            0,
            vec![
                (style_attr, ArscVal::Ref(button)),
                (appearance, ArscVal::Ref(normal)),
            ],
        );
        let overlay = arsc.add_style("Overlay", 0, vec![(appearance, ArscVal::Ref(accent))]);
        let apk = build_apk_themed("com.test", "LMain;", arsc.build(), vec![], base);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let ctx = "Landroid/content/Context;";
        let context = vm.heap.alloc_instance(ctx.into(), vec![]).unwrap();
        let attrs = vm.heap.alloc_array(ElemKind::Int, 2, "[I").unwrap();
        let ids = vec![Value::Int(0x0101_0034), Value::Int(enforce as i32)];
        *vm.heap.array_elems_mut(attrs).unwrap() = ids;
        let read = |vm: &mut Engine, attr: u32, res: u32| {
            let sig = "(Landroid/util/AttributeSet;[III)Landroid/content/res/TypedArray;";
            let args = [
                Value::Null,
                Value::Obj(attrs),
                Value::Int(attr as i32),
                Value::Int(res as i32),
            ];
            let ta = vm
                .invoke_instance(context, "obtainStyledAttributes", sig, &args)
                .unwrap();
            let ta = ta.as_ref().unwrap().unwrap();
            let flag = [Value::Int(1), Value::Int(0)];
            let enabled = vm.invoke_instance(ta, "getBoolean", "(IZ)Z", &flag);
            assert_eq!(enabled.unwrap(), Value::Int(1));
            let args = [Value::Int(0), Value::Int(-1)];
            vm.invoke_instance(ta, "getResourceId", "(II)I", &args)
                .unwrap()
        };
        assert_eq!(read(&mut vm, 0, button), Value::Int(normal as i32));
        let args = [Value::Int(overlay as i32)];
        vm.invoke_instance(context, "setTheme", "(I)V", &args)
            .unwrap();
        assert_eq!(read(&mut vm, style_attr, 0), Value::Int(accent as i32));
        assert_eq!(read(&mut vm, 0, broken), Value::Int(-1));
    }

    #[test]
    fn layer_list_draws_in_order_and_recenters_the_inset_vector() {
        use crate::graphics::OpK;
        use rd_testsupport::apkfix::{a, build_axml, AxNode, AxVal};

        let mut arsc = ArscFix::new();
        let background = arsc.add_color("background", 0xff12_3456);
        let icon = arsc.add_file("drawable", "icon");
        let layers = arsc.add_file("drawable", "layers");
        let path = vec![
            a(true, "fillColor", AxVal::Int(-1)),
            a(true, "pathData", AxVal::Str("M0,0 L10,0 L10,10".into())),
        ];
        let viewport = vec![
            a(true, "viewportWidth", AxVal::Int(10)),
            a(true, "viewportHeight", AxVal::Int(10)),
        ];
        let path = AxNode::new("path", path, vec![]);
        let vector = AxNode::new("vector", viewport, vec![path]);
        let fill = a(true, "drawable", AxVal::Ref(background));
        let front = vec![
            a(true, "drawable", AxVal::Ref(icon)),
            a(true, "gravity", AxVal::Int(0x11)),
            a(true, "width", AxVal::Dim { raw: 20 << 8 }),
            a(true, "height", AxVal::Dim { raw: 10 << 8 }),
            a(true, "left", AxVal::Dim { raw: 4 << 8 }),
            a(true, "bottom", AxVal::Dim { raw: 2 << 8 }),
        ];
        let items = vec![
            AxNode::new("item", vec![fill], vec![]),
            AxNode::new("item", front, vec![]),
        ];
        let list = AxNode::new("layer-list", vec![], items);
        let extras = vec![
            ("res/drawable/icon.xml", build_axml(&vector)),
            ("res/drawable/layers.xml", build_axml(&list)),
        ];
        let apk = build_apk("com.test", "LMain;", arsc.build(), extras);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let ctx = "Landroid/content/Context;";
        let context = vm.heap.alloc_instance(ctx.into(), vec![]).unwrap();
        let sig = "(I)Landroid/graphics/drawable/Drawable;";
        let args = [Value::Int(layers as i32)];
        let result = vm.invoke_instance(context, "getDrawable", sig, &args);
        let d = result.unwrap().as_ref().unwrap().unwrap();
        let count = vm.invoke_instance(d, "getNumberOfLayers", "()I", &[]);
        assert_eq!(count.unwrap(), Value::Int(2));
        let width = vm.invoke_instance(d, "getIntrinsicWidth", "()I", &[]);
        assert_eq!(width.unwrap(), Value::Int(24));
        let height = vm.invoke_instance(d, "getIntrinsicHeight", "()I", &[]);
        assert_eq!(height.unwrap(), Value::Int(12));
        let min_w = vm.invoke_instance(d, "getMinimumWidth", "()I", &[]);
        assert_eq!(min_w.unwrap(), Value::Int(24));
        let min_h = vm.invoke_instance(d, "getMinimumHeight", "()I", &[]);
        assert_eq!(min_h.unwrap(), Value::Int(12));
        let canvas = vm.begin_frame_canvas(100, 100).unwrap();
        let draw = "(Landroid/graphics/Canvas;)V";
        for (rect, x, y) in [([10, 20, 90, 80], 42.0, 44.0), ([0, 0, 60, 40], 22.0, 14.0)] {
            let args = rect.map(Value::Int);
            vm.invoke_instance(d, "setBounds", "(IIII)V", &args)
                .unwrap();
            let start = vm.gfx.frame.len();
            vm.invoke_instance(d, "draw", draw, &[Value::Obj(canvas)])
                .unwrap();
            let ops = &vm.gfx.frame[start..];
            assert_eq!(ops.len(), 2);
            let OpK::Rect(l, t, r, b) = &ops[0].k else {
                panic!("expected background rectangle");
            };
            assert_eq!([*l, *t, *r, *b], rect.map(|v| v as f32));
            assert_eq!(ops[0].p.argb, 0xff12_3456);
            let OpK::Path(points, _) = &ops[1].k else {
                panic!("expected foreground vector");
            };
            assert_eq!(ops[1].p.argb, 0xffff_ffff);
            assert_eq!(points[0], [(x, y), (x + 20.0, y), (x + 20.0, y + 10.0)]);
        }
    }

    #[test]
    fn context_color_state_list_resolves_theme_attrs_alpha_and_first_get_theme_override() {
        use crate::heap::ElemKind;
        use rd_testsupport::apkfix::{a, build_apk_themed, build_axml, ArscVal, AxNode, AxVal};

        let mut arsc = ArscFix::new();
        let on_primary = arsc.add_attr("colorOnPrimary");
        let on_surface = arsc.add_attr("colorOnSurface");
        let white = arsc.add_color("white", 0xFFFF_FFFF);
        let black = arsc.add_color("black", 0xFF00_0000);
        let accent = arsc.add_color("accent", 0xFF11_2233);
        let ripple_alpha = arsc.add_dimen_float_sdk("ripple_alpha", 0.48, 0);
        arsc.add_dimen_float_sdk("ripple_alpha", 0.24, 28);
        let base_theme = arsc.add_style(
            "Base",
            0,
            vec![
                (on_primary, ArscVal::Ref(white)),
                (on_surface, ArscVal::Ref(black)),
            ],
        );
        let overlay = arsc.add_style("Overlay", 0, vec![(on_primary, ArscVal::Ref(accent))]);
        let btn_sel = arsc.add_file("color", "btn_text");
        let ripple_sel = arsc.add_file("color", "btn_ripple");
        let missing_attr = arsc.add_attr("missingColor");
        let bad_sel = arsc.add_file("color", "bad_attr");
        let btn_xml = build_axml(&AxNode::new(
            "selector",
            vec![],
            vec![
                AxNode::new(
                    "item",
                    vec![
                        a(true, "state_enabled", AxVal::Bool(true)),
                        a(true, "color", AxVal::Attr(on_primary)),
                    ],
                    vec![],
                ),
                AxNode::new(
                    "item",
                    vec![
                        a(true, "color", AxVal::Attr(on_surface)),
                        a(true, "alpha", AxVal::Float(0.38)),
                    ],
                    vec![],
                ),
            ],
        ));
        let ripple_xml = build_axml(&AxNode::new(
            "selector",
            vec![],
            vec![AxNode::new(
                "item",
                vec![
                    a(true, "color", AxVal::Attr(on_primary)),
                    a(true, "alpha", AxVal::Ref(ripple_alpha)),
                ],
                vec![],
            )],
        ));
        let bad_xml = build_axml(&AxNode::new(
            "selector",
            vec![],
            vec![AxNode::new(
                "item",
                vec![a(true, "color", AxVal::Attr(missing_attr))],
                vec![],
            )],
        ));
        let extras = vec![
            ("res/color/btn_text.xml", btn_xml.clone()),
            ("res/color/btn_ripple.xml", ripple_xml),
            ("res/color/bad_attr.xml", bad_xml),
        ];
        let apk = build_apk_themed("com.test", "LMain;", arsc.build(), extras, base_theme);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_runtime_sdk(34);
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());

        let doc = rd_apk::axml::parse(&btn_xml).unwrap();
        let enabled_id = doc.root.children[0]
            .android_attr("state_enabled")
            .and_then(|attr| attr.res_id)
            .unwrap() as i32;

        let ctx = vm
            .heap
            .alloc_instance("Landroid/app/Activity;".into(), vec![])
            .unwrap();
        let sig = "(I)Landroid/content/res/ColorStateList;";
        let csl = vm
            .invoke_instance(ctx, "getColorStateList", sig, &[Value::Int(btn_sel as i32)])
            .unwrap()
            .as_ref()
            .unwrap()
            .unwrap();
        let def = vm
            .invoke_instance(csl, "getDefaultColor", "()I", &[])
            .unwrap();
        assert_eq!(def, Value::Int(0x6100_0000u32 as i32));
        let st = vm.heap.alloc_array(ElemKind::Int, 1, "[I").unwrap();
        *vm.heap.array_elems_mut(st).unwrap() = vec![Value::Int(enabled_id)];
        let enabled = vm
            .invoke_instance(
                csl,
                "getColorForState",
                "([II)I",
                &[Value::Obj(st), Value::Int(0)],
            )
            .unwrap();
        assert_eq!(enabled, Value::Int(0xFFFF_FFFFu32 as i32));

        // setTheme 后首次调用 getTheme() 必须保留覆盖层，并让 Resources.getColorStateList(id, theme) 生效。
        vm.invoke_instance(ctx, "setTheme", "(I)V", &[Value::Int(overlay as i32)])
            .unwrap();
        let theme = vm
            .invoke_instance(
                ctx,
                "getTheme",
                "()Landroid/content/res/Resources$Theme;",
                &[],
            )
            .unwrap()
            .as_ref()
            .unwrap()
            .unwrap();
        let res = vm
            .invoke_instance(
                ctx,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )
            .unwrap()
            .as_ref()
            .unwrap()
            .unwrap();
        let themed_sig = concat!(
            "(ILandroid/content/res/Resources$Theme;)",
            "Landroid/content/res/ColorStateList;",
        );
        let ripple = vm
            .invoke_instance(
                res,
                "getColorStateList",
                themed_sig,
                &[Value::Int(ripple_sel as i32), Value::Obj(theme)],
            )
            .unwrap()
            .as_ref()
            .unwrap()
            .unwrap();
        let ripple_def = vm
            .invoke_instance(ripple, "getDefaultColor", "()I", &[])
            .unwrap();
        assert_eq!(ripple_def, Value::Int(0x3D11_2233u32 as i32));

        let err = vm
            .invoke_instance(ctx, "getColorStateList", sig, &[Value::Int(bad_sel as i32)])
            .unwrap_err();
        assert!(matches!(err, crate::VmExit::Error(e) if e.code == "NOT_IMPLEMENTED"));
    }

    #[test]
    fn layer_list_rejects_recursive_and_missing_children() {
        use rd_testsupport::apkfix::{a, build_axml, AxNode, AxVal};

        let mut arsc = ArscFix::new();
        let recursive = arsc.add_file("drawable", "recursive");
        let missing = arsc.add_file("drawable", "missing");
        let list = |id| {
            let attr = a(true, "drawable", AxVal::Ref(id));
            let item = AxNode::new("item", vec![attr], vec![]);
            build_axml(&AxNode::new("layer-list", vec![], vec![item]))
        };
        let extras = vec![
            ("res/drawable/recursive.xml", list(recursive)),
            ("res/drawable/missing.xml", list(0x7f08_ffff)),
        ];
        let apk = build_apk("com.test", "LMain;", arsc.build(), extras);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let result = super::drawable_of_resid_inner(&mut vm, recursive as i32, &[], 0);
        let Err(crate::VmExit::Error(error)) = result else {
            panic!("recursive layer must stop at the nesting limit");
        };
        assert_eq!(error.code, "NOT_IMPLEMENTED");
        let result = super::drawable_of_resid_inner(&mut vm, missing as i32, &[], 0);
        let Err(crate::VmExit::Exception(e)) = result else {
            panic!("missing layer resource must throw");
        };
        assert_eq!(e.class, "Landroid/content/res/Resources$NotFoundException;");
    }

    #[test]
    fn context_color_state_list_resolves_colors_selectors_and_missing_ids() {
        use rd_testsupport::apkfix::{a, build_axml, AxNode, AxVal};

        let mut arsc = ArscFix::new();
        let selector = arsc.add_file("color", "button");
        let green = 0xff00_ff00_u32 as i32;
        let color = a(true, "color", AxVal::Int(green));
        let item = AxNode::new("item", vec![color], vec![]);
        let xml = build_axml(&AxNode::new("selector", vec![], vec![item]));
        let extras = vec![("res/color/button.xml", xml)];
        let apk = build_apk("com.test", "LMain;", arsc.build(), extras);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let sig = "(I)Landroid/content/res/ColorStateList;";
        for class in ["Landroid/content/Context;", "Landroid/app/Activity;"] {
            let ctx = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
            let gray = 0xffaa_aaaa_u32 as i32;
            for (id, expected) in [(selector as i32, green), (0x0106_0000, gray)] {
                let args = [Value::Int(id)];
                let list = vm.invoke_instance(ctx, "getColorStateList", sig, &args);
                let list = list.unwrap().as_ref().unwrap().unwrap();
                let color = vm.invoke_instance(list, "getDefaultColor", "()I", &[]);
                assert_eq!(color.unwrap(), Value::Int(expected));
            }
            let args = [Value::Int(0x7f06_ffff)];
            let result = vm.invoke_instance(ctx, "getColorStateList", sig, &args);
            let Err(crate::VmExit::Exception(e)) = result else {
                panic!("missing color must throw");
            };
            assert_eq!(e.class, "Landroid/content/res/Resources$NotFoundException;");
        }
    }

    #[test]
    fn resource_getters_resolve_framework_strings_without_an_apk() {
        let mut vm = Engine::new(vec![], Default::default());
        let res = vm
            .heap
            .alloc_instance(super::RESOURCES.into(), vec![])
            .unwrap();
        for (id, name, sig, expected) in [
            (0x0104_000a, "getString", "(I)Ljava/lang/String;", "OK"),
            (
                0x0104_0000,
                "getText",
                "(I)Ljava/lang/CharSequence;",
                "Cancel",
            ),
        ] {
            let value = vm
                .invoke_instance(res, name, sig, &[Value::Int(id)])
                .unwrap();
            let text = value.as_ref().unwrap().unwrap();
            assert_eq!(vm.heap.as_str(text).unwrap(), expected);
        }
        let sig = "(I)Ljava/lang/String;";
        for id in [0x0104_ffff, 0x0106_000a, 0x7f04_000a] {
            let error = vm
                .invoke_instance(res, "getString", sig, &[Value::Int(id)])
                .unwrap_err();
            let crate::VmExit::Exception(exception) = error else {
                panic!("expected Resources.NotFoundException, got {error:?}");
            };
            assert_eq!(
                exception.class,
                "Landroid/content/res/Resources$NotFoundException;"
            );
        }
    }

    fn indexed_png() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            png.extend((data.len() as u32).to_be_bytes());
            let start = png.len();
            png.extend(kind);
            png.extend(data);
            png.extend(rd_apk::zip::crc32(&png[start..]).to_be_bytes());
        };
        chunk(b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 3, 0, 0, 0]);
        chunk(b"PLTE", &[255, 0, 0, 0, 0, 255]);
        chunk(b"tRNS", &[128]);
        chunk(b"IDAT", &[120, 156, 99, 96, 96, 4, 0, 0, 4, 0, 2]);
        chunk(b"IEND", &[]);
        png
    }

    fn nine_patch_png() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            png.extend((data.len() as u32).to_be_bytes());
            let start = png.len();
            png.extend(kind);
            png.extend(data);
            png.extend(rd_apk::zip::crc32(&png[start..]).to_be_bytes());
        };
        chunk(b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 3, 0, 0, 0]);
        chunk(b"PLTE", &[255, 0, 0, 0, 0, 255]);
        let mut nptc = vec![0u8; 32];
        nptc[12..16].copy_from_slice(&3i32.to_be_bytes());
        nptc[16..20].copy_from_slice(&4i32.to_be_bytes());
        nptc[20..24].copy_from_slice(&5i32.to_be_bytes());
        nptc[24..28].copy_from_slice(&6i32.to_be_bytes());
        chunk(b"npTc", &nptc);
        chunk(b"IDAT", &[120, 156, 99, 96, 96, 4, 0, 0, 4, 0, 2]);
        chunk(b"IEND", &[]);
        png
    }

    #[test]
    fn nine_patch_selector_drawable_loads_padding_and_intrinsic_size() {
        use rd_testsupport::apkfix::{self, AxNode, AxVal};
        let np_path = "res/thumb.9.png";
        let sel_path = "res/thumb_sel.xml";
        let mut arsc = ArscFix::new();
        let np_id = arsc.add_file_path("drawable", "thumb", np_path.into());
        let sel_id = arsc.add_file_path("drawable", "thumb_sel", sel_path.into());
        let sel_xml = apkfix::build_axml(&AxNode::new(
            "selector",
            vec![],
            vec![AxNode::new(
                "item",
                vec![apkfix::a(true, "drawable", AxVal::Ref(np_id))],
                vec![],
            )],
        ));
        let extras = vec![(np_path, nine_patch_png()), (sel_path, sel_xml)];
        let apk = build_apk("com.test", "LMain;", arsc.build(), extras);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let ctx = "Landroid/content/Context;";
        let context = vm.heap.alloc_instance(ctx.into(), vec![]).unwrap();
        let sig = "(I)Landroid/graphics/drawable/Drawable;";
        let got = vm
            .invoke_instance(context, "getDrawable", sig, &[Value::Int(sel_id as i32)])
            .unwrap();
        let Value::Obj(sel) = got else {
            panic!("missing selector drawable");
        };
        let child_sig = "(I)Landroid/graphics/drawable/Drawable;";
        let child_val = vm
            .invoke_instance(sel, "getStateDrawable", child_sig, &[Value::Int(0)])
            .unwrap();
        let Value::Obj(np) = child_val else {
            panic!("missing nine-patch child");
        };
        let class = vm.heap.class_of(np).unwrap();
        assert_eq!(class, crate::android_drawable::NINE_PATCH_DRAWABLE);
        let width = vm.invoke_instance(np, "getIntrinsicWidth", "()I", &[]);
        assert_eq!(width.unwrap(), Value::Int(2));
        let rect = vm
            .heap
            .alloc_instance("Landroid/graphics/Rect;".into(), vec![])
            .unwrap();
        let pad_sig = "(Landroid/graphics/Rect;)Z";
        let padded = vm
            .invoke_instance(np, "getPadding", pad_sig, &[Value::Obj(rect)])
            .unwrap();
        assert_eq!(padded, Value::Int(1));
        for (field, expected) in [("left", 3), ("top", 5), ("right", 4), ("bottom", 6)] {
            let got = vm.heap.get_field(rect, field).unwrap();
            assert_eq!(got, Value::Int(expected));
        }
    }

    #[test]
    fn indexed_png_drawable_reads_and_rasterizes_alpha_in_bounds() {
        let path = "res/icon.png";
        let mut arsc = ArscFix::new();
        let id = arsc.add_file_path("drawable", "icon", path.into());
        let extras = vec![(path, indexed_png())];
        let apk = build_apk("com.test", "LMain;", arsc.build(), extras);
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let ctx = "Landroid/content/Context;";
        let context = vm.heap.alloc_instance(ctx.into(), vec![]).unwrap();
        let args = [Value::Int(id as i32)];
        let sig = "(I)Landroid/graphics/drawable/Drawable;";
        let result = vm.invoke_instance(context, "getDrawable", sig, &args);
        let Value::Obj(drawable) = result.unwrap() else {
            panic!("missing drawable");
        };
        let class = vm.heap.class_of(drawable).unwrap();
        assert_eq!(class, crate::android_drawable::BITMAP_DRAWABLE);
        let width = vm.invoke_instance(drawable, "getIntrinsicWidth", "()I", &[]);
        assert_eq!(width.unwrap(), Value::Int(2));
        let height = vm.invoke_instance(drawable, "getIntrinsicHeight", "()I", &[]);
        assert_eq!(height.unwrap(), Value::Int(1));
        let sig = "()Landroid/graphics/Bitmap;";
        let result = vm.invoke_instance(drawable, "getBitmap", sig, &[]);
        let Value::Obj(bitmap) = result.unwrap() else {
            panic!("missing bitmap");
        };
        let read = |vm: &mut Engine, x| {
            let point = [Value::Int(x), Value::Int(0)];
            vm.invoke_instance(bitmap, "getPixel", "(II)I", &point)
        };
        let red = Value::Int(0x80ff_0000u32 as i32);
        let blue = Value::Int(0xff00_00ffu32 as i32);
        assert_eq!(read(&mut vm, 0).unwrap(), red);
        assert_eq!(read(&mut vm, 1).unwrap(), blue);
        assert!(read(&mut vm, 2).is_err());
        let set = [Value::Int(0), Value::Int(0), Value::Int(0)];
        let write = vm.invoke_instance(bitmap, "setPixel", "(III)V", &set);
        assert!(matches!(write, Err(crate::VmExit::Exception(_))));
        assert_eq!(read(&mut vm, 0).unwrap(), red);
        let kind = crate::heap::ElemKind::Int;
        let buffer = vm.heap.alloc_array_zeroed(kind, 4, "I").unwrap();
        let mut args = vec![Value::Obj(buffer)];
        args.extend([1, 2, 0, 0, 2, 1].map(Value::Int));
        vm.invoke_instance(bitmap, "getPixels", "([IIIIIII)V", &args)
            .unwrap();
        let actual = vm.heap.as_array_elems(buffer).unwrap().0;
        assert_eq!(actual, &[Value::Int(0), red, blue, Value::Int(0)]);

        let canvas = vm.begin_frame_canvas(6, 1).unwrap();
        let rect = [1, 0, 5, 1].map(Value::Int);
        vm.invoke_instance(drawable, "setBounds", "(IIII)V", &rect)
            .unwrap();
        let clip = [0, 0, 4, 1].map(Value::Int);
        vm.invoke_instance(canvas, "clipRect", "(IIII)Z", &clip)
            .unwrap();
        let args = [Value::Obj(canvas)];
        let sig = "(Landroid/graphics/Canvas;)V";
        vm.invoke_instance(drawable, "draw", sig, &args).unwrap();
        vm.end_frame();
        let mut rgb = [255; 18];
        vm.rasterize_frame(&mut rgb, 6, 1);
        assert_eq!(&rgb[..3], &[255; 3]);
        assert_eq!(&rgb[3..9], &[255, 127, 127, 255, 127, 127]);
        assert_eq!(&rgb[9..12], &[0, 0, 255]);
        assert_eq!(&rgb[12..], &[255; 6]);
    }

    #[test]
    #[ignore = "需要经 SHA-256 校验的 Binary Eye APK"]
    fn binaryeye_png_argb() {
        let path = std::env::var_os("RD_BINARYEYE_APK").unwrap();
        let apk = rd_apk::Apk::open(std::path::Path::new(&path)).unwrap();
        let mut vm = Engine::new(vec![], Default::default());
        vm.set_resources(apk);
        let id = 0x7f08_0082;
        assert_eq!(vm.resolve_string(id).unwrap(), "res/IP.png");
        let result = super::drawable_of_resid(&mut vm, id as i32).unwrap();
        let Value::Obj(drawable) = result else {
            panic!("missing Binary Eye drawable");
        };
        let sig = "()Landroid/graphics/Bitmap;";
        let result = vm.invoke_instance(drawable, "getBitmap", sig, &[]);
        let Value::Obj(bitmap) = result.unwrap() else {
            panic!("missing Binary Eye bitmap");
        };
        for dimension in ["getWidth", "getHeight"] {
            let size = vm.invoke_instance(bitmap, dimension, "()I", &[]);
            assert_eq!(size.unwrap(), Value::Int(112));
        }
        let kind = crate::heap::ElemKind::Int;
        let buffer = vm.heap.alloc_array_zeroed(kind, 112 * 112, "I").unwrap();
        let mut args = vec![Value::Obj(buffer)];
        args.extend([0, 112, 0, 0, 112, 112].map(Value::Int));
        let sig = "([IIIIIII)V";
        vm.invoke_instance(bitmap, "getPixels", sig, &args).unwrap();
        let mut bytes = Vec::with_capacity(112 * 112 * 4);
        for value in vm.heap.as_array_elems(buffer).unwrap().0 {
            bytes.extend(value.as_int().unwrap().to_be_bytes());
        }
        let hash = crate::jcrypto::sha256(&bytes);
        let digest = crate::jkeystore::hex_encode(&hash);
        assert_eq!(
            digest,
            "4efefa3939256e843b1647ecdf0727a1928ffe1c20454697048801a32172a410"
        );
    }

    #[test]
    fn tags() {
        assert_eq!(parse_tag("pt-BR"), ("pt".into(), "BR".into()));
        assert_eq!(parse_tag("en"), ("en".into(), String::new()));
        assert_eq!(parse_tag("zh-Hant-TW"), ("zh".into(), "TW".into()));
        assert_eq!(parse_tag("es-419"), ("es".into(), "419".into()));
    }
}

#[cfg(test)]
mod framework_color_tests {
    use super::*;

    /// The AOSP constants from developer.android.com `R.color`.
    #[test]
    fn framework_colors_match_the_documented_argb_values() {
        assert_eq!(
            framework_color(0x0106_000c),
            Some(ResolvedValue::Color(0xff00_0000u32 as i32)),
            "android.R.color.black"
        );
        assert_eq!(
            framework_color(0x0106_000b),
            Some(ResolvedValue::Color(0xffff_ffffu32 as i32)),
            "android.R.color.white"
        );
        assert_eq!(
            framework_color(0x0106_0000),
            Some(ResolvedValue::Color(0xffaa_aaaau32 as i32)),
            "android.R.color.darker_gray"
        );
    }

    /// Framework ids outside the verified table are not invented.
    #[test]
    fn unverified_framework_ids_are_not_served() {
        assert_eq!(framework_color(0x0106_0001), None);
        assert_eq!(framework_color(0x7f01_0000), None);
    }
}

/// `ColorDrawable` de uma cor ARGB8 (mesmo modelo de `drawable_of_resid`).
pub(crate) fn color_drawable(vm: &mut Engine, color: i32) -> Result<Value, VmExit> {
    let d = vm
        .heap
        .alloc_instance(
            "Landroid/graphics/drawable/ColorDrawable;".to_string(),
            Vec::new(),
        )
        .map_err(crate::err::oom_throwable)?;
    put(vm, d, "rd_color", Value::Int(color))?;
    put(vm, d, "rd_base", Value::Int(color))?;
    put(vm, d, "rd_alpha", Value::Int(255))?;
    put(vm, d, "rd_visible", Value::Int(1))?;
    Ok(Value::Obj(d))
}

/// `?attr/x` resolvido pelo tema do contexto (tema da activity ou da aplicação).
/// `Ok(None)` quando não há tema, o atributo não existe nele, ou o valor não é
/// drawable/cor modelável: o chamador mantém o stand-in transparente.
pub(crate) fn theme_attribute_drawable(
    vm: &mut Engine,
    context: Option<ObjRef>,
    attr_id: u32,
) -> Result<Option<Value>, VmExit> {
    let Some(ctx) = context else {
        return Ok(None);
    };
    let styles = theme_ids_for_context(vm, ctx);
    if styles.is_empty() {
        return Ok(None);
    }
    match style_attribute_in(vm, &styles, attr_id) {
        Some(ResolvedValue::Reference(res)) => {
            match drawable_of_resid_with_theme(vm, res as i32, &styles) {
                Ok(d @ Value::Obj(_)) => Ok(Some(d)),
                Ok(_) => Ok(None),
                Err(e) => {
                    if std::env::var("RD_FW_DEBUG").is_ok() {
                        eprintln!(
                            "[theme] ?attr 0x{attr_id:08x} -> 0x{res:08x} sem drawable: {e:?}"
                        );
                    }
                    Ok(None)
                }
            }
        }
        Some(ResolvedValue::Integer(argb)) => color_drawable(vm, argb).map(Some),
        _ => Ok(None),
    }
}

fn png_drawable(vm: &mut Engine, id: i32, path: &str) -> Result<Value, VmExit> {
    if path.split('/').any(|s| matches!(s, ".." | "." | "")) {
        return Err(not_found(id));
    }
    let zip = &vm.resources()?.zip;
    let entry = zip.find(path).ok_or_else(|| not_found(id))?;
    let limit = rd_apk::png::MAX_FILE_BYTES as u64;
    if entry.compressed_size > limit || entry.uncompressed_size > limit {
        return Err(crate::err::vm_error("LIMIT_EXCEEDED", "PNG entry too large").into());
    }
    let bytes = zip
        .read_entry(entry)
        .map_err(|e| crate::err::vm_error(&e.code, format!("{path}: {}", e.cause)))?;
    if path.ends_with(".9.png") {
        let np = rd_apk::png::decode_nine_patch(&bytes)
            .map_err(|e| crate::err::vm_error(&e.code, format!("{path}: {}", e.cause)))?;
        let (width, height) = (np.image.width as i32, np.image.height as i32);
        let bitmap = crate::graphics::png_bitmap(vm, np.image)?;
        return nine_patch_drawable(vm, bitmap, width, height, np.padding);
    }
    let image = rd_apk::png::decode(&bytes)
        .map_err(|e| crate::err::vm_error(&e.code, format!("{path}: {}", e.cause)))?;
    let (width, height) = (image.width as i32, image.height as i32);
    let bitmap = crate::graphics::png_bitmap(vm, image)?;
    bitmap_drawable(vm, bitmap, width, height)
}

fn nine_patch_drawable(
    vm: &mut Engine,
    bitmap: ObjRef,
    width: i32,
    height: i32,
    padding: [i32; 4],
) -> Result<Value, VmExit> {
    let class = crate::android_drawable::NINE_PATCH_DRAWABLE;
    let d = vm.heap.alloc_instance(class.into(), vec![])?;
    put(vm, d, "rd_bitmap", Value::Obj(bitmap))?;
    put(vm, d, "rd_iw", Value::Int(width))?;
    put(vm, d, "rd_ih", Value::Int(height))?;
    let fields = ["rd_pad_l", "rd_pad_t", "rd_pad_r", "rd_pad_b"];
    for (field, val) in fields.iter().zip(padding) {
        put(vm, d, field, Value::Int(val))?;
    }
    Ok(Value::Obj(d))
}

pub(crate) fn bitmap_drawable(
    vm: &mut Engine,
    bitmap: ObjRef,
    width: i32,
    height: i32,
) -> Result<Value, VmExit> {
    let class = crate::android_drawable::BITMAP_DRAWABLE;
    let d = vm.heap.alloc_instance(class.into(), vec![])?;
    put(vm, d, "rd_bitmap", Value::Obj(bitmap))?;
    put(vm, d, "rd_iw", Value::Int(width))?;
    put(vm, d, "rd_ih", Value::Int(height))?;
    Ok(Value::Obj(d))
}

pub(crate) fn drawable_of_resid(vm: &mut Engine, id: i32) -> Result<Value, VmExit> {
    drawable_of_resid_inner(vm, id, &[], 0)
}

fn drawable_of_resid_with_theme(vm: &mut Engine, id: i32, theme: &[u32]) -> Result<Value, VmExit> {
    drawable_of_resid_inner(vm, id, theme, 0)
}

#[inline(never)]
fn layer_drawable_for(
    vm: &mut Engine,
    path: &str,
    theme: &[u32],
    depth: u8,
) -> Result<Option<Value>, VmExit> {
    use rd_apk::axml::AttrValue;

    if depth >= 4 || !path.ends_with(".xml") || path.split('/').any(|s| s == ".." || s.is_empty()) {
        return Ok(None);
    }
    let Some(bytes) = crate::jresources::read_resource(vm, path)? else {
        return Ok(None);
    };
    let Ok(doc) = rd_apk::axml::parse(&bytes) else {
        return Ok(None);
    };
    if doc.root.name != "layer-list" || doc.root.children.is_empty() {
        return Ok(None);
    }
    let mut children = Vec::new();
    let mut layer_ids = Vec::new();
    let mut intrinsic = [-1, -1];
    for (index, item) in doc.root.children.iter().enumerate() {
        let unsupported = || {
            VmExit::Error(crate::err::not_implemented(format!(
                "{path}: unsupported <layer-list> item {index}"
            )))
        };
        if item.name != "item" || !item.children.is_empty() {
            return Err(unsupported());
        }
        let resolve = |name: &str| match &item.android_attr(name)?.value {
            AttrValue::Dimension(value, unit) => Some(ResolvedValue::Dimension {
                value: *value,
                unit: *unit,
            }),
            AttrValue::Reference(id) => Some(ResolvedValue::Reference(*id)),
            AttrValue::Attribute(id) => style_attribute_in(vm, theme, *id),
            AttrValue::Int(i) => Some(ResolvedValue::Integer(*i)),
            _ => None,
        };
        let dim = |name: &str, default: i32, pixel_size: bool| -> Result<i32, VmExit> {
            if item.android_attr(name).is_none() {
                return Ok(default);
            }
            let value = match resolve(name).ok_or_else(unsupported)? {
                ResolvedValue::Reference(id) => value_of(vm, id as i32)?,
                other => other,
            };
            let px = dimension_px(vm, &value, 0)?;
            // AOSP 对 width/height 使用 getDimensionPixelSize，对 inset 使用 getDimensionPixelOffset。
            if pixel_size {
                let r = (px + 0.5).floor() as i32;
                Ok(if r == 0 && px != 0.0 {
                    if px > 0.0 {
                        1
                    } else {
                        -1
                    }
                } else {
                    r
                })
            } else {
                Ok(px as i32)
            }
        };
        let insets = [
            dim("left", 0, false)?,
            dim("top", 0, false)?,
            dim("right", 0, false)?,
            dim("bottom", 0, false)?,
        ];
        let mut size = [dim("width", -1, true)?, dim("height", -1, true)?];
        let layer_id = match item.android_attr("id") {
            Some(attr) => attr.as_i32().ok_or_else(unsupported)?,
            None => -1,
        };
        let gravity = match item.android_attr("gravity") {
            Some(attr) => attr.as_i32().ok_or_else(unsupported)?,
            None => 0,
        };
        if gravity & !0x77 != 0
            || item.android_attr("start").is_some()
            || item.android_attr("end").is_some()
        {
            return Err(unsupported());
        }
        let child = match resolve("drawable").ok_or_else(unsupported)? {
            ResolvedValue::Reference(id) => {
                drawable_of_resid_inner(vm, id as i32, theme, depth + 1)?
            }
            ResolvedValue::Color(c) | ResolvedValue::Integer(c) => color_drawable(vm, c)?,
            _ => return Err(unsupported()),
        };
        let Value::Obj(child) = child else {
            return Err(unsupported());
        };
        for (axis, getter) in ["getIntrinsicWidth", "getIntrinsicHeight"]
            .iter()
            .enumerate()
        {
            let mut extent = size[axis];
            if extent < 0 {
                extent = vm.invoke_instance(child, getter, "()I", &[])?.as_int()?;
                // 未指定尺寸且未指定该轴的对齐方式时，Android 默认填满可用空间。
                if gravity >> (4 * axis) & 7 != 0 {
                    size[axis] = extent;
                }
            }
            if extent >= 0 {
                let total = extent
                    .saturating_add(insets[axis])
                    .saturating_add(insets[axis + 2]);
                intrinsic[axis] = intrinsic[axis].max(total);
            }
        }
        for (field, value) in [
            ("rd_layer_l", insets[0]),
            ("rd_layer_t", insets[1]),
            ("rd_layer_r", insets[2]),
            ("rd_layer_b", insets[3]),
            ("rd_layer_w", size[0]),
            ("rd_layer_h", size[1]),
            ("rd_layer_gravity", gravity),
        ] {
            put(vm, child, field, Value::Int(value))?;
        }
        children.push(Value::Obj(child));
        layer_ids.push(Value::Int(layer_id));
    }
    let class = "Landroid/graphics/drawable/Drawable;";
    let array = vm
        .heap
        .alloc_array(ElemKind::Obj, children.len(), class)
        .map_err(crate::err::oom_throwable)?;
    *vm.heap.array_elems_mut(array)? = children;
    let id_array = vm
        .heap
        .alloc_array(ElemKind::Int, layer_ids.len(), "[I")
        .map_err(crate::err::oom_throwable)?;
    *vm.heap.array_elems_mut(id_array)? = layer_ids;
    let fields = vec![
        ("rd_layers".into(), Value::Obj(array)),
        ("rd_layer_ids".into(), Value::Obj(id_array)),
        ("rd_padding_mode".into(), Value::Int(0)),
        ("rd_iw".into(), Value::Int(intrinsic[0])),
        ("rd_ih".into(), Value::Int(intrinsic[1])),
        ("rd_visible".into(), Value::Int(1)),
        ("rd_alpha".into(), Value::Int(255)),
    ];
    let class = crate::android_drawable::LAYER_DRAWABLE.to_string();
    let drawable = vm
        .heap
        .alloc_instance(class, fields)
        .map_err(crate::err::oom_throwable)?;
    Ok(Some(Value::Obj(drawable)))
}

fn drawable_of_resid_inner(
    vm: &mut Engine,
    id: i32,
    theme: &[u32],
    depth: u8,
) -> Result<Value, VmExit> {
    let mut fallback_theme = Vec::new();
    let theme = if theme.is_empty() {
        if let Some(id) = vm
            .fw
            .resources
            .as_ref()
            .and_then(|apk| apk.manifest.application.theme_res)
        {
            fallback_theme.push(id);
        }
        fallback_theme.as_slice()
    } else {
        theme
    };
    let value: Value = {
        let value = value_of(vm, id)?;
        match value {
            ResolvedValue::Str(path) if path.starts_with("res/") && path.ends_with(".png") => {
                png_drawable(vm, id, &path)?
            }
            ResolvedValue::Str(path) if path.starts_with("res/") => {
                // #: `<vector>` é o formato de ícone de praticamente todo
                // app Android atual — e o AppCompat **exige** que
                // `getDrawable(abc_vector_test)` devolva um
                // `android.graphics.drawable.VectorDrawable`, senão lança
                // `IllegalStateException` e o app não abre. Por isso o
                // vetor é parseado de verdade (ver `vector_drawable.rs`).
                let drawable = match vector_drawable_for(vm, &path)? {
                    Some(d) => Some(d),
                    None => match shape_drawable_for(vm, &path, theme)? {
                        Some(d) => Some(d),
                        None => match inset_drawable_for(vm, &path, theme, depth)? {
                            Some(d) => Some(d),
                            None => match selector_drawable_for(vm, &path, theme, depth)? {
                                Some(d) => Some(d),
                                None => layer_drawable_for(vm, &path, theme, depth)?,
                            },
                        },
                    },
                };
                match drawable {
                    Some(d) => d,
                    None => {
                        return Err(crate::err::with_suggestion(
                            crate::err::vm_error(
                                "NOT_IMPLEMENTED",
                                format!(
                                    "drawable 0x{id:08x} ({path}) não é rasterizado: formato ou conteúdo não modelado"
                                ),
                            ),
                            "supported drawables include PNG, <vector>, <shape>, <inset>, <selector> and <layer-list>",
                        )
                        .into())
                    }
                }
            }
            ResolvedValue::Integer(color) | ResolvedValue::Color(color) => {
                color_drawable(vm, color)?
            }
            _ => Value::Null,
        }
    };
    Ok(value)
}
