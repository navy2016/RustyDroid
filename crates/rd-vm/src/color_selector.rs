//! Seletor de cor XML (`res/color/*.xml`) para `Resources.getColorStateList` e
//! `Context.getColorStateList`.

use rd_apk::axml::{self, AttrValue, XmlElement};

use crate::vector_drawable::{color_attr, RawColor};

/// 尚未解析的透明度系数：字面浮点数、`@dimen` 资源引用或 `?attr` 主题属性。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RawAlpha {
    Literal(f32),
    Ref(u32),
    Attr(u32),
}

/// 单个 `<item>` 的未解析状态与颜色定义；最终颜色由调用方结合 ARSC 与当前主题求值。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SelectorItem {
    pub(crate) state: Vec<i32>,
    pub(crate) color: RawColor,
    pub(crate) alpha: Option<RawAlpha>,
}

/// 解析后的 `<selector>` 颜色状态列表条目。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RawSelector {
    pub(crate) items: Vec<SelectorItem>,
}

/// 解析颜色选择器 XML；遇到未建模节点或属性（例如 `android:lStar`）时返回 `None`，由调用方显式报错。
pub(crate) fn parse_selector(bytes: &[u8]) -> Option<RawSelector> {
    let doc = axml::parse(bytes).ok()?;
    let root = &doc.root;
    if root.name != "selector" {
        return None;
    }
    let mut items = Vec::new();
    for item in &root.children {
        if item.name != "item" || !item.children.is_empty() {
            return None;
        }
        items.push(parse_item(item)?);
    }
    if items.is_empty() {
        return None;
    }
    Some(RawSelector { items })
}

fn parse_alpha(item: &XmlElement) -> Option<Option<RawAlpha>> {
    // Material/AppCompat 在旧版 XML 中可能使用 app:alpha，优先读取 android:alpha。
    let Some(attr) = item.android_attr("alpha").or_else(|| item.attr("alpha")) else {
        return Some(None);
    };
    let alpha = match &attr.value {
        AttrValue::Float(f) if f.is_finite() => RawAlpha::Literal(*f),
        AttrValue::Int(i) => RawAlpha::Literal(*i as f32),
        AttrValue::Reference(id) => RawAlpha::Ref(*id),
        AttrValue::Attribute(id) => RawAlpha::Attr(*id),
        AttrValue::String(s) => {
            let parsed = s.trim().parse::<f32>().ok()?;
            if !parsed.is_finite() {
                return None;
            }
            RawAlpha::Literal(parsed)
        }
        _ => return None,
    };
    Some(Some(alpha))
}

fn parse_item(item: &XmlElement) -> Option<SelectorItem> {
    if item.android_attr("lStar").is_some() || item.attr("lStar").is_some() {
        return None;
    }
    let color = color_attr(item, "color")?;
    let alpha = parse_alpha(item)?;
    let mut state = Vec::new();
    for a in &item.attrs {
        if !a.name.starts_with("state_") {
            continue;
        }
        let id = a.res_id?;
        let on = match a.value {
            AttrValue::Bool(b) => b,
            _ => return None,
        };
        let id = i32::try_from(id).ok()?;
        state.push(if on { id } else { -id });
    }
    Some(SelectorItem {
        state,
        color,
        alpha,
    })
}

/// 按 AOSP `ColorStateList.modulateColor` 语义对基础颜色的 alpha 通道做四舍五入调制。
pub(crate) fn modulate_color_alpha(base_color: u32, alpha_mod: f32) -> i32 {
    if !alpha_mod.is_finite() {
        return base_color as i32;
    }
    let base_alpha = ((base_color >> 24) & 0xFF) as f32;
    let alpha = ((base_alpha * alpha_mod + 0.5).floor() as i32).clamp(0, 255) as u32;
    ((base_color & 0x00FF_FFFF) | (alpha << 24)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_root_is_not_modelled() {
        assert!(parse_selector(b"not axml").is_none());
    }

    #[test]
    fn modulate_color_alpha_matches_aosp_rounding() {
        assert_eq!(
            modulate_color_alpha(0xFF00_0000, 0.38),
            0x6100_0000u32 as i32
        );
        assert_eq!(
            modulate_color_alpha(0xFF00_0000, 0.12),
            0x1F00_0000u32 as i32
        );
        assert_eq!(
            modulate_color_alpha(0xFFFF_FFFF, 0.24),
            0x3DFF_FFFFu32 as i32
        );
        assert_eq!(
            modulate_color_alpha(0xFFFF_FFFF, 0.4),
            0x66FF_FFFFu32 as i32
        );
        assert_eq!(
            modulate_color_alpha(0x8012_3456, 2.0),
            0xFF12_3456u32 as i32
        );
        assert_eq!(
            modulate_color_alpha(0x8012_3456, -1.0),
            0x0012_3456u32 as i32
        );
    }
}
