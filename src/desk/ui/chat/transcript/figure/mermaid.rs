//! Adapted from e-agent b5b6c93, crates/e-native-ui/src/content/ (MIT).
//! Copyright (c) 2026 Koiro(gloridifice). See THIRD-PARTY-NOTICES.md.
use std::sync::{Arc, LazyLock};

use crate::appearance::{Colors, DARK};
use gpui_kit::{
    App, AppContext as _, Div, ObjectFit, ParentElement as _, RenderImage, SharedString,
    Styled as _, StyledImage as _, Window, div, img, px, rgb,
};
use mermaid_svg::Theme;
use resvg::{tiny_skia, usvg};

static OPTIONS: LazyLock<usvg::Options<'static>> = LazyLock::new(|| {
    let mut options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("WINDIR") {
        let fonts = std::path::PathBuf::from(root).join("Fonts");
        let db = options.fontdb_mut();
        if db.load_font_file(fonts.join("msyh.ttc")).is_ok() {
            let _ = db.load_font_file(fonts.join("msyhbd.ttc"));
            db.set_sans_serif_family("Microsoft YaHei");
            return options;
        }
    }
    let db = options.fontdb_mut();
    db.load_system_fonts();
    for family in [
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "Microsoft YaHei",
        "DejaVu Sans",
        "Liberation Sans",
    ] {
        if db
            .faces()
            .any(|f| f.families.iter().any(|(name, _)| name == family))
        {
            db.set_sans_serif_family(family);
            break;
        }
    }
    options
});

/// Do not accept Mermaid config, resource URLs, callbacks or unbounded canvases.
/// Keep uncommon formats as selectable code, including diagrams with an external theme.
pub(super) fn eligible(source: &str) -> bool {
    if source.len() > 8192
        || source.lines().count() > 120
        || source.matches('>').count() > 128
        || source.matches(';').count() > 96
        || source.lines().any(|l| l.len() > 1024)
    {
        return false;
    }
    let lower = source.to_ascii_lowercase();
    matches!(
        lower.split_whitespace().next(),
        Some("graph" | "flowchart" | "sequencediagram" | "xychart-beta" | "xychart" | "pie")
    ) && ![
        "%%{",
        "click ",
        "url(",
        "javascript:",
        "href",
        "@{",
        "<script",
        "<image",
        "data:",
        "file:",
        ":::",
    ]
    .iter()
    .any(|s| lower.contains(s))
        && lower.split([';', '\n']).all(|s| {
            !matches!(
                s.split_whitespace().next(),
                Some(
                    "click"
                        | "style"
                        | "linkstyle"
                        | "classdef"
                        | "class"
                        | "subgraph"
                        | "links"
                        | "link"
                        | "properties"
                )
            )
        })
}
fn raster(source: &str, colors: &Colors) -> Option<Arc<RenderImage>> {
    if !eligible(source) {
        return None;
    }
    let light = !std::ptr::eq(colors, &DARK);
    let scale = 2.0_f32;
    let hex = |rgb: u32| format!("#{rgb:06x}").into();
    let theme = Theme {
        font_family: "sans-serif".into(),
        bg: hex(colors.card),
        fg: hex(colors.text),
        flow_node_fill: hex(colors.soft),
        flow_node_stroke: hex(colors.accent),
        flow_edge_stroke: hex(colors.muted),
        flow_label_bg: hex(colors.card),
        actor_fill: hex(colors.soft),
        actor_stroke: hex(colors.accent),
        lifeline: hex(colors.subtle),
        arrow_stroke: hex(colors.muted),
        responsive: false,
        ..if light {
            Theme::default_theme()
        } else {
            Theme::dark()
        }
    };
    let diagram = mermaid_svg::parse(source).ok()?;
    use mermaid_svg::Diagram;
    let valid = match &diagram {
        Diagram::Flowchart(g) => {
            (1..=52).contains(&g.nodes.len())
                && g.edges.len() <= 80
                && g.subgraphs.is_empty()
                && g.nodes
                    .iter()
                    .all(|node| node.click.is_none() && node.text.chars().count() <= 120)
                && g.edges.iter().all(|e| !e.animate)
        }
        Diagram::Sequence(s) => {
            (1..=16).contains(&s.participants.len()) && (1..=80).contains(&s.items.len())
        }
        Diagram::Pie(p) => {
            (1..=24).contains(&p.entries.len())
                && p.entries.iter().all(|e| (0.0..=1e24).contains(&e.value))
                && p.entries.iter().any(|e| e.value > 0.0)
        }
        Diagram::XyChart(x) => {
            (1..=8).contains(&x.series.len())
                && x.series.iter().all(|s| {
                    (1..=128).contains(&s.values.len()) && s.values.iter().all(|n| n.abs() <= 1e24)
                })
        }
        _ => false,
    };
    if !valid {
        return None;
    }
    let svg = mermaid_svg::render_diagram_with(&diagram, &theme).ok()?;
    if svg.len() > 1024 * 1024 {
        return None;
    }
    let tree = usvg::Tree::from_str(&svg, &OPTIONS).ok()?;
    let size = tree.size();
    if size.width() > 32768. || size.height() > 32768. {
        return None;
    }
    let scale = scale
        .min(3072. / size.width())
        .min(3072. / size.height())
        .min((1_500_000. / (size.width() * size.height())).sqrt());
    let (width, height) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let pixels = image::RgbaImage::from_fn(width, height, |x, y| {
        let c = pixmap.pixel(x, y).unwrap().demultiply();
        image::Rgba([c.blue(), c.green(), c.red(), c.alpha()])
    });
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

// A window keeps the pixels only while this exact block is mounted.
// The worker retains its reservation if the user closes the view mid-render.
use std::sync::atomic::{AtomicUsize, Ordering};
static SLOTS: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Permit {
    fn take() -> Option<Self> {
        SLOTS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 12).then_some(n + 1)
            })
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        SLOTS.fetch_sub(1, Ordering::Relaxed);
    }
}

