//! Native display objects borrow the reader's bounded, offline renderers.
//! Only keep their measurements across frames. GPUI elements live in the
//! current frame arena and must be rebuilt for prepaint.
use super::*;
use gpui_kit::{AnyElement, AvailableSpace, ImageSource, img, size};

pub(super) enum Content {
    Math(String, bool),
    Png(ImageSource),
}

pub(super) struct Object {
    pub content: Content,
    pub bounds: Bounds<Pixels>,
    pub at: usize,
}

impl Content {
    pub fn png(uri: String) -> Option<Self> {
        let source = prose::render::image(&uri.into());
        matches!(source, ImageSource::Image(_)).then_some(Self::Png(source))
    }

    fn element(&self, width: Pixels) -> AnyElement {
        match self {
            Self::Math(tex, display) => prose::formula::render(tex, *display)
                .text_color(rgb(colors().text))
                .into_any_element(),
            Self::Png(src) => img(src.clone())
                .w(width)
                .h(px(96.))
                .aspect_ratio(width / px(96.))
                .into_any_element(),
        }
    }

    pub fn measure(self, width: Pixels, at: usize, w: &mut Window, cx: &mut App) -> Object {
        let dim = match self {
            Self::Png(_) => size(width.min(px(164.)), px(96.)),
            Self::Math(..) => self.element(width).layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                w,
                cx,
            ),
        };
        Object {
            content: self,
            bounds: Bounds::new(Default::default(), dim),
            at,
        }
    }
}

impl Object {
    pub fn prepaint(&self, origin: Point<Pixels>, w: &mut Window, cx: &mut App) -> AnyElement {
        let mut node = self.content.element(self.bounds.size.width);
        node.prepaint_as_root(
            origin + self.bounds.origin,
            self.bounds.size.map(AvailableSpace::Definite),
            w,
            cx,
        );
        node
    }
}
