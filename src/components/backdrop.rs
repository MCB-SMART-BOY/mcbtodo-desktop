//! Mark the boundary between live workspace content and the modal. The Linux
//! renderer filters this frame on-device. There is no stored window image.
use gpui_kit::Div;

pub(crate) fn layer(open: bool) -> Option<Div> {
    #[cfg(target_os = "linux")]
    {
        use gpui_kit::{ParentElement as _, Styled as _, canvas, div};
        open.then(|| {
            div().absolute().inset_0().child(
                canvas(
                    |_, _, _| (),
                    |bounds, _, window, _| gpui_renderer_wgpu::modal_boundary(window, bounds),
                )
                .size_full(),
            )
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = open;
        None
    }
}