enum Stage {
    Loading,
    Ready(Arc<RenderImage>, Permit),
    Fallback,
}

pub(super) fn view(id: usize, source: &SharedString, window: &mut Window, cx: &mut App) -> Div {
    let palette = crate::appearance::colors();
    let key = format!("local-diagram-{id}-{}", palette.card);
    let state = window.use_keyed_state(key, cx, |_, cx| {
        let Some(slot) = Permit::take() else {
            return Stage::Fallback;
        };
        let input = source.clone();
        cx.on_release(|s, cx| {
            if let Stage::Ready(image, _) = s {
                cx.drop_image(image.clone(), None);
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            let stage = cx
                .background_spawn(async move {
                    match std::panic::catch_unwind(|| raster(input.trim(), palette))
                        .ok()
                        .flatten()
                    {
                        Some(image) => Stage::Ready(image, slot),
                        None => Stage::Fallback,
                    }
                })
                .await;
            let _ = weak.update(cx, |state, cx| {
                *state = stage;
                cx.notify();
            });
        })
        .detach();
        Stage::Loading
    });
    let base = div()
        .flex()
        .w_full()
        .min_w_0()
        .p_2()
        .justify_center()
        .text_color(rgb(palette.muted))
        .text_size(px(13.));
    match state.read(cx) {
        Stage::Loading => base.child("正在绘图…"),
        Stage::Fallback => base.whitespace_normal().child(source.clone()),
        Stage::Ready(image, _) => {
            let size = image.size(0);
            let w = size.width.0 as f32;
            let h = size.height.0 as f32;
            base.child(
                img(image.clone())
                    .w(px((w / 2.).min(460. * w / h)))
                    .max_w_full()
                    .aspect_ratio(w / h)
                    .object_fit(ObjectFit::Contain),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{DARK, LIGHT};

    #[test]
    fn bounded_local_charts_remain_readable_in_both_themes() {
        for source in [
            "flowchart LR\n A[核对字幕] --> B[放映前试音]",
            "sequenceDiagram\n  摄影->>放映: 字幕\n  放映-->>摄影: 已收到",
            "pie\n \"已交付\" : 2\n \"待复核\" : 1",
            "xychart-beta\n x-axis [1, 2, 3]\n bar [6,4,3]\n line [1,2,1]",
        ] {
            for colors in [&LIGHT, &DARK] {
                let image = raster(source, colors).expect(source);
                let bounds = image.size(0);
                let (w, h) = (bounds.width.0, bounds.height.0);
                assert!(w > 32 && h > 32 && w <= 3072 && h <= 3072 && w * h <= 1_510_000);
            }
        }
    }

    #[test]
    fn malformed_oversize_active_or_unhandled_content_remains_plain() {
        for source in [
            "graph LR\nA --> B\nclick A \"https://example.org/\"",
            "graph LR\nA --> B\nclick B call f()",
            "graph LR\nA --> B\nstyle A fill:url(test)",
            "flowchart LR\n A-->B\n%%{init: {} }%%",
            "block-beta\ncolumns 4294967295",
            "sequenceDiagram",
            "pie\n \"大\" : 0",
            "not a diagram",
            &format!("graph LR\nA[{}] --> B", "z".repeat(8192)),
            &format!("graph LR\n{}", "A --> B\n".repeat(320)),
        ] {
            assert!(raster(source, &DARK).is_none());
        }
    }
}
