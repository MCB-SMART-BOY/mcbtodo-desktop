//! e-agent crates/e-desktop/src/ui/images.rs (b5b6c93, MIT, see
//! THIRD-PARTY-NOTICES.md). Keep offsets in unscaled source pixels. A zoom
//! changes the projection only. No source reload or GPU texture duplication.
use gpui_kit::{Pixels, Point, point, px};

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) image: (f32, f32),
    pub(super) view: (f32, f32),
    fit: f32,
}

impl Frame {
    // A source pixel at 1:1 covers a single output pixel, even on a 2× panel.
    pub(super) fn on_display((x, y): (u32, u32), view: (f32, f32), density: f32) -> Self {
        let density = density.max(0.5);
        let image = (x as f32 / density, y as f32 / density);
        let fit = (view.0 / image.0).min(view.1 / image.1).min(1.);
        Self { image, view, fit }
    }
    #[cfg(test)]
    pub(super) fn new((x, y): (u32, u32), view: (f32, f32)) -> Self {
        Self::on_display((x, y), view, 1.)
    }

    fn clamp(self, pan: Point<Pixels>, scale: f32) -> Point<Pixels> {
        let dx = px(((self.image.0 - self.view.0 / scale) / 2.).max(0.));
        let dy = px(((self.image.1 - self.view.1 / scale) / 2.).max(0.));
        point(pan.x.clamp(-dx, dx), pan.y.clamp(-dy, dy))
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Camera {
    zoom: Option<f32>,
    pan: Point<Pixels>,
}

impl Camera {
    pub(super) fn scale(&self, f: Frame) -> f32 {
        self.zoom.unwrap_or(f.fit)
    }
    pub(super) fn offset(&self, f: Frame) -> Point<Pixels> {
        let scale = self.scale(f);
        f.clamp(self.pan, scale) * scale
    }
    pub(super) fn zoom_to(&mut self, f: Frame, level: Option<f32>) {
        let current = self.scale(f);
        self.zoom = level.map(|x| x.clamp(f.fit.min(0.05), 8.));
        self.pan = self.zoom.map_or(Point::default(), |target| {
            f.clamp(self.pan, current.min(target))
        });
    }
    pub(super) fn pan_by(&mut self, f: Frame, delta: Point<Pixels>) {
        let scale = self.scale(f);
        self.pan = f.clamp(f.clamp(self.pan, scale) + delta / scale, scale);
    }
}
