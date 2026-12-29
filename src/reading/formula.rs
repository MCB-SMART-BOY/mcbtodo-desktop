//! Offline TeX to a native tree. No browser, command execution or font download.
use crate::{
    appearance::colors,
    components::{caption, column, row},
};
use gpui_kit::{Div, ParentElement as _, Styled as _, div, px, rgb};
use pulldown_latex::{Parser, Storage};
use roxmltree::{Document, Node};

fn mathml(source: &str) -> Option<String> {
    if source.is_empty() || source.len() > 4096 {
        return None;
    }
    // Disable definitions/expansion, even in otherwise short formulas.
    let mut depth = 0usize;
    for word in source.split('\\') {
        let name = word.split(|c: char| !c.is_ascii_alphabetic()).next()?;
        if matches!(
            name,
            "def"
                | "edef"
                | "gdef"
                | "xdef"
                | "let"
                | "futurelet"
                | "newcommand"
                | "renewcommand"
                | "providecommand"
                | "csname"
                | "expandafter"
                | "global"
                | "newenvironment"
                | "catcode"
        ) {
            return None;
        }
        for c in word.chars() {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth > 32 {
                return None;
            }
        }
    }
    let store = Storage::new();
    let events = Parser::new(source, &store).take(2049).collect::<Vec<_>>();
    if events.len() > 2048 || events.iter().any(Result::is_err) {
        return None;
    }
    let mut output = String::new();
    pulldown_latex::push_mathml(&mut output, events.into_iter(), Default::default()).ok()?;
    Some(output)
}

fn draw(node: Node<'_, '_>, size: f32, depth: usize) -> Option<Div> {
    if depth > 40 {
        return None;
    }
    let sub = (size * 0.76).max(10.);
    let small = |n| draw(n, sub, depth + 1);
    let full = |n| draw(n, size, depth + 1);
    let mut parts = node.children().filter(Node::is_element);
    let h = || row().flex_none().gap(px(1.));
    let stack = || column().items_center().gap_0().flex_none();
    let line = || div().h(px(1.)).w_full().bg(rgb(colors().text));
    let symbol = |value: String| {
        div()
            .flex_none()
            .text_size(px(size))
            .line_height(px(size * 1.3))
            .child(value)
    };
    Some(match node.tag_name().name() {
        "mfrac" => stack()
            .mx_1()
            .child(small(parts.next()?)?)
            .child(line())
            .child(small(parts.next()?)?),
        "msqrt" | "mroot" => {
            let mut radicand = h().border_t_1().border_color(rgb(colors().text));
            let mut r = h();
            if node.tag_name().name() == "mroot" {
                radicand = radicand.child(full(parts.next()?)?);
                r = r.child(small(parts.next()?)?);
            } else {
                for part in parts {
                    radicand = radicand.child(full(part)?);
                }
            }
            r.child(symbol("√".into())).child(radicand)
        }
        "msub" | "msup" | "msubsup" => {
            let base = full(parts.next()?)?;
            let mut index = stack();
            let lower = if node.tag_name().name() != "msup" {
                Some(small(parts.next()?)?)
            } else {
                None
            };
            if node.tag_name().name() != "msub" {
                index = index.child(small(parts.next()?)?);
            }
            if node.tag_name().name() != "msubsup" {
                index = index.child(div().h(px(size * 0.52)));
            }
            h().child(base).child(index.children(lower))
        }
        "mover" | "munder" | "munderover" => {
            let base = full(parts.next()?)?;
            let lower = if node.tag_name().name() != "mover" {
                Some(small(parts.next()?)?)
            } else {
                None
            };
            let top = if node.tag_name().name() != "munder" {
                Some(small(parts.next()?)?)
            } else {
                None
            };
            stack().children(top).child(base).children(lower)
        }
        "mspace" => div().w(px(size * 0.35)),
        "mi" | "mo" | "mn" | "mtext" | "ms" => symbol(node.text().unwrap_or(" ").to_owned()),
        "merror" => return None,
        tag => {
            let mut body = if tag == "mtable" { stack() } else { h() };
            for part in parts {
                body = body.child(full(part)?);
            }
            body
        }
    })
}

pub(crate) fn render(source: &str, display: bool) -> Div {
    let formula = mathml(source).and_then(|xml| {
        let doc = Document::parse(&xml).ok()?;
        draw(doc.root_element(), if display { 20. } else { 15. }, 0)
    });
    formula
        .unwrap_or_else(|| caption(format!("公式待核对　{source}")).text_color(rgb(colors().amber)))
}

#[test]
fn fractions_scripts_roots_and_limits_have_geometry() {
    let text = mathml(r"\frac{x_i^2+\sqrt{y}}{\sum_{n=1}^N n}").unwrap();
    for tag in ["mfrac", "msubsup", "msqrt"] {
        assert!(text.contains(tag), "{text}");
    }
    assert!(mathml(r"\frac{1}{").is_none());
    assert!(mathml(r"\def\x{\x}\x").is_none());
    assert!(mathml(&"{".repeat(40)).is_none());
}
