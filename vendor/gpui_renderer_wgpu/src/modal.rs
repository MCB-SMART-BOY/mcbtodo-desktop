// Local extension for mcbtodo. Keep the marker and its interpretation in
// one crate. GPUI sorts disjoint primitives, so a full-viewport primitive
// (not a paint callback side effect) establishes the ordering boundary.
use gpui::{Bounds, Hsla, Pixels, Scene, Window};
use wgpu::*;

const TAG: Hsla = Hsla {
    h: 0.32719,
    s: 0.68123,
    l: 0.,
    a: 0.,
};

/// Mark the start of a modal surface. Empty border data is otherwise unused
/// on an unbordered fill. The marker itself is skipped by both color passes.
pub fn modal_boundary(window: &mut Window, bounds: Bounds<Pixels>) {
    let mut quad = gpui::fill(bounds, gpui::rgba(1));
    quad.border_color = Hsla {
        l: window.scale_factor() / 16.,
        ..TAG
    };
    window.paint_quad(quad);
}

pub(crate) fn boundary(scene: &Scene) -> Option<(usize, f32)> {
    scene.quads.iter().enumerate().find_map(|(i, quad)| {
        let c = quad.border_color;
        (c.h == TAG.h && c.s == TAG.s && c.a == 0. && c.l > 0.).then_some((i, c.l * 16.))
    })
}

// Both textures are fully overwritten on each frame. Bind groups never
// reference the swapchain, or any other window's textures.
pub(crate) struct Blur {
    pub size: Extent3d,
    pub input: TextureView,
    intermediate: TextureView,
    groups: [BindGroup; 2],
}
pub(crate) struct Filter {
    pipeline: RenderPipeline,
    sampler: Sampler,
}

impl Filter {
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("modal blur"),
            source: ShaderSource::Wgsl(include_str!("modal.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("modal blur"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, sampler }
    }
    pub fn targets(&self, device: &Device, format: TextureFormat, size: Extent3d) -> Blur {
        let target = || {
            device
                .create_texture(&TextureDescriptor {
                    label: Some("modal scratch"),
                    size,
                    format,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&TextureViewDescriptor::default())
        };
        let bind = |view| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("modal source"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        let input = target();
        let intermediate = target();
        let groups = [bind(&input), bind(&intermediate)];
        Blur {
            size,
            input,
            intermediate,
            groups,
        }
    }
    pub fn apply(
        &self,
        encoder: &mut CommandEncoder,
        buffers: &Blur,
        out: &TextureView,
        scale: f32,
    ) {
        // Both passes use the same shader. The instance selects the direction
        // and the quantized device scale without an extra per-frame buffer.
        let start = (scale * 64.).round().clamp(32., 256.) as u32 * 2;
        for (i, view) in [&buffers.intermediate, out].into_iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("modal filter"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &buffers.groups[i], &[]);
            let index = start + i as u32;
            pass.draw(0..3, index..index + 1);
        }
    }
}
